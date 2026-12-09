//! What the sidebar lists, in order: a pure function of the shell and the sidebar's own state, so
//! drawing, keyboard navigation and jump-to-N all agree on one order.

use std::collections::HashMap;

use ftll_client::Shell;
use ftll_protocol::{Project, ProjectId, Shelf, Thread, ThreadId};

use super::Sidebar;

/// A project's collapsible lists beyond its open threads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Fold {
    Snoozed,
    Settled,
}

/// One project and its threads, by section.
#[derive(Debug, Default)]
pub struct Group<'a> {
    pub pinned: Vec<&'a Thread>,
    pub active: Vec<&'a Thread>,
    pub snoozed: Vec<&'a Thread>,
    pub settled: Vec<&'a Thread>,
}

impl<'a> Group<'a> {
    pub fn fold(&self, fold: Fold) -> &[&'a Thread] {
        match fold {
            Fold::Snoozed => &self.snoozed,
            Fold::Settled => &self.settled,
        }
    }

    fn sort(&mut self) {
        // Dragged threads keep their rank; the rest sit above them, newest activity first.
        let by_place = |a: &&Thread, b: &&Thread| {
            (a.sidebar.rank, std::cmp::Reverse(a.updated_at))
                .cmp(&(b.sidebar.rank, std::cmp::Reverse(b.updated_at)))
        };
        self.pinned.sort_by(by_place);
        self.active.sort_by(by_place);
        let newest = |a: &&Thread, b: &&Thread| b.updated_at.cmp(&a.updated_at);
        self.snoozed.sort_by(newest);
        self.settled.sort_by(newest);
    }
}

pub struct Layout<'a> {
    /// Pinned projects first, then the rest in the order they were added. Archived projects and
    /// scratch folders aren't here.
    pub projects: Vec<(&'a Project, Group<'a>)>,
    /// Threads in scratch folders, as one group.
    pub scratch: Group<'a>,
    /// Every thread row drawn, top to bottom: what next, previous and jump-to-N walk.
    pub order: Vec<&'a ThreadId>,
}

impl<'a> Layout<'a> {
    pub fn new(shell: &'a Shell, sidebar: &Sidebar) -> Self {
        let mut groups: HashMap<&ProjectId, Group<'a>> = HashMap::with_capacity(shell.projects.len());
        let scratch_ids: Vec<&ProjectId> = shell
            .projects
            .iter()
            .filter(|p| p.sidebar.scratch)
            .map(|p| &p.id)
            .collect();
        let mut scratch = Group::default();
        for thread in &shell.threads {
            let group = if scratch_ids.contains(&&thread.project) {
                &mut scratch
            } else {
                groups.entry(&thread.project).or_default()
            };
            match thread.sidebar.shelf {
                Shelf::Pinned => group.pinned.push(thread),
                Shelf::Active => group.active.push(thread),
                Shelf::Snoozed { .. } => group.snoozed.push(thread),
                Shelf::Settled => group.settled.push(thread),
                Shelf::Archived => {}
            }
        }
        scratch.sort();
        let mut projects: Vec<(&Project, Group)> = shell
            .projects
            .iter()
            .filter(|p| !p.sidebar.archived && !p.sidebar.scratch)
            .map(|p| {
                let mut group = groups.remove(&p.id).unwrap_or_default();
                group.sort();
                (p, group)
            })
            .collect();
        projects.sort_by_key(|(p, _)| !p.sidebar.pinned);

        let mut order = Vec::new();
        let mut walk = |id: &ProjectId, group: &Group<'a>| {
            if sidebar.collapsed.contains(id) {
                return;
            }
            order.extend(group.pinned.iter().chain(&group.active).map(|t| &t.id));
            for fold in [Fold::Snoozed, Fold::Settled] {
                if sidebar.open_folds.contains(&(id.clone(), fold)) {
                    order.extend(group.fold(fold).iter().map(|t| &t.id));
                }
            }
        };
        for (project, group) in &projects {
            walk(&project.id, group);
        }
        walk(&SCRATCH.into(), &scratch);
        Self {
            projects,
            scratch,
            order,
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
            workspace: None,
            sidebar: ThreadSidebar {
                shelf,
                rank,
                ..ThreadSidebar::default()
            },
            machine: None,
        }
    }

    fn shell() -> Shell {
        let mut shell = Shell::default();
        shell.seq = Some(Seq(1));
        let snapshot = ShellSnapshot {
            seq: Seq(1),
            projects: vec![
                project("a", false, false),
                project("b", true, false),
                project("s", false, true),
            ],
            threads: vec![
                thread("new", "a", Shelf::Active, None, 9),
                thread("ranked1", "a", Shelf::Active, Some(1), 8),
                thread("ranked0", "a", Shelf::Active, Some(0), 1),
                thread("pin", "a", Shelf::Pinned, None, 0),
                thread("zzz", "a", Shelf::Snoozed { until: None }, None, 5),
                thread("done", "a", Shelf::Settled, None, 5),
                thread("gone", "a", Shelf::Archived, None, 99),
                thread("b1", "b", Shelf::Active, None, 3),
                thread("scratch1", "s", Shelf::Active, None, 3),
            ],
        };
        shell.projects = snapshot.projects;
        shell.threads = snapshot.threads;
        shell
    }

    fn ids<'a>(layout: &Layout<'a>) -> Vec<&'a str> {
        layout.order.iter().map(|id| id.as_str()).collect()
    }

    #[test]
    fn pinned_projects_lead_and_threads_go_pinned_then_new_then_dragged_order() {
        let shell = shell();
        let layout = Layout::new(&shell, &Sidebar::default());
        let names: Vec<&str> = layout.projects.iter().map(|(p, _)| p.name.as_str()).collect();
        assert_eq!(
            names,
            ["b", "a"],
            "pinned first; scratch folders aren't projects here"
        );
        assert_eq!(
            ids(&layout),
            ["b1", "pin", "new", "ranked0", "ranked1", "scratch1"]
        );
        let a = &layout.projects[1].1;
        assert_eq!(a.snoozed.len(), 1);
        assert_eq!(a.settled.len(), 1);
    }

    #[test]
    fn collapsed_projects_drop_out_of_the_order_and_open_folds_join_it() {
        let shell = shell();
        let mut sidebar = Sidebar::default();
        sidebar.collapsed.insert("b".into());
        sidebar.open_folds.insert(("a".into(), Fold::Settled));
        let layout = Layout::new(&shell, &sidebar);
        assert_eq!(
            ids(&layout),
            ["pin", "new", "ranked0", "ranked1", "done", "scratch1"]
        );
    }

    #[test]
    fn stepping_stops_at_the_ends_and_starts_from_the_top() {
        let shell = shell();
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
