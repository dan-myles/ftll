//! What the sidebar lists, in order: a pure function of the shell and the sidebar's own state, so
//! drawing, keyboard navigation and jump-to-N all agree on one order.
//!
//! The Threads view: the threads in groups, by project or by time ([`Grouping`]), then the snoozed
//! and settled folds, across every project. The Inbox view: what waits on you or failed, across
//! projects, newest first. A thread that needs you is in both: the Inbox gathers it, and its
//! project keeps it in place.

use std::collections::HashMap;

use ftll_client::Shell;
use ftll_protocol::{Project, ProjectId, Shelf, Thread, ThreadId, ThreadStatus};

use super::threads::Glance;
use super::{Sidebar, View};

// Side chats (N1)
pub(super) fn side_parent(thread: &Thread) -> Option<&ThreadId> {
    thread
        .forked_from
        .as_deref()
        .filter(|o| o.side_chat)
        .map(|o| &o.thread)
}

// Working section (N1)
/// The Working section's title.
pub const WORKING: &str = "Working";

/// Whether `thread` lists in the Working section: it is on, threads group by project, and the
/// thread is unpinned with its agent working (not waiting on you). A thread in a named group
/// stays with its group.
pub fn working(sidebar: &Sidebar, thread: &Thread) -> bool {
    !sidebar.filtering()
        && sidebar.working
        && thread.group.is_none()
        && sidebar.grouping == Grouping::Project
        && thread.sidebar.shelf == Shelf::Active
        && thread.status == ThreadStatus::Running
}

/// The header a visible thread belongs to in the project list. Group names ignore case.
#[derive(PartialEq)]
pub(crate) enum RowSection {
    Project(ProjectId),
    Named(String),
    Working,
}

pub(crate) fn section_of(sidebar: &Sidebar, thread: &Thread) -> Option<RowSection> {
    if sidebar.view != View::Threads
        || sidebar.grouping != Grouping::Project
        || !matches!(thread.sidebar.shelf, Shelf::Active | Shelf::Pinned)
    {
        return None;
    }
    if sidebar.filtering() {
        return Some(RowSection::Project(thread.project.clone()));
    }
    Some(match &thread.group {
        Some(name) => RowSection::Named(name.to_lowercase()),
        None if working(sidebar, thread) => RowSection::Working,
        None => RowSection::Project(thread.project.clone()),
    })
}

// Thread groups (N1)
/// Whether `thread` lists away from its project's header: in a named group or in Working, by
/// project, on its open shelves.
pub fn away_from_project(sidebar: &Sidebar, thread: &Thread) -> bool {
    working(sidebar, thread)
        || (!sidebar.filtering()
            && sidebar.grouping == Grouping::Project
            && thread.group.is_some()
            && matches!(thread.sidebar.shelf, Shelf::Active | Shelf::Pinned))
}

/// The collapsible lists at the end of the threads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Fold {
    Snoozed,
    Settled,
}

/// How the threads are grouped under their small headers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Grouping {
    /// Under each project's name.
    #[default]
    Project,
    /// Under Recent, Today, Yesterday and Earlier.
    Time,
}

/// A group by time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum When {
    /// The last hour.
    Recent,
    /// The last day.
    Today,
    /// The day before.
    Yesterday,
    Earlier,
}

impl When {
    pub fn of(now: i64, at: i64) -> When {
        match (now - at).max(0) / 60_000 {
            ..60 => When::Recent,
            60..1_440 => When::Today,
            1_440..2_880 => When::Yesterday,
            _ => When::Earlier,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            When::Recent => "Recent",
            When::Today => "Today",
            When::Yesterday => "Yesterday",
            When::Earlier => "Earlier",
        }
    }
}

/// What a group gathers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Of<'a> {
    Project(&'a Project),
    When(When),
    // Working section (N1)
    /// Unpinned threads whose agent is working, from every project.
    Working,
    // Thread groups (N1)
    /// A named group's open threads, from any project or machine.
    Named(&'a str),
}

/// One group of threads under its header: pinned first, then the rest by place.
#[derive(Debug)]
pub struct Group<'a> {
    pub of: Of<'a>,
    /// Pinned threads (by project only; by time, pinned ones sit in their time).
    pub pinned: Vec<&'a Thread>,
    pub threads: Vec<&'a Thread>,
}

/// What a group's header shows, owned, so the list can keep it past the [`Layout`] it came from.
#[derive(Debug, Clone, PartialEq)]
pub enum Head {
    Project {
        id: ProjectId,
        name: String,
        icon: Option<ftll_protocol::sidebar::ProjectIcon>,
        color: ftll_protocol::sidebar::ProjectColor,
        needs_init: bool,
    },
    When(When),
    // Working section (N1)
    Working,
    // Thread groups (N1)
    Named(String),
}

/// A group's header: what it gathers, how many threads, how many wait on you.
#[derive(Debug, Clone, PartialEq)]
pub struct GroupHead {
    pub of: Head,
    pub len: usize,
    pub waiting: usize,
}

impl GroupHead {
    /// The id it collapses under, by project.
    pub fn id(&self) -> Option<ProjectId> {
        match &self.of {
            Head::Project { id, .. } => Some(id.clone()),
            Head::When(_) | Head::Working | Head::Named(_) => None,
        }
    }

    pub fn title(&self) -> String {
        match &self.of {
            Head::Project { name, .. } => name.clone(),
            Head::When(w) => w.title().into(),
            Head::Working => WORKING.into(),
            Head::Named(name) => name.clone(),
        }
    }

    /// Its row's key: the project's, or the time's.
    pub fn key(&self) -> String {
        // Thread groups (N1): a named group's own, so a group called Working or Today can't
        // take another header's key.
        if let Head::Named(name) = &self.of {
            return format!("group-named-{}", name.to_lowercase().replace(' ', "-"));
        }
        match self.id() {
            Some(id) => format!("project-header-{id}"),
            None => format!("group-{}", self.title().to_lowercase()),
        }
    }
}

impl Group<'_> {
    /// Its header, owned.
    pub fn head(&self) -> GroupHead {
        GroupHead {
            of: match self.of {
                Of::Project(p) => Head::Project {
                    id: p.id.clone(),
                    name: p.name.clone(),
                    icon: p.sidebar.icon,
                    color: p.sidebar.color,
                    needs_init: p.git == Some(false) && !p.sidebar.scratch,
                },
                Of::When(w) => Head::When(w),
                Of::Working => Head::Working,
                Of::Named(name) => Head::Named(name.to_owned()),
            },
            len: self.len(),
            waiting: self
                .pinned
                .iter()
                .chain(&self.threads)
                .filter(|t| Glance::of(t).is_some_and(Glance::waits))
                .count(),
        }
    }

    /// The id it collapses under, by project.
    pub fn id(&self) -> Option<ProjectId> {
        match self.of {
            Of::Project(p) => Some(p.id.clone()),
            Of::When(_) | Of::Working | Of::Named(_) => None,
        }
    }

    pub fn title(&self) -> String {
        match self.of {
            Of::Project(p) => p.name.clone(),
            Of::When(w) => w.title().into(),
            Of::Working => WORKING.into(),
            Of::Named(name) => name.to_owned(),
        }
    }

    pub fn len(&self) -> usize {
        self.pinned.len() + self.threads.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

pub struct Layout<'a> {
    /// Threads that wait on you (an approval or an answer) or failed: the Inbox, by project in
    /// the sidebar's order, newest first within each.
    pub inbox: Vec<&'a Thread>,
    pub groups: Vec<Group<'a>>,
    pub snoozed: Vec<&'a Thread>,
    pub settled: Vec<&'a Thread>,
    /// Archived projects and threads, including threads in hidden projects.
    pub(super) archived: usize,
    /// The projects the sidebar lists, pinned first: what the + and the empty state look at.
    pub projects: Vec<&'a Project>,
    /// Every thread row the view draws, top to bottom: what next, previous and jump-to-N walk.
    pub order: Vec<&'a ThreadId>,
}

/// Dragged threads keep their rank; the rest sit above them, newest activity first.
fn by_place(a: &&Thread, b: &&Thread) -> std::cmp::Ordering {
    (a.sidebar.rank, std::cmp::Reverse(a.updated_at)).cmp(&(b.sidebar.rank, std::cmp::Reverse(b.updated_at)))
}

fn newest(a: &&Thread, b: &&Thread) -> std::cmp::Ordering {
    b.updated_at.cmp(&a.updated_at)
}

impl<'a> Layout<'a> {
    pub fn new(shell: &'a Shell, sidebar: &Sidebar) -> Self {
        // Each project's flags and place, found once: a scan of the projects per thread, or per
        // comparison while sorting, made 50,000 threads cost tens of milliseconds.
        let mut flags: HashMap<&ProjectId, (bool, bool)> = HashMap::with_capacity(shell.projects.len());
        let mut archived_count = 0;
        for p in &shell.projects {
            archived_count += usize::from(p.sidebar.archived);
            let (archived, scratch) = flags.entry(&p.id).or_default();
            *archived |= p.sidebar.archived;
            *scratch |= p.sidebar.scratch;
        }
        let archived = |id: &ProjectId| flags.get(id).is_some_and(|f| f.0);
        let scratch = |id: &ProjectId| flags.get(id).is_some_and(|f| f.1);
        let mut projects: Vec<&Project> = shell
            .projects
            .iter()
            .filter(|p| !p.sidebar.archived && !p.sidebar.scratch)
            .collect();
        projects.sort_by_key(|p| !p.sidebar.pinned);
        let mut places: HashMap<&ProjectId, usize> = HashMap::with_capacity(projects.len());
        for (at, p) in projects.iter().enumerate() {
            places.entry(&p.id).or_insert(at);
        }

        let mut inbox = Vec::new();
        let (mut snoozed, mut settled) = (Vec::new(), Vec::new());
        let mut listed: Vec<&Thread> = Vec::new();
        for thread in &shell.threads {
            let shelf = thread.sidebar.shelf;
            // The archive shows every archived thread, even when its project is archived too.
            if shelf == Shelf::Archived {
                archived_count += 1;
                continue;
            }
            // A swarm's orchestrator threads show as its Swarms row instead.
            if archived(&thread.project) || sidebar.hidden.contains(&thread.id) {
                continue;
            }
            if sidebar.glance(thread).is_some_and(Glance::needs_you) {
                inbox.push(thread);
            }
            // Commander and its errands have their own entry point. Their approvals still
            // belong in the Inbox, including while Commander is paused.
            if scratch(&thread.project) {
                continue;
            }
            match shelf {
                Shelf::Snoozed { .. } => snoozed.push(thread),
                Shelf::Settled => settled.push(thread),
                _ => listed.push(thread),
            }
        }
        let filtering = sidebar.filtering();
        let grouping = if filtering {
            let query = sidebar.filter.text.trim().to_lowercase();
            let matching_projects: std::collections::HashSet<_> = projects
                .iter()
                .filter(|p| p.name.to_lowercase().contains(&query))
                .map(|p| &p.id)
                .collect();
            listed.retain(|t| {
                matching_projects.contains(&t.project)
                    || t.title.to_lowercase().contains(&query)
                    || t.group
                        .as_ref()
                        .is_some_and(|group| group.to_lowercase().contains(&query))
            });
            Grouping::Project
        } else {
            sidebar.grouping
        };
        // Side chats (N1): keep unplaced children next to their parent, even if the parent
        // moves to Working or a named group. An archived, hidden or missing parent leaves
        // its children accessible in their own right. The Inbox still counts each one.
        let mut children: HashMap<&ThreadId, Vec<&Thread>> = HashMap::new();
        if !filtering && grouping == Grouping::Project && listed.iter().any(|t| side_parent(t).is_some()) {
            let visible: std::collections::HashSet<_> = listed.iter().map(|t| &t.id).collect();
            listed.retain(|t| {
                if let Some(parent) = side_parent(t)
                    && t.sidebar.shelf == Shelf::Active
                    && t.group.is_none()
                    && visible.contains(parent)
                {
                    children.entry(parent).or_default().push(t);
                    return false;
                }
                true
            });
        }
        // The Inbox groups by project, in the sidebar's project order (scratch folders last),
        // newest first within each.
        let place = |t: &Thread| places.get(&t.project).copied().unwrap_or(projects.len());
        inbox.sort_by_cached_key(|t| (place(t), std::cmp::Reverse(t.updated_at)));
        snoozed.sort_by(newest);
        settled.sort_by(newest);

        let mut groups = Vec::new();
        // Projects whose threads list elsewhere (in a group, or Working): one left with none
        // under it has no header (N1).
        let mut gone_elsewhere: std::collections::HashSet<&ProjectId> = std::collections::HashSet::new();
        // Working section (N1): by project, unpinned threads whose agent works gather first, and
        // go back to their project when they finish, fail or need you.
        if !filtering && sidebar.working && grouping == Grouping::Project {
            let (mut busy, rest): (Vec<&Thread>, Vec<&Thread>) =
                listed.into_iter().partition(|t| working(sidebar, t));
            listed = rest;
            gone_elsewhere.extend(busy.iter().map(|t| &t.project));
            if !busy.is_empty() {
                busy.sort_by(newest);
                groups.push(Group {
                    of: Of::Working,
                    pinned: Vec::new(),
                    threads: busy,
                });
            }
        }
        // Thread groups (N1): by project, a group's open threads gather under its name, before
        // the projects; pinned ones first. A grouped thread that works
        // stays with its group.
        if !filtering && grouping == Grouping::Project {
            let mut named: std::collections::BTreeMap<String, (&str, Vec<&Thread>, Vec<&Thread>)> =
                std::collections::BTreeMap::new();
            let mut rest = Vec::with_capacity(listed.len());
            for thread in listed {
                match thread.group.as_deref() {
                    Some(name) => {
                        gone_elsewhere.insert(&thread.project);
                        let entry =
                            named
                                .entry(name.to_lowercase())
                                .or_insert((name, Vec::new(), Vec::new()));
                        if thread.sidebar.shelf == Shelf::Pinned {
                            entry.1.push(thread);
                        } else {
                            entry.2.push(thread);
                        }
                    }
                    None => rest.push(thread),
                }
            }
            listed = rest;
            for (_, (name, mut pinned, mut threads)) in named {
                pinned.sort_by(by_place);
                threads.sort_by(by_place);
                groups.push(Group {
                    of: Of::Named(name),
                    pinned,
                    threads,
                });
            }
        }
        match grouping {
            Grouping::Project => {
                let mut by: HashMap<&ProjectId, (Vec<&Thread>, Vec<&Thread>)> = HashMap::new();
                for thread in listed {
                    let entry = by.entry(&thread.project).or_default();
                    if thread.sidebar.shelf == Shelf::Pinned {
                        entry.0.push(thread);
                    } else {
                        entry.1.push(thread);
                    }
                }
                for project in &projects {
                    let (mut pinned, mut threads) = by.remove(&project.id).unwrap_or_default();
                    if pinned.is_empty()
                        && threads.is_empty()
                        && (filtering || gone_elsewhere.contains(&project.id))
                    {
                        continue;
                    }
                    pinned.sort_by(by_place);
                    threads.sort_by(by_place);
                    groups.push(Group {
                        of: Of::Project(project),
                        pinned,
                        threads,
                    });
                }
            }
            Grouping::Time => {
                let now = sidebar.now();
                listed.sort_by(newest);
                for when in [When::Recent, When::Today, When::Yesterday, When::Earlier] {
                    let threads: Vec<&Thread> = listed
                        .iter()
                        .copied()
                        .filter(|t| When::of(now, t.updated_at) == when)
                        .collect();
                    if !threads.is_empty() {
                        groups.push(Group {
                            of: Of::When(when),
                            pinned: Vec::new(),
                            threads,
                        });
                    }
                }
            }
        }

        // Iterative, so a chain of side chats costs no call stack.
        if !children.is_empty() {
            for group in &mut groups {
                for rows in [&mut group.pinned, &mut group.threads] {
                    let mut stack = std::mem::take(rows);
                    stack.reverse();
                    while let Some(t) = stack.pop() {
                        rows.push(t);
                        if let Some(mut chats) = children.remove(&t.id) {
                            chats.sort_by(newest);
                            stack.extend(chats.into_iter().rev());
                        }
                    }
                }
            }
        }

        let mut order: Vec<&ThreadId> = Vec::new();
        for group in groups.iter().filter(|_| sidebar.view != View::Inbox) {
            if !filtering && group.id().is_some_and(|id| sidebar.collapsed.contains(&id)) {
                continue;
            }
            order.extend(group.pinned.iter().chain(&group.threads).map(|t| &t.id));
        }
        for (fold, threads) in [(Fold::Snoozed, &snoozed), (Fold::Settled, &settled)] {
            if !filtering && sidebar.open_folds.contains(&fold) && sidebar.view != View::Inbox {
                order.extend(threads.iter().map(|t| &t.id));
            }
        }
        if sidebar.view == View::Inbox {
            order.extend(inbox.iter().map(|t| &t.id));
        }
        Self {
            inbox,
            groups,
            snoozed,
            settled,
            archived: archived_count,
            projects,
            order,
        }
    }

    pub fn fold(&self, fold: Fold) -> &[&'a Thread] {
        match fold {
            Fold::Snoozed => &self.snoozed,
            Fold::Settled => &self.settled,
        }
    }

    /// The thread `step` rows from `from` (or from the top when nothing is selected), stopping at
    /// either end.
    pub fn step(&self, from: Option<&ThreadId>, step: isize) -> Option<&'a ThreadId> {
        let last = self.order.len().checked_sub(1)?;
        let at = match from.and_then(|id| self.order.iter().position(|t| *t == id)) {
            Some(at) => at.saturating_add_signed(step).min(last),
            None if step < 0 => last,
            None => 0,
        };
        self.order.get(at).copied()
    }
}

#[cfg(test)]
mod tests {
    use ftll_protocol::{Seq, ShellSnapshot, ThreadSidebar, ThreadStatus};

    use super::*;

    fn project(id: &str, pinned: bool, scratch: bool) -> Project {
        Project {
            trust: Default::default(),
            id: id.into(),
            name: id.into(),
            path: format!("/src/{id}"),
            created_at: 0,
            sidebar: ftll_protocol::ProjectSidebar {
                pinned,
                archived: false,
                icon: None,
                scratch,
                ..Default::default()
            },
            checkouts: Vec::new(),
            git: None,
            remote: None,
            repo: None,
        }
    }

    fn thread(id: &str, project: &str, shelf: Shelf, rank: Option<u32>, updated_at: i64) -> Thread {
        Thread {
            group: None,
            runtime_mode: Default::default(),
            grants: Vec::new(),
            project_config: true,
            id: id.into(),
            project: project.into(),
            title: id.into(),
            backend: "opencode".into(),
            model: None,
            variant: None,
            status: ThreadStatus::Idle,
            created_at: 0,
            updated_at,
            sidebar: ThreadSidebar {
                shelf,
                rank,
                ..ThreadSidebar::default()
            },
            machine: None,
            workspace: None,
            pr: None,
            issue: None,
            resume_at: None,
            login: Default::default(),
            activity: None,
            forked_from: None,
        }
    }

    fn shell(threads: Vec<Thread>) -> Shell {
        let mut shell = Shell::default();
        shell.seq = Some(Seq(1));
        let snapshot = ShellSnapshot {
            default_runtime_mode: Default::default(),
            agents: Vec::new(),
            seq: Seq(1),
            projects: vec![
                project("a", false, false),
                project("b", true, false),
                project("s", false, true),
            ],
            threads,
        };
        shell.projects = snapshot.projects;
        shell.threads = snapshot.threads;
        shell
    }

    fn sample() -> Shell {
        shell(vec![
            thread("new", "a", Shelf::Active, None, 9),
            thread("ranked1", "a", Shelf::Active, Some(1), 8),
            thread("ranked0", "a", Shelf::Active, Some(0), 1),
            thread("pin", "a", Shelf::Pinned, None, 0),
            thread("zzz", "a", Shelf::Snoozed { until: None }, None, 5),
            thread("done", "a", Shelf::Settled, None, 5),
            thread("gone", "a", Shelf::Archived, None, 99),
            thread("b1", "b", Shelf::Active, None, 3),
            thread("scratch1", "s", Shelf::Active, None, 3),
        ])
    }

    fn ids<'a>(layout: &Layout<'a>) -> Vec<&'a str> {
        layout.order.iter().map(|id| id.as_str()).collect()
    }

    #[test]
    fn by_project_pinned_projects_lead_and_threads_go_pinned_then_new_then_dragged_order() {
        let shell = sample();
        let layout = Layout::new(&shell, &Sidebar::default());
        let titles: Vec<String> = layout.groups.iter().map(Group::title).collect();
        assert_eq!(titles, ["b", "a"], "only repos, pinned first");
        assert_eq!(ids(&layout), ["b1", "pin", "new", "ranked0", "ranked1"]);
        assert_eq!(layout.snoozed.len(), 1);
        assert_eq!(layout.settled.len(), 1);
    }

    #[test]
    fn collapsed_groups_drop_out_of_the_order_and_open_folds_join_it_at_the_end() {
        let shell = sample();
        let mut sidebar = Sidebar::default();
        sidebar.collapsed.insert("b".into());
        sidebar.open_folds.insert(Fold::Settled);
        let layout = Layout::new(&shell, &sidebar);
        assert_eq!(ids(&layout), ["pin", "new", "ranked0", "ranked1", "done"]);
    }

    #[test]
    fn what_needs_you_joins_the_inbox_and_keeps_its_place_in_its_project() {
        let mut shell = sample();
        let inbox = Sidebar {
            view: View::Inbox,
            ..Sidebar::default()
        };
        assert!(Layout::new(&shell, &inbox).order.is_empty());
        // ranked1 starts waiting on an approval and the b1 run fails: the Inbox lists both, by
        // project (b is pinned, so first), and walks only them.
        shell.threads[1].status = ThreadStatus::NeedsApproval;
        shell.threads[7].status = ThreadStatus::Failed;
        assert_eq!(ids(&Layout::new(&shell, &inbox)), ["b1", "ranked1"]);
        // The Threads view still lists them where they were.
        let threads = ["b1", "pin", "new", "ranked0", "ranked1"];
        assert_eq!(ids(&Layout::new(&shell, &Sidebar::default())), threads);
        // Answered, it leaves the Inbox.
        shell.threads[1].status = ThreadStatus::Running;
        assert_eq!(ids(&Layout::new(&shell, &inbox)), ["b1"]);
    }

    #[test]
    fn by_time_groups_newest_first_under_recent_today_yesterday_earlier() {
        let hour = 3_600_000;
        let now = 100 * hour;
        let shell = shell(vec![
            thread("old", "a", Shelf::Active, None, now - 50 * hour),
            thread("y", "b", Shelf::Active, None, now - 30 * hour),
            thread("t", "a", Shelf::Pinned, None, now - 3 * hour),
            thread("r2", "a", Shelf::Active, None, now - hour / 2),
            thread("r1", "s", Shelf::Active, None, now - hour / 4),
        ]);
        let sidebar = Sidebar {
            grouping: Grouping::Time,
            clock: Some(now),
            ..Sidebar::default()
        };
        let layout = Layout::new(&shell, &sidebar);
        let titles: Vec<String> = layout.groups.iter().map(Group::title).collect();
        assert_eq!(titles, ["Recent", "Today", "Yesterday", "Earlier"]);
        assert_eq!(ids(&layout), ["r2", "t", "y", "old"]);
    }

    #[test]
    fn stepping_stops_at_the_ends_and_starts_from_the_top() {
        let shell = sample();
        let layout = Layout::new(&shell, &Sidebar::default());
        assert_eq!(layout.step(None, 1).map(ThreadId::as_str), Some("b1"));
        assert_eq!(layout.step(None, -1).map(ThreadId::as_str), Some("ranked1"));
        let pin = ThreadId::from("pin");
        assert_eq!(layout.step(Some(&pin), -5).map(ThreadId::as_str), Some("b1"));
        assert_eq!(layout.step(Some(&pin), 1).map(ThreadId::as_str), Some("new"));
        assert_eq!(layout.step(Some(&pin), 50).map(ThreadId::as_str), Some("ranked1"));
    }
}
