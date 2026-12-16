//! Snapshots of projects and scripts: the clone dialog and a clone under way, the scripts menu,
//! a running script with its port, the restore confirmation, and review comments on a diff
//! waiting in the composer.

use ftll_protocol::git::FileChange;
use ftll_protocol::machine::{Fleet, FleetMachine, Machine, MachineStatus};
use ftll_protocol::repo::{
    CloneJob, CloneStage, CloneState, HostRepo, Icon, RepoConfig, RestoreFile, RestorePlan, Script,
    ScriptRun, Scripts, Why,
};
use ftll_protocol::terminal::{Status, TerminalId};
use ftll_protocol::{MachineId, ThreadId};
use rune::TextEdit;
use rune_kit::diff::{LineRange, LineRef, Side};

use super::{CloneDialog, Restore};
use crate::app::State;

const THREAD: &str = "t-stream";

fn machine(id: &str, name: &str) -> FleetMachine {
    FleetMachine {
        machine: Machine {
            id: MachineId(id.into()),
            name: name.into(),
            os: "macos".into(),
            arch: "aarch64".into(),
            software: "ftll 0.1.0".into(),
            log: "log_1".into(),
            status: MachineStatus::Online,
            last_seen: crate::scenes::SCENE_EPOCH,
            load: None,
            route: None,
            label: None,
            diverged: None,
        },
        history: Vec::new(),
        backend: None,
        config: None,
        host: None,
    }
}

pub(crate) fn fleet(s: &mut State) {
    s.store.fleet = Some(Fleet {
        commander: crate::scenes::EXAMPLE_HOST.into(),
        home: Some(MachineId("studio".into())),
        machines: vec![
            machine("studio", crate::scenes::EXAMPLE_HOST),
            machine("devbox", "devbox"),
        ],
        devices: Vec::new(),
        admin: true,
        ssh: Vec::new(),
        ..Fleet::default()
    });
}

fn repos(now: i64) -> Vec<HostRepo> {
    vec![
        HostRepo {
            name: "octocat/Hello-World".into(),
            description: "My first repository on GitHub".into(),
            url: "https://github.com/octocat/Hello-World".into(),
            private: false,
            default_branch: Some("main".into()),
            updated_at: Some(now - 8 * 60_000),
        },
        HostRepo {
            name: "octocat/Spoon-Knife".into(),
            description: "This repo is for demonstration purposes only".into(),
            url: "https://github.com/octocat/Spoon-Knife".into(),
            private: false,
            default_branch: Some("main".into()),
            updated_at: Some(now - 120 * 60_000),
        },
        HostRepo {
            name: "octocat/linguist".into(),
            description: "Language savant".into(),
            url: "https://github.com/octocat/linguist".into(),
            private: true,
            default_branch: Some("main".into()),
            updated_at: Some(now - 1440 * 60_000),
        },
        HostRepo {
            name: "octocat/hello-wasm".into(),
            url: "https://github.com/octocat/hello-wasm".into(),
            default_branch: Some("trunk".into()),
            updated_at: Some(now - 10 * 86_400_000),
            ..Default::default()
        },
    ]
}

pub fn folder(s: &mut State) {
    crate::scenes::projects(s);
    use ftll_client::{Topic, Update};
    use ftll_protocol::{Event, EventRecord, Seq, StreamItem};

    let mut project = s.store.shell.projects[0].clone();
    project.git = Some(false);
    let id = project.id.clone();
    s.apply(Update::Stream {
        topic: Topic::Shell,
        item: StreamItem::Event(EventRecord {
            seq: Seq(s.store.shell.seq.unwrap().0 + 1),
            at: crate::scenes::SCENE_EPOCH,
            event: Event::ProjectUpdated { project },
        }),
    });
    s.new_thread(id);
}

pub fn clone_dialog(s: &mut State) {
    crate::scenes::streaming(s);
    fleet(s);
    s.scripts.clone = Some(CloneDialog {
        url: TextEdit::new("https://github.com/octocat/linguist"),
        repos: repos(s.sidebar.now()),
        ..CloneDialog::default()
    });
}

pub fn clone_github(s: &mut State) {
    clone_dialog(s);
    let dialog = s.scripts.clone.as_mut().unwrap();
    dialog.github = true;
    dialog.picked = Some(dialog.repos[0].url.clone());
}

pub fn clone_limited(s: &mut State) {
    crate::scenes::streaming(s);
    fleet(s);
    s.scripts.clone = Some(CloneDialog {
        url: TextEdit::new("octocat/Hello-World"),
        retry_at: Some(s.sidebar.now() + 120_000),
        ..CloneDialog::default()
    });
}

pub fn clone_destination(s: &mut State) {
    clone_dialog(s);
    s.scripts.clone.as_mut().unwrap().url = TextEdit::new("https://github.com/dan/ftll");
    s.choose_clone_folder();
    s.scripts.clone.as_mut().unwrap().destination = Some(TextEdit::new("~/Developer/ftll"));
}

pub fn clone_progress(s: &mut State) {
    crate::scenes::streaming(s);
    fleet(s);
    let job = CloneJob {
        id: "clone-1".into(),
        machine: Some(MachineId("studio".into())),
        url: "https://github.com/dan/ftll".into(),
        path: "/Users/you/Developer/ftll".into(),
        state: CloneState::Running,
        stage: CloneStage::Receiving,
        percent: Some(68),
        detail: Some("Receiving objects:  68% (17/25)".into()),
        project: None,
        error: None,
        started_at: crate::scenes::SCENE_EPOCH,
        ended_at: None,
    };
    s.scripts.clones = vec![job];
    s.follow_clone("clone-1".into());
}

fn config() -> RepoConfig {
    RepoConfig {
        file: "ftll.json".into(),
        scripts: vec![
            Script {
                id: "setup".into(),
                name: "Setup".into(),
                command: "pnpm install".into(),
                icon: Icon::Configure,
                run_on_worktree_create: true,
                run_on_settle: false,
                stop_on_settle: false,
                preview_url: None,
            },
            Script {
                id: "dev".into(),
                name: "Dev".into(),
                command: "pnpm dev --port 5173".into(),
                icon: Icon::Play,
                run_on_worktree_create: false,
                run_on_settle: false,
                stop_on_settle: true,
                preview_url: Some("http://localhost:5173".into()),
            },
            Script {
                id: "test".into(),
                name: "Test".into(),
                command: "cargo test --workspace".into(),
                icon: Icon::Test,
                run_on_worktree_create: false,
                run_on_settle: false,
                stop_on_settle: false,
                preview_url: None,
            },
        ],
        skipped: Vec::new(),
    }
}

fn listed(s: &mut State, runs: Vec<ScriptRun>) {
    crate::scenes::streaming(s);
    let thread: ThreadId = THREAD.into();
    s.scripts.listed.insert(
        thread.clone(),
        Scripts {
            config: Some(config()),
            error: None,
            trusted: true,
            runs,
        },
    );
    // Listed already: a scene's poll doesn't ask.
    s.scripts.asked = Some((thread, f64::MAX / 2.0));
}

pub fn menu(s: &mut State) {
    listed(
        s,
        vec![ScriptRun {
            script: "setup".into(),
            name: "Setup".into(),
            terminal: TerminalId::parse("script-setup").expect("an id"),
            status: Status::Exited { code: Some(0) },
            ports: Vec::new(),
            preview_url: None,
            why: Why::WorktreeCreated,
            started_at: crate::scenes::SCENE_EPOCH,
        }],
    );
    s.scripts.menu = true;
}

pub fn running(s: &mut State) {
    listed(
        s,
        vec![ScriptRun {
            script: "dev".into(),
            name: "Dev".into(),
            terminal: TerminalId::parse("script-dev").expect("an id"),
            status: Status::Running,
            ports: vec![5173, 24678],
            preview_url: Some("http://localhost:5173".into()),
            why: Why::User,
            started_at: crate::scenes::SCENE_EPOCH,
        }],
    );
    s.scripts.menu = true;
}

pub fn restore(s: &mut State) {
    crate::git::actions_scenes::review_changes(s);
    let run = s
        .thread()
        .and_then(|v| v.runs.last())
        .map(|r| r.id.clone())
        .unwrap_or_else(|| "r1".into());
    let file = |path: &str, change, yours| RestoreFile {
        path: path.into(),
        change,
        yours,
    };
    s.scripts.restore = Some(Restore {
        excluded: ["notes/plan.md".to_string()].into_iter().collect(),
        thread: THREAD.into(),
        run: run.clone(),
        asking: None,
        plan: Some(RestorePlan {
            run,
            now: "4b825dc".into(),
            files: vec![
                file("notes/plan.md", FileChange::Modified, true),
                file("git/panel.rs", FileChange::Modified, false),
                file("git/panel_tests.rs", FileChange::Modified, false),
            ],
            more: 0,
            yours: 1,
            later_turns: 0,
        }),
        restoring: None,
        error: None,
        then_edit: None,
    });
}

pub fn review(s: &mut State) {
    crate::git::scenes::diff_turn(s);
    s.composer.set_draft("Tighten these before we ship.");
    let path = "crates/ftll-commander/src/outbox.rs".to_owned();
    s.scripts.review.draft = Some(super::review::Draft {
        thread: THREAD.into(),
        path: path.clone(),
        range: LineRange {
            file: 0,
            start: LineRef::new(Side::New, 42),
            end: LineRef::new(Side::New, 44),
        },
        field: TextEdit::new("Say why a missing decision is no effect, not an error"),
    });
    s.review_save();
    s.scripts.review.draft = Some(super::review::Draft {
        thread: THREAD.into(),
        path,
        range: LineRange::line(0, LineRef::new(Side::New, 46)),
        field: TextEdit::new("Name the field"),
    });
    s.review_sync();
}

pub fn comments(s: &mut State) {
    crate::git::actions_scenes::review_changes(s);
    s.composer.set_draft("Tighten these before we ship.");
    s.scripts.review.draft = Some(super::review::Draft {
        thread: THREAD.into(),
        path: "git/panel.rs".into(),
        range: LineRange::line(0, LineRef::new(Side::New, 127)),
        field: TextEdit::new("Can the anchor point into a folded line?"),
    });
    s.review_save();
    s.open_review();
    s.scripts.review.sheet.as_mut().unwrap().note = TextEdit::new("Please cover folded lines in the test.");
}
