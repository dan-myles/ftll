//! The shell fold for sidebar events: places, order, unread and deletions. None of them counts as
//! activity, so threads keep their place in recency order.

use ftll_protocol::{Event, ThreadId};

use super::Shell;

impl Shell {
    pub(super) fn forget_thread(&mut self, thread: &ThreadId) {
        self.threads.retain(|t| &t.id != thread);
        self.going.remove(thread);
        self.agents.remove(thread);
    }

    pub(super) fn apply_sidebar(&mut self, event: &Event, at: i64) {
        match event {
            Event::ProjectUpdated { project } => {
                if let Some(stored) = self.projects.iter_mut().find(|p| p.id == project.id) {
                    *stored = project.clone();
                }
            }
            Event::ThreadPlaced { thread, place } => {
                if let Some(t) = self.threads.iter_mut().find(|t| &t.id == thread) {
                    t.sidebar.place(*place, at);
                }
            }
            Event::ThreadsReordered { threads } => {
                for (rank, id) in (0u32..).zip(threads) {
                    if let Some(t) = self.threads.iter_mut().find(|t| &t.id == id) {
                        t.sidebar.set_rank(rank);
                    }
                }
            }
            Event::ThreadTitled { thread, title } => {
                if let Some(index) = self.threads.iter().position(|t| &t.id == thread) {
                    // A rename counts as activity, as it does in the daemon's projection.
                    let mut t = self.threads.remove(index);
                    t.title.clone_from(title);
                    t.sidebar.title_revision += 1;
                    t.sidebar.title_source = ftll_protocol::TitleSource::User;
                    t.updated_at = at;
                    self.threads.insert(0, t);
                }
            }
            Event::ThreadUnreadSet { thread, unread } => {
                if let Some(t) = self.threads.iter_mut().find(|t| &t.id == thread) {
                    t.sidebar.unread = *unread;
                }
            }
            // Thread groups (N1)
            Event::ThreadGroupSet { thread, group } => {
                if let Some(t) = self.threads.iter_mut().find(|t| &t.id == thread) {
                    t.group.clone_from(group);
                }
            }
            Event::ThreadDeleted { thread } => self.forget_thread(thread),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use ftll_protocol::{
        EventRecord, Placement, Project, RunOutcome, Seq, Shelf, ShellSnapshot, Thread, ThreadStatus,
    };

    use super::*;

    fn thread(id: &str, updated_at: i64) -> Thread {
        Thread {
            group: None,
            runtime_mode: Default::default(),
            grants: Vec::new(),
            project_config: true,
            id: id.into(),
            project: "p1".into(),
            title: id.into(),
            backend: "opencode".into(),
            model: None,
            variant: None,
            status: ThreadStatus::Idle,
            created_at: 0,
            updated_at,
            sidebar: Default::default(),
            workspace: None,
            pr: None,
            issue: None,
            machine: None,
            resume_at: None,
            login: Default::default(),
            activity: None,
            forked_from: None,
        }
    }

    fn shell() -> Shell {
        let mut shell = Shell::default();
        shell.reset(ShellSnapshot {
            default_runtime_mode: Default::default(),
            agents: Vec::new(),
            seq: Seq(1),
            projects: vec![Project {
                trust: Default::default(),
                id: "p1".into(),
                name: "app".into(),
                path: "/src/app".into(),
                created_at: 0,
                sidebar: Default::default(),
                checkouts: Vec::new(),
                git: None,
                remote: None,
                repo: None,
            }],
            threads: vec![thread("a", 3), thread("b", 2), thread("c", 1)],
        });
        shell
    }

    fn apply(shell: &mut Shell, seq: u64, event: Event) {
        shell.apply(&EventRecord {
            seq: Seq(seq),
            at: 100,
            event,
        });
    }

    fn order(shell: &Shell) -> Vec<&str> {
        shell.threads.iter().map(|t| t.id.as_str()).collect()
    }

    #[test]
    fn placing_a_thread_is_not_activity_and_a_deleted_thread_goes() {
        let mut shell = shell();
        apply(
            &mut shell,
            2,
            Event::ThreadPlaced {
                thread: "c".into(),
                place: Placement {
                    shelf: Shelf::Pinned,
                    rank: None,
                },
            },
        );
        apply(
            &mut shell,
            3,
            Event::ThreadUnreadSet {
                thread: "c".into(),
                unread: true,
            },
        );
        apply(
            &mut shell,
            4,
            Event::ThreadsReordered {
                threads: vec!["c".into(), "a".into()],
            },
        );
        assert_eq!(order(&shell), ["a", "b", "c"], "recency order is untouched");
        let c = shell.thread(&"c".into()).unwrap();
        assert_eq!(
            (c.sidebar.shelf, c.sidebar.rank, c.sidebar.unread),
            (Shelf::Pinned, Some(0), true)
        );
        assert_eq!(c.updated_at, 1);

        apply(&mut shell, 5, Event::ThreadDeleted { thread: "b".into() });
        assert_eq!(order(&shell), ["a", "c"]);
    }

    #[test]
    fn a_finished_run_sets_status_and_unread_as_the_daemon_does() {
        let mut shell = shell();
        apply(
            &mut shell,
            2,
            Event::ThreadPlaced {
                thread: "b".into(),
                place: Placement {
                    shelf: Shelf::Settled,
                    rank: None,
                },
            },
        );
        apply(
            &mut shell,
            3,
            Event::RunStarted {
                run: ftll_protocol::Run {
                    login: None,
                    id: "r1".into(),
                    thread: "b".into(),
                    status: ftll_protocol::RunStatus::Running,
                    started_at: 100,
                    ended_at: None,
                },
            },
        );
        let b = shell.thread(&"b".into()).unwrap();
        assert_eq!(
            (b.status, b.sidebar.shelf),
            (ThreadStatus::Running, Shelf::Active),
            "a message wakes it"
        );
        apply(
            &mut shell,
            4,
            Event::RunFinished {
                thread: "b".into(),
                run: "r1".into(),
                outcome: RunOutcome::Interrupted {
                    reason: "ftlld restarted".into(),
                },
            },
        );
        let b = shell.thread(&"b".into()).unwrap();
        assert_eq!(b.status, ThreadStatus::Interrupted);
        assert!(b.sidebar.unread);

        let mut project = shell.projects[0].clone();
        project.sidebar.pinned = true;
        apply(&mut shell, 5, Event::ProjectUpdated { project });
        assert!(shell.projects[0].sidebar.pinned);
    }

    #[test]
    fn the_fold_counts_placements_and_titles_as_the_daemon_does() {
        let mut shell = shell();
        apply(
            &mut shell,
            2,
            Event::ThreadsReordered {
                threads: vec!["a".into()],
            },
        );
        apply(
            &mut shell,
            3,
            Event::ThreadTitled {
                thread: "c".into(),
                title: "Chosen".into(),
            },
        );
        let a = shell.thread(&"a".into()).unwrap();
        assert_eq!(
            a.sidebar.placement_revision, 1,
            "a reorder moves the revision, as on the satellite"
        );
        let c = shell.thread(&"c".into()).unwrap();
        assert_eq!(
            (c.title.as_str(), c.sidebar.title_source),
            ("Chosen", ftll_protocol::TitleSource::User)
        );
        assert_eq!(c.sidebar.title_revision, 1);
    }
}
