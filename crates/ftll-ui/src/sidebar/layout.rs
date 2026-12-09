//! What the sidebar lists, in order: a pure function of the shell and the sidebar's own state, so
//! drawing, keyboard navigation and jump-to-N all agree on one order.
//!
//! Top to bottom: the Inbox (what waits on you or failed, across projects), then the threads in
//! groups, by project or by time ([`Grouping`]), then the snoozed and settled folds. A thread is
//! listed once: one in the Inbox isn't repeated in its group.

use std::collections::HashMap;

use ftll_client::Shell;
use ftll_protocol::{Project, ProjectId, Shelf, Thread, ThreadId};

use super::Sidebar;
use super::threads::Glance;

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
    /// Threads in scratch folders.
    Scratch,
    When(When),
}

/// One group of threads under its header: pinned first, then the rest by place.
#[derive(Debug)]
pub struct Group<'a> {
    pub of: Of<'a>,
    /// Pinned threads (by project only; by time, pinned ones sit in their time).
    pub pinned: Vec<&'a Thread>,
    pub threads: Vec<&'a Thread>,
}

impl Group<'_> {
    /// The id it collapses under, by project.
    pub fn id(&self) -> Option<ProjectId> {
        match self.of {
            Of::Project(p) => Some(p.id.clone()),
            Of::Scratch => Some(SCRATCH.into()),
            Of::When(_) => None,
        }
    }

    pub fn title(&self) -> String {
        match self.of {
            Of::Project(p) => p.name.clone(),
            Of::Scratch => "Scratch".into(),
            Of::When(w) => w.title().into(),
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
    /// Threads that wait on you (an approval or an answer) or failed, newest first.
    pub inbox: Vec<&'a Thread>,
    pub groups: Vec<Group<'a>>,
    pub snoozed: Vec<&'a Thread>,
    pub settled: Vec<&'a Thread>,
    /// The projects the sidebar lists, pinned first: what the + and the empty state look at.
    pub projects: Vec<&'a Project>,
    /// Every thread row drawn, top to bottom: what next, previous and jump-to-N walk.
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
        let archived = |id: &ProjectId| shell.projects.iter().any(|p| &p.id == id && p.sidebar.archived);
        let scratch = |id: &ProjectId| shell.projects.iter().any(|p| &p.id == id && p.sidebar.scratch);
        let mut projects: Vec<&Project> = shell
            .projects
            .iter()
            .filter(|p| !p.sidebar.archived && !p.sidebar.scratch)
            .collect();
        projects.sort_by_key(|p| !p.sidebar.pinned);

        let mut inbox = Vec::new();
        let (mut snoozed, mut settled) = (Vec::new(), Vec::new());
        let mut listed: Vec<&Thread> = Vec::new();
        for thread in shell.threads.iter().filter(|t| !archived(&t.project)) {
            let shelf = thread.sidebar.shelf;
            if shelf == Shelf::Archived {
                continue;
            }
            if Glance::of(thread).is_some_and(Glance::needs_you) {
                inbox.push(thread);
                continue;
            }
            match shelf {
                Shelf::Snoozed { .. } => snoozed.push(thread),
                Shelf::Settled => settled.push(thread),
                _ => listed.push(thread),
            }
        }
        inbox.sort_by(newest);
        snoozed.sort_by(newest);
        settled.sort_by(newest);

        let mut groups = Vec::new();
        match sidebar.grouping {
            Grouping::Project => {
                let mut by: HashMap<&ProjectId, (Vec<&Thread>, Vec<&Thread>)> = HashMap::new();
                for thread in listed {
                    let key = if scratch(&thread.project) {
                        None
                    } else {
                        Some(&thread.project)
                    };
                    let entry = by.entry(key.unwrap_or(&thread.project)).or_default();
                    if thread.sidebar.shelf == Shelf::Pinned {
                        entry.0.push(thread);
                    } else {
                        entry.1.push(thread);
                    }
                }
                for project in &projects {
                    let (mut pinned, mut threads) = by.remove(&project.id).unwrap_or_default();
                    pinned.sort_by(by_place);
                    threads.sort_by(by_place);
                    groups.push(Group {
                        of: Of::Project(project),
                        pinned,
                        threads,
                    });
                }
                // Whatever is left is in scratch folders.
                let (mut pinned, mut threads): (Vec<&Thread>, Vec<&Thread>) = (Vec::new(), Vec::new());
                for (_, (p, t)) in by {
                    pinned.extend(p);
                    threads.extend(t);
                }
                pinned.sort_by(by_place);
                threads.sort_by(by_place);
                if !pinned.is_empty() || !threads.is_empty() {
                    groups.push(Group {
                        of: Of::Scratch,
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

        let mut order: Vec<&ThreadId> = inbox.iter().map(|t| &t.id).collect();
        for group in &groups {
            if group.id().is_some_and(|id| sidebar.collapsed.contains(&id)) {
                continue;
            }
            order.extend(group.pinned.iter().chain(&group.threads).map(|t| &t.id));
        }
        for (fold, threads) in [(Fold::Snoozed, &snoozed), (Fold::Settled, &settled)] {
            if sidebar.open_folds.contains(&fold) {
                order.extend(threads.iter().map(|t| &t.id));
            }
        }
        Self {
            inbox,
            groups,
            snoozed,
            settled,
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

/// The id the scratch group collapses under; no real project has it.
pub const SCRATCH: &str = "scratch";

#[cfg(test)]
mod tests {
    use ftll_protocol::{Seq, ShellSnapshot, ThreadSidebar, ThreadStatus};

    use super::*;

    fn project(id: &str, pinned: bool, scratch: bool) -> Project {
        Project {
            id: id.into(),
            name: id.into(),
            path: format!("/src/{id}"),
            created_at: 0,
            sidebar: ftll_protocol::ProjectSidebar {
                pinned,
                archived: false,
                scratch,
            },
            checkouts: Vec::new(),
        }
    }

    fn thread(id: &str, project: &str, shelf: Shelf, rank: Option<u32>, updated_at: i64) -> Thread {
        Thread {
            id: id.into(),
            project: project.into(),
            title: id.into(),
            backend: "opencode".into(),
            model: None,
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
        }
    }

    fn shell(threads: Vec<Thread>) -> Shell {
        let mut shell = Shell::default();
        shell.seq = Some(Seq(1));
        let snapshot = ShellSnapshot {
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
        assert_eq!(titles, ["b", "a", "Scratch"], "pinned first; scratch last");
        assert_eq!(
            ids(&layout),
            ["b1", "pin", "new", "ranked0", "ranked1", "scratch1"]
        );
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
        assert_eq!(
            ids(&layout),
            ["pin", "new", "ranked0", "ranked1", "scratch1", "done"]
        );
    }

    #[test]
    fn what_needs_you_moves_into_the_inbox_and_back_out() {
        let mut shell = sample();
        let layout = Layout::new(&shell, &Sidebar::default());
        assert!(layout.inbox.is_empty());
        // ranked1 starts waiting on an approval: it leads, and leaves its project.
        shell.threads[1].status = ThreadStatus::NeedsApproval;
        let layout = Layout::new(&shell, &Sidebar::default());
        assert_eq!(ids(&layout)[0], "ranked1");
        assert_eq!(ids(&layout).iter().filter(|id| **id == "ranked1").count(), 1);
        // Answered, it goes back to its project.
        shell.threads[1].status = ThreadStatus::Running;
        let layout = Layout::new(&shell, &Sidebar::default());
        assert!(layout.inbox.is_empty());
        assert_eq!(
            ids(&layout),
            ["b1", "pin", "new", "ranked0", "ranked1", "scratch1"]
        );
        // A failed run lands there too.
        shell.threads[7].status = ThreadStatus::Failed;
        assert_eq!(ids(&Layout::new(&shell, &Sidebar::default()))[0], "b1");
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
        assert_eq!(ids(&layout), ["r1", "r2", "t", "y", "old"]);
    }

    #[test]
    fn stepping_stops_at_the_ends_and_starts_from_the_top() {
        let shell = sample();
        let layout = Layout::new(&shell, &Sidebar::default());
        assert_eq!(layout.step(None, 1).map(ThreadId::as_str), Some("b1"));
        assert_eq!(layout.step(None, -1).map(ThreadId::as_str), Some("scratch1"));
        let pin = ThreadId::from("pin");
        assert_eq!(layout.step(Some(&pin), -5).map(ThreadId::as_str), Some("b1"));
        assert_eq!(layout.step(Some(&pin), 1).map(ThreadId::as_str), Some("new"));
        assert_eq!(
            layout.step(Some(&pin), 50).map(ThreadId::as_str),
            Some("scratch1")
        );
    }
}
