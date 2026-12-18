//! The sidebar driven like a user: keys, presses, right-clicks and drags on a headless runtime.

use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Topic, Update};
use ftll_protocol::{
    Command, Project, RequestId, Seq, Shelf, ShellSnapshot, StreamItem, Thread, ThreadId, ThreadStatus,
};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

use crate::app::{self, State};
use crate::{scenes, view};

#[derive(Default)]
struct Recorder {
    sent: Mutex<Vec<Command>>,
}

impl Outbox for Recorder {
    fn send(&self, command: Command) -> RequestId {
        let mut sent = self.sent.lock().unwrap();
        sent.push(command);
        RequestId(format!("r{}", sent.len()))
    }

    fn watch(&self, _: ThreadId) {}

    fn unwatch(&self, _: ThreadId) {}
}

impl Recorder {
    /// What was sent, but for the composer's catalog fetches (models and slash commands) that
    /// opening a project's thread starts: they aren't the sidebar's.
    fn take(&self) -> Vec<Command> {
        std::mem::take(&mut *self.sent.lock().unwrap())
            .into_iter()
            .filter(|command| {
                !matches!(
                    command,
                    Command::ModelList { .. }
                        | Command::SlashCommandList { .. }
                        // Usage limits (U6)
                        | Command::UsageLimits { .. }
                )
            })
            .collect()
    }
}

fn runtime(scene: fn(&mut State)) -> (Runtime<State>, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let mut state = State::default();
    scene(&mut state);
    state.outbox = Some(recorder.clone());
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    // Tall enough that every fixture row shows above the pinned folds.
    let mut rt = Runtime::new(state, view, (1180.0, 1400.0), env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    recorder.take();
    (rt, recorder)
}

fn frame(rt: &mut Runtime<State>) {
    rt.frame(1.0 / 60.0);
}

fn press(rt: &mut Runtime<State>, key: &str) {
    rt.click(key);
    frame(rt);
}

fn key(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    frame(rt);
}

pub(crate) fn big_shell(threads: usize) -> State {
    let mut s = State::default();
    let projects: Vec<Project> = (0..10)
        .map(|i| Project {
            trust: Default::default(),
            id: format!("p{i}").as_str().into(),
            name: format!("project-{i}"),
            path: format!("/src/project-{i}"),
            created_at: 0,
            sidebar: Default::default(),
            checkouts: Vec::new(),
            git: None,
            remote: None,
            repo: None,
        })
        .collect();
    let statuses = [
        ThreadStatus::Idle,
        ThreadStatus::Running,
        ThreadStatus::NeedsApproval,
        ThreadStatus::Failed,
    ];
    let threads: Vec<Thread> = (0..threads)
        .map(|i| Thread {
            group: None,
            runtime_mode: Default::default(),
            grants: Vec::new(),
            project_config: true,
            id: format!("t{i}").as_str().into(),
            project: format!("p{}", i % 10).as_str().into(),
            title: format!("Thread number {i} with a reasonably long title"),
            backend: "opencode".into(),
            model: None,
            variant: None,
            status: statuses[i % statuses.len()],
            created_at: 0,
            updated_at: i64::try_from(i).unwrap(),
            workspace: None,
            pr: None,
            issue: None,
            sidebar: ftll_protocol::ThreadSidebar {
                shelf: if i % 7 == 0 { Shelf::Pinned } else { Shelf::Active },
                unread: i % 3 == 0,
                ..ftll_protocol::ThreadSidebar::default()
            },
            machine: None,
            resume_at: None,
            login: Default::default(),
            activity: None,
            forked_from: None,
        })
        .collect();
    s.apply(Update::Stream {
        topic: Topic::Shell,
        item: StreamItem::Shell(ShellSnapshot {
            default_runtime_mode: Default::default(),
            agents: Vec::new(),
            seq: Seq(1),
            projects,
            threads,
        }),
    });
    s
}

#[test]
fn project_identity_lists_each_checkout_and_never_exposes_origin_credentials() {
    use ftll_protocol::placement::Checkout;
    let (mut rt, sent) = runtime(|s| {
        scenes::sidebar_grouped(s);
        let project = &mut s.store.shell.projects[0];
        project.remote = Some("https://private@example.org/team/repo.git?token=secret".into());
        project.checkouts = vec![
            Checkout {
                machine: "forge".into(),
                path: "/src/one".into(),
            },
            Checkout {
                machine: "studio".into(),
                path: "/dev/two".into(),
            },
        ];
    });
    press(&mut rt, "project-menu-p-ftll");
    press(&mut rt, "menu-project-details");
    let rows = rt.elements();
    for label in ["example.org/team/repo", "/src/one", "forge", "/dev/two", "studio"] {
        assert!(
            rows.iter()
                .any(|e| e.path.contains("project-details/") && e.text.as_deref() == Some(label)),
            "{label}"
        );
    }
    assert!(
        rows.iter()
            .filter_map(|e| e.text.as_deref())
            .all(|t| !t.contains("private") && !t.contains("secret"))
    );
    key(&mut rt, Key::Enter, Mods::default());
    assert!(rt.find("identity-name").is_some());
    press(&mut rt, "identity-cancel");
    assert!(sent.take().is_empty());
    press(&mut rt, "project-menu-p-rune");
    press(&mut rt, "menu-project-setup");
    assert_eq!(
        rt.state.settings.context,
        ftll_protocol::settings::Level::Project {
            project: "p-rune".into()
        }
    );
}
