//! Onboarding, driven the way a person drives it: keys and presses through `rune::Runtime`, the
//! commander's answers folded in as `Update`s. Navigation, skip and resume, a failing agent check,
//! and an import cancelled while the commander works.

use std::sync::{Arc, Mutex};

use ftll_client::{Connection, Outbox, Update};
use ftll_protocol::setup::{self, Check, Fix, Found, Progress, Report, Scan, Source, Step, Verdict};
use ftll_protocol::{Command, ErrorCode, MachineId, Reply, RequestId, RpcError, ThreadId};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

use crate::app::State;
use crate::view;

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
    /// The commands sent so far, `setup.save` left out (every step sends one).
    fn asked(&self) -> Vec<Command> {
        self.sent
            .lock()
            .unwrap()
            .iter()
            .filter(|c| !matches!(c, Command::Setup(setup::Command::Save { .. })))
            .cloned()
            .collect()
    }

    /// The id of the last command matching `pick`.
    fn id_of(&self, pick: impl Fn(&Command) -> bool) -> RequestId {
        let sent = self.sent.lock().unwrap();
        let at = sent.iter().rposition(pick).expect("sent");
        RequestId(format!("r{}", at + 1))
    }

    fn saved(&self) -> Option<Progress> {
        self.sent.lock().unwrap().iter().rev().find_map(|c| match c {
            Command::Setup(setup::Command::Save { progress }) => Some(progress.clone()),
            _ => None,
        })
    }
}

fn runtime(scene: fn(&mut State)) -> (Runtime<State>, Arc<Recorder>) {
    runtime_sized(scene, (1180.0, 760.0))
}

/// [`runtime`] in a window `size` points big, for Settings › This Mac, whose cards run long.
fn runtime_sized(scene: fn(&mut State), size: (f32, f32)) -> (Runtime<State>, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let mut state = State::default();
    scene(&mut state);
    state.outbox = Some(recorder.clone());
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut rt = Runtime::new(state, view, size, env);
    rt.on_key = Some(crate::app::on_key);
    rt.frame(0.0);
    (rt, recorder)
}

fn key(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(1.0 / 60.0);
}

fn enter(rt: &mut Runtime<State>) {
    key(rt, Key::Enter, Mods::default());
}

fn reply(rt: &mut Runtime<State>, request: RequestId, reply: Reply) {
    rt.update(move |s: &mut State, _| s.apply(Update::Replied { request, reply }));
    rt.frame(1.0 / 60.0);
}

fn report(ok: bool) -> Report {
    Report {
        machine: MachineId("forge".into()),
        checks: vec![if ok {
            Check {
                id: "opencode".into(),
                verdict: Verdict::Ok,
                sentence: "OpenCode 2.4.6 is installed (/usr/local/bin/opencode).".into(),
                next: None,
                fix: None,
            }
        } else {
            Check {
                id: "opencode".into(),
                verdict: Verdict::Fail,
                sentence: "OpenCode isn't installed: there is no opencode.".into(),
                next: Some("Install OpenCode 2.4.6.".into()),
                fix: Some(Fix::InstallOpenCode),
            }
        }],
        harness: ok.then(|| "OpenCode 2.4.6".into()),
    }
}

fn scan() -> Scan {
    let found = |item: &str| Found {
        source: Source::Claude,
        item: item.into(),
        from: "~/.claude.json".into(),
        detail: "local: npx server".into(),
        secrets: vec![],
    };
    Scan {
        machine: "forge".into(),
        found: vec![found("mcp:github"), found("skill:review")],
        notes: vec![],
    }
}

/// Use a different name from the example so a hard-coded Iris fails the live setup checks.
fn connected(s: &mut State) {
    s.store.connection = Connection::Connected {
        machine: MachineId("forge".into()),
    };
}

/// The launch does not run again when the user backs up. Reduce Motion opens
/// the role choice immediately. Neither path leaves an idle timer behind.
#[test]
fn first_launch_settles_and_returns_to_the_role_choice() {
    for reduced in [false, true] {
        let mut s = State::default();
        connected(&mut s);
        s.first_launch();
        let mut rt = Runtime::new(
            s,
            view,
            (1180., 760.),
            Env {
                system_dark: true,
                scale: 2.,
            },
        );
        rt.poll = Some(crate::app::poll);
        rt.on_key = Some(crate::app::on_key);
        rt.set_system_reduced_motion(reduced);
        rt.frame(0.);
        assert_eq!(rt.find("onboarding-launch").is_some(), !reduced);
        let mut handoff = Vec::new();
        for _ in 0..150 {
            rt.frame(1. / 60.);
            if let Some(([_, _, width, _], opacity)) = rt.presented("onboarding-mark") {
                assert!(opacity > 0.9, "lost the mark during handoff");
                assert!(rt.find("role-client").is_some());
                handoff.push(width);
            }
        }
        assert!(rt.find("welcome").is_some());
        let docked = *handoff.last().unwrap();
        let traveled = handoff.iter().any(|&w| w > docked + 1.);
        assert_eq!(traveled, !reduced, "mark widths {handoff:?}");
        assert!(handoff.windows(2).all(|w| w[1] <= w[0] + 0.5), "{handoff:?}");
        assert!(rt.next_wake().is_none());
        enter(&mut rt);
        assert!(rt.find("step-Agent").is_some());
        key(&mut rt, Key::Escape, Mods::default());
        assert!(rt.find("welcome").is_some());
        assert!(rt.find("onboarding-launch").is_none());
    }
    let (mut hidden, _) = runtime(super::scenes::launch);
    hidden.poll = Some(crate::app::poll);
    hidden.set_live_visible(false);
    hidden.frame(1. / 60.);
    assert!(hidden.state.onboarding.launch.is_none());
    hidden.set_live_visible(true);
    hidden.frame(1. / 60.);
    assert!(hidden.find("welcome").is_some());
}

/// The poster is available before the decoder and under Reduce Motion. The
/// animated texture can cross a loop boundary without committing the form.
#[test]
fn welcome_strand_only_plays_on_the_visible_remote_choice() {
    let (mut rt, _) = runtime_sized(super::scenes::welcome, (1440., 900.));
    rt.poll = Some(crate::app::poll);
    assert!(rt.find("mercury-still").is_some());
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some("Iris")));
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Construct · Another machine"))
    );
    let image = rt.state.onboarding.links.borrow()[0].1.image().unwrap().clone();
    let limit = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !image.is_ready() {
        assert!(std::time::Instant::now() < limit, "strand did not decode");
        std::thread::yield_now();
    }
    let ends = image.frame_ends().expect("animated WebP");
    assert_eq!(ends.len(), 72);
    for (i, end) in ends.iter().enumerate() {
        assert!((end - (i + 1) as f64 * 0.05).abs() < 1e-6);
    }
    rt.frame(0.);
    rt.settle_all();
    rt.frame(1.);
    assert!(rt.find("mercury").is_some());
    let commits = rt.stats.commits;
    let start = rt.wake_deadline().expect("the first frame has a deadline");
    for i in 1..=73 {
        let due = start + f64::from(i) * 0.05;
        // Sample one millisecond after each frame boundary.
        rt.frame(start + f64::from(i - 1) * 0.05 + 0.001 - rt.clock());
        assert!((rt.wake_deadline().unwrap() - due).abs() < 1e-6);
    }
    assert_eq!(rt.stats.commits, commits);

    let idle = |rt: &mut Runtime<State>| {
        rt.frame(0.);
        rt.settle_all();
        rt.frame(1.);
        assert_eq!(rt.next_wake(), None);
        assert!(!rt.frame(1.));
    };
    rt.set_live_visible(false);
    idle(&mut rt);
    rt.set_live_visible(true);
    rt.frame(0.1);
    assert!(rt.next_wake().is_some());
    rt.set_system_reduced_motion(true);
    idle(&mut rt);
    assert!(rt.find("mercury-still").is_some());
    rt.set_system_reduced_motion(false);
    rt.set_viewport((640., 760.), 2.);
    idle(&mut rt);
    assert!(rt.find("onboarding-panel").is_none());
    rt.set_viewport((1440., 900.), 2.);
    rt.frame(0.);
    assert!(rt.find("mercury").is_some());
    key(&mut rt, Key::Down, Mods::default());
    idle(&mut rt);
    assert!(rt.find("topology-Local").is_some());
    key(&mut rt, Key::Up, Mods::default());
    enter(&mut rt);
    rt.frame(0.);
    assert!(
        rt.state
            .onboarding
            .links
            .borrow()
            .iter()
            .all(|(link, _)| *link == super::Link::Fleet)
    );
    assert!(rt.find("topology-Pair").is_some());
}

#[test]
fn paper_links_share_one_decoder_per_loop_and_sleep_offscreen() {
    use super::{Link, scenes};
    for (scene, expected) in [
        (scenes::paired as fn(&mut State), &[Link::Fleet][..]),
        (
            |s| {
                scenes::machines_joined(s);
                // The previous worker joined. No second invitation counts down.
                s.onboarding.pairing = None;
            },
            &[Link::Radial],
        ),
        (scenes::tour_setup, &[Link::Shared]),
        (scenes::tour_direct, &[Link::Direct]),
        (scenes::tour_swarm, &[Link::Swarms]),
        (scenes::tour_chief, &[Link::Chief]),
        (scenes::tour_routing, &[Link::Routing]),
        (scenes::tour_sharing, &[Link::Maya]),
        (scenes::tour_brief, &[Link::Local, Link::Sync]),
    ] {
        let (mut rt, _) = runtime_sized(scene, (1440., 900.));
        rt.poll = Some(crate::app::poll);
        {
            let links = rt.state.onboarding.links.borrow();
            assert_eq!(links.len(), expected.len());
            for ((id, player), link) in links.iter().zip(expected) {
                assert_eq!(id, link);
                let image = player.image().unwrap();
                image.wait().unwrap();
                assert_eq!(image.frame_count(), 60, "{id:?}");
                assert!((image.duration().unwrap() - 3.6).abs() < 1e-6);
                assert!(image.decoded_bytes() < 32 * 1024 * 1024);
            }
        }
        rt.frame(0.);
        rt.settle_all();
        rt.frame(1.);
        assert!(rt.find("mercury").is_some(), "{expected:?}");
        let commits = rt.stats.commits;
        for _ in 0..62 {
            let wake = rt.next_wake().expect("the visible link advances");
            assert!(wake.as_secs_f64() <= 0.061);
            rt.frame(wake.as_secs_f64() + 0.001);
        }
        assert_eq!(commits, rt.stats.commits, "{expected:?}");
        rt.set_live_visible(false);
        rt.frame(1.);
        assert_eq!(rt.next_wake(), None, "{expected:?}");
        rt.set_system_reduced_motion(true);
        rt.set_live_visible(true);
        rt.frame(0.);
        rt.settle_all();
        rt.frame(1.);
        assert!(rt.find("mercury-still").is_some());
        assert_eq!(rt.next_wake(), None);
        rt.update(|s, _| s.onboarding.open = false);
        rt.frame(0.);
        assert!(rt.state.onboarding.links.borrow().is_empty());
    }
}

/// Welcome to Done with keys only: each step's real command goes out, its answer settles its
/// saved fact, esc goes back with choices kept, ⌘. skips where that is safe, and Done opens the
/// first project's first thread.
#[test]
fn keys_alone_walk_every_step_and_each_sends_its_command() {
    let (mut rt, rec) = runtime(|s| {
        connected(s);
        super::scenes::welcome(s);
        s.store.connection = Connection::Connected {
            machine: MachineId("forge".into()),
        };
    });
    assert!(rt.find("welcome").is_some());
    // Roles (O2): already linked to this Mac's commander, the welcome highlights it, and ↵ moves
    // straight on to the agent check.
    assert_eq!(
        super::primary_action(&rt.state).as_deref(),
        Some("Set up this Mac")
    );
    enter(&mut rt);
    assert_eq!(
        rt.state.onboarding.fact(Step::Commander),
        Some("forge is the commander")
    );
    // The agent check runs on arrival; Continue waits for it.
    assert_eq!(rt.state.onboarding.step, Step::Agent);
    assert_eq!(
        rec.asked(),
        [Command::Setup(setup::Command::Doctor { machine: None })]
    );
    assert!(rt.find("agent-background").is_some());
    assert!(rt.find("onboarding-continue").is_none());
    assert!(rt.find("onboarding-progress").is_some());
    let doctor = rec.id_of(|c| matches!(c, Command::Setup(setup::Command::Doctor { .. })));
    reply(
        &mut rt,
        doctor,
        Reply::Setup(setup::Reply::Report { report: report(true) }),
    );
    assert!(rt.find("check-opencode").is_some());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("The agent is ready."))
    );
    enter(&mut rt);
    assert_eq!(
        rt.state.onboarding.fact(Step::Agent),
        Some("OpenCode 2.4.6 is ready")
    );
    // Connect an account (BYOK, K1): the Accounts add sheet's body in the step, the commander's
    // accounts asked for.
    assert!(rt.state.onboarding.connect() && rt.find("account-inline").is_some());
    assert!(
        rec.asked()
            .iter()
            .any(|c| matches!(c, Command::Account(ftll_protocol::credential::Command::List)))
    );
    assert_eq!(
        super::primary_action(&rt.state).as_deref(),
        Some("Continue without an account")
    );
    assert!(rt.find("onboarding-skip").is_none(), "one way out: Continue");
    // A key typed and not yet added isn't thrown away: Continue adds it, and moves on only once
    // the commander keeps it.
    rt.state.settings.accounts.path = crate::settings::accounts::Path::Key;
    rt.state.settings.accounts.provider = Some("openai".into());
    rt.frame(1.0 / 60.0);
    rt.click("account-key");
    rt.paste("sk-onboarding-NEVERSHOWN");
    rt.frame(1.0 / 60.0);
    rt.click("onboarding-continue");
    rt.frame(1.0 / 60.0);
    let add = rec.id_of(|c| {
        matches!(c, Command::Account(ftll_protocol::credential::Command::AddKey { key, .. }) if key.expose() == "sk-onboarding-NEVERSHOWN")
    });
    assert!(rt.state.settings.accounts.key.text.is_empty(), "wiped once sent");
    assert!(rt.state.onboarding.connect(), "still here until it's kept");
    reply(&mut rt, add, Reply::Accepted);
    assert!(!rt.state.onboarding.connect());
    assert_eq!(rt.state.onboarding.step, Step::Import);
    // Import: a dry run first, then only what the user kept.
    assert_eq!(rt.state.onboarding.step, Step::Import);
    let scan_id = rec.id_of(|c| matches!(c, Command::Setup(setup::Command::ImportScan { .. })));
    reply(
        &mut rt,
        scan_id,
        Reply::Setup(setup::Reply::Scan { scan: scan() }),
    );
    // F3: none, all, and a tool's group at once, before one item by hand.
    rt.click("found-select-none");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.onboarding.kept.is_empty());
    rt.click("found-group-claude-code");
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.onboarding.kept.len(), 2, "the group's select all");
    rt.click("found-group-claude-code");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.onboarding.kept.is_empty(), "and its select none");
    rt.click("found-select-all");
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.onboarding.kept.len(), 2);
    rt.click("found-skill:review");
    rt.frame(1.0 / 60.0);
    enter(&mut rt);
    let apply = rec.asked().pop().unwrap();
    assert_eq!(
        apply,
        Command::Setup(setup::Command::ImportApply {
            sources: Source::ALL.to_vec(),
            items: vec!["mcp:github".into()],
        })
    );
    let apply_id = rec.id_of(|c| matches!(c, Command::Setup(setup::Command::ImportApply { .. })));
    let imported = setup::Imported {
        loadout: "imported".into(),
        items: vec!["mcp:github".into()],
        stored: vec![],
        unset: vec![],
    };
    reply(
        &mut rt,
        apply_id,
        Reply::Setup(setup::Reply::Imported { imported }),
    );
    enter(&mut rt);
    assert_eq!(
        rt.state.onboarding.fact(Step::Import),
        Some("Brought 1 item from forge")
    );
    // Tools: per machine, so nothing is installed.
    assert_eq!(rt.state.onboarding.step, Step::Tools);
    let status = rec.id_of(|c| matches!(c, Command::Executor(_)));
    let off = ftll_protocol::executor::Status {
        mode: ftll_protocol::executor::Mode::Off,
        state: ftll_protocol::executor::State::Off,
        url: None,
        version: None,
        pinned: ftll_protocol::executor::PINNED.into(),
        detail: None,
        next: None,
    };
    reply(
        &mut rt,
        status,
        Reply::Executor(ftll_protocol::executor::Reply::Status { status: off }),
    );
    assert_eq!(
        super::primary_action(&rt.state).as_deref(),
        Some("Install and continue")
    );
    rt.click("tools-per-machine");
    rt.frame(1.0 / 60.0);
    enter(&mut rt);
    assert_eq!(
        rt.state.onboarding.fact(Step::Tools),
        Some("Tools stay per machine")
    );
    // Project: skipped with ⌘., then esc comes back to it.
    assert_eq!(rt.state.onboarding.step, Step::Project);
    let cmd = Mods {
        cmd: true,
        ..Mods::default()
    };
    key(&mut rt, Key::Command('.'), cmd);
    assert_eq!(rt.state.onboarding.step, Step::Machines);
    assert_eq!(rt.state.onboarding.fact(Step::Project), Some("No project yet"));
    key(&mut rt, Key::Escape, Mods::default());
    assert_eq!(rt.state.onboarding.step, Step::Project);
    // Repos, not folders (G1): the first project is a repository, added through the commander.
    rt.click("project-repo");
    rt.paste("octocat/app");
    rt.frame(1.0 / 60.0);
    enter(&mut rt);
    let add = rec.id_of(|c| {
        c == &Command::Placement(ftll_protocol::placement::Command::RepoAdd {
            destination: None,
            url: "https://github.com/octocat/app.git".into(),
            machine: None,
        })
    });
    let project = ftll_protocol::Project {
        id: "p-app".into(),
        name: "app".into(),
        path: "/src/app".into(),
        created_at: 0,
        sidebar: Default::default(),
        checkouts: vec![],
        trust: Default::default(),
        git: None,
        remote: None,
        repo: None,
    };
    reply(&mut rt, add, Reply::Project { project });
    assert_eq!(
        crate::settings::device_str(&rt.state, "worktrees.new_threads"),
        "worktree",
        "the worktree choice outlives the app"
    );
    rt.click("project-another");
    rt.frame(1. / 60.);
    rt.paste("octocat/other");
    rt.frame(1. / 60.);
    assert_eq!(rt.state.onboarding.repo.text, "octocat/other");
    key(&mut rt, Key::Escape, Mods::default());
    assert!(rt.find("project-facts").is_some());
    assert!(rt.state.onboarding.repo.text.is_empty());
    enter(&mut rt);
    assert_eq!(
        rt.state.onboarding.fact(Step::Project),
        Some("app is the first project")
    );
    rt.click("machine-later");
    rt.frame(1. / 60.);
    assert_eq!(rt.state.onboarding.step, Step::Done);
    assert!(rt.find("done-facts").is_some());
    for page in [
        "tour-Commander",
        "tour-Setup",
        "tour-Direct",
        "tour-Swarm",
        "tour-Chief",
        "tour-Routing",
        "tour-Builds",
        "tour-Issues",
        "tour-Devices",
        "tour-Scenes",
        "tour-Review",
        "tour-Autopilot",
        "tour-Dreams",
        "tour-Sharing",
        "tour-Brief",
    ] {
        enter(&mut rt);
        assert!(rt.find(page).is_some(), "{page}");
        assert_eq!(rt.find("tour-coming-soon").is_some(), page == "tour-Sharing");
        if page == "tour-Autopilot" {
            let before = rec.asked().len();
            assert!(
                rt.elements()
                    .iter()
                    .any(|e| e.key.as_deref() == Some("example-ap-switch") && e.inert)
            );
            rt.click("onboarding-back");
            rt.frame(1. / 60.);
            assert!(rt.find("tour-Review").is_some());
            enter(&mut rt);
            assert!(rt.find("tour-Autopilot").is_some());
            assert_eq!(rec.asked().len(), before);
        }
        assert!(!rec.saved().unwrap().finished);
    }
    enter(&mut rt);
    assert!(!rt.state.onboarding.open, "into the app");
    assert!(
        matches!(rec.asked().last(), Some(Command::ThreadCreate { project, workspace, .. })
            if project.as_str() == "p-app"
                && matches!(workspace, ftll_protocol::WorkspaceChoice::NewWorktree { .. })),
        "the first project's first thread, in a worktree"
    );
    assert!(
        rec.saved().is_some_and(|p| p.finished),
        "the construct keeps it finished"
    );
}

/// A connection asks where onboarding is: unfinished, it opens at the saved step with its facts
/// in the ledger; finished, the app opens as usual.
#[test]
fn a_restart_resumes_at_the_saved_step() {
    let (mut rt, rec) = runtime(connected);
    rt.update(|s: &mut State, _| {
        s.apply(Update::Connected {
            machine: MachineId("forge".into()),
            log: "log".into(),
        })
    });
    assert_eq!(rec.asked(), [Command::Setup(setup::Command::State)]);
    let progress = Progress {
        step: Step::Tools,
        finished: false,
        facts: vec![setup::Fact {
            step: Step::Commander,
            text: "forge is the commander".into(),
        }],
        saved: Some(1),
        // F3: the commander names its folder; the copy follows it, not a fixed `~/.ftll`.
        folder: Some("~/ftll-dogfood".into()),
    };
    reply(
        &mut rt,
        "r1".into(),
        Reply::Setup(setup::Reply::Progress { progress }),
    );
    assert!(rt.state.onboarding.open);
    assert_eq!(rt.state.onboarding.step, Step::Tools);
    assert!(rt.find("step-Tools").is_some());
    assert_eq!(rt.state.onboarding.folder(), "~/ftll-dogfood");
    assert!(
        rec.asked()
            .contains(&Command::Executor(ftll_protocol::executor::Command::Status)),
        "the resumed step runs what it runs on arrival"
    );
    // Quit after the project was added: Done still knows it, says its thread waits, and opens it
    // where the project step said, in a worktree (kept as the device's setting).
    let (mut rt, rec) = runtime(|s| {
        connected(s);
        s.set_setting("worktrees.new_threads", Some(serde_json::Value::from("worktree")));
        for (id, name, created_at) in [("p-other", "other", 5), ("p-app", "app", 1)] {
            s.store.shell.projects.push(ftll_protocol::Project {
                id: id.into(),
                name: name.into(),
                path: format!("/src/{name}"),
                created_at,
                sidebar: Default::default(),
                checkouts: vec![],
                trust: Default::default(),
                git: None,
                remote: None,
                repo: None,
            });
        }
    });
    let progress = Progress {
        step: Step::Done,
        finished: false,
        facts: vec![setup::Fact {
            step: Step::Project,
            text: "app is the first project".into(),
        }],
        saved: Some(1),
        folder: None,
    };
    rt.update(|s: &mut State, _| {
        s.apply(Update::Connected {
            machine: MachineId("forge".into()),
            log: "log".into(),
        })
    });
    reply(
        &mut rt,
        "r1".into(),
        Reply::Setup(setup::Reply::Progress { progress }),
    );
    assert_eq!(rt.state.onboarding.step, Step::Done);
    assert_eq!(super::primary_action(&rt.state).as_deref(), Some("Take the tour"));
    rt.click("open-ftll");
    rt.frame(1. / 60.);
    assert!(
        matches!(rec.asked().last(), Some(Command::ThreadCreate { project, workspace, .. })
            if project.as_str() == "p-app"
                && matches!(workspace, ftll_protocol::WorkspaceChoice::NewWorktree { .. })),
        "the first project's thread, in a worktree, also after a resume"
    );
    // Finished elsewhere: nothing opens.
    let (mut rt, _) = runtime(connected);
    rt.update(|s: &mut State, _| {
        s.apply(Update::Connected {
            machine: MachineId("forge".into()),
            log: "log".into(),
        })
    });
    let progress = Progress {
        finished: true,
        ..Progress::default()
    };
    reply(
        &mut rt,
        "r1".into(),
        Reply::Setup(setup::Reply::Progress { progress }),
    );
    assert!(!rt.state.onboarding.open);
}

/// A failed check names its one fix on the button; ↵ runs it on the machine; a fix that fails
/// says why and leaves the step where it was.
#[test]
fn a_failing_agent_check_offers_its_fix_and_reports_its_failure() {
    let (mut rt, rec) = runtime(|s| {
        super::scenes::agent_ready(s);
        connected(s);
        s.onboarding.report = Some(report(false));
    });
    assert_eq!(super::primary_action(&rt.state).as_deref(), Some("Install"));
    enter(&mut rt);
    assert_eq!(
        rec.asked(),
        [Command::Setup(setup::Command::Fix {
            fix: Fix::InstallOpenCode,
            machine: None,
        })]
    );
    assert!(
        rt.find("onboarding-progress").is_some(),
        "it shows the work running"
    );
    rt.update(|s: &mut State, _| s.onboarding_continue());
    assert_eq!(rec.asked().len(), 1, "no second fix while one runs");
    rt.update(|s: &mut State, _| {
        s.apply(Update::Failed {
            request: "r1".into(),
            command: None,
            error: RpcError::new(ErrorCode::Backend, "npm didn't run (No such file)"),
        })
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.onboarding.step, Step::Agent);
    assert_eq!(
        rt.state.onboarding.error.as_deref(),
        Some("Npm didn't run (No such file).")
    );
    assert!(rt.find("onboarding-error").is_some());
    assert_eq!(
        super::primary_action(&rt.state).as_deref(),
        Some("Install"),
        "try again"
    );
}

/// Stopping the wait drops the import's late answer: the step shows nothing was confirmed as
/// copied, sends nothing more, and a new import can start.
/// F3: ⌘. skips the import while its scan still reads, and the scan's late answer is dropped.
#[test]
fn skipping_works_while_the_scan_reads() {
    let (mut rt, rec) = runtime(|s| {
        connected(s);
        s.onboarding.open = true;
    });
    rt.update(|s, _| s.onboarding_go(Step::Import));
    rt.frame(1.0 / 60.0);
    let scan_id = rec.id_of(|c| matches!(c, Command::Setup(setup::Command::ImportScan { .. })));
    assert!(rt.state.onboarding.scanning.busy());
    let cmd = Mods {
        cmd: true,
        ..Mods::default()
    };
    key(&mut rt, Key::Command('.'), cmd);
    assert_eq!(rt.state.onboarding.step, Step::Tools);
    assert_eq!(
        rt.state.onboarding.fact(Step::Import),
        Some("Nothing brought over")
    );
    reply(
        &mut rt,
        scan_id,
        Reply::Setup(setup::Reply::Scan { scan: scan() }),
    );
    assert!(rt.state.onboarding.scan.is_none(), "the late scan is dropped");
}

#[test]
fn a_cancelled_import_ignores_its_late_answer() {
    let (mut rt, rec) = runtime(|s| {
        super::scenes::import(s);
        connected(s);
    });
    enter(&mut rt);
    let apply = rec.id_of(|c| matches!(c, Command::Setup(setup::Command::ImportApply { .. })));
    rt.click("setup-hide");
    rt.frame(1. / 60.);
    assert!(rt.state.onboarding.applying.busy());
    rt.click("import-cancel");
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.onboarding.applying.busy());
    assert!(rt.state.onboarding.error.is_some());
    let imported = setup::Imported {
        loadout: "imported".into(),
        items: vec!["mcp:github".into()],
        stored: vec![],
        unset: vec![],
    };
    let before = rec.asked().len();
    reply(&mut rt, apply, Reply::Setup(setup::Reply::Imported { imported }));
    assert!(
        rt.state.onboarding.imported.is_none(),
        "the stale answer is dropped"
    );
    assert_eq!(rec.asked().len(), before);
    enter(&mut rt);
    assert!(
        matches!(
            rec.asked().last(),
            Some(Command::Setup(setup::Command::ImportApply { .. }))
        ),
        "a new import starts"
    );
}

#[test]
fn accounts_only_offer_available_sign_ins_and_keep_the_free_path() {
    let (mut rt, _) = runtime(super::scenes::accounts);
    assert_eq!(
        super::primary_action(&rt.state).as_deref(),
        Some("Use free models")
    );
    assert!(
        rt.find("account-provider-anthropic").is_none(),
        "no sign-in method"
    );
    assert!(rt.find("account-provider-xai").is_none(), "disabled provider");
    rt.click("account-provider-openai");
    rt.frame(1. / 60.);
    assert!(rt.find("account-submit").is_some());
    rt.click("account-provider-change");
    rt.frame(1. / 60.);
    rt.click("account-path-Paste a key");
    rt.frame(1. / 60.);
    assert!(rt.find("account-filter").is_some());
    rt.click("account-path-Sign in");
    rt.frame(1. / 60.);
    enter(&mut rt);
    assert_eq!(rt.state.onboarding.step, Step::Import);
    assert_eq!(rt.state.onboarding.fact(Step::Accounts), Some("No account yet"));
}

/// A heading can use two lines, as in the tour. It always fits inside the form.
#[test]
fn step_titles_fit_the_form() {
    for (name, scene) in super::scenes::SCENES {
        for width in [1440.0, 1100.0, 900.0] {
            let mut state = State::default();
            scene(&mut state);
            let mut rt = Runtime::new(
                state,
                view,
                (width, 800.0),
                Env {
                    system_dark: true,
                    scale: 2.0,
                },
            );
            rt.frame(0.0);
            if let Some(([x, _, w, h], _)) = rt.presented("step-title") {
                let ([left, _, form, _], _) = rt.presented("onboarding-main").unwrap();
                assert!(
                    x >= left - 0.5 && x + w <= left + form + 0.5,
                    "{name} at {width}: title outside form"
                );
                assert!(h <= 96.5, "{name} at {width}: the title takes {h} pt");
            }
        }
    }
}

/// Executor, recommended and chosen: one press runs the chain one request at a time (a managed
/// Executor, its install, then the `executor` loadout everywhere) and settles the step at the end.
#[test]
fn executor_installs_in_order_then_settles_tools() {
    use ftll_protocol::config;
    use ftll_protocol::executor::{self, Mode, State as Ex};
    let status = |mode: Mode, state: Ex| executor::Status {
        mode,
        state,
        url: None,
        version: None,
        pinned: executor::PINNED.into(),
        detail: None,
        next: None,
    };
    let (mut rt, rec) = runtime(|s| {
        super::scenes::tools(s);
        connected(s);
    });
    enter(&mut rt);
    let last = || rec.asked().pop().unwrap();
    assert_eq!(
        last(),
        Command::Executor(executor::Command::Configure { mode: Mode::Managed })
    );
    let id = rec.id_of(|c| matches!(c, Command::Executor(_)));
    let wrap = |s| Reply::Executor(executor::Reply::Status { status: s });
    reply(&mut rt, id, wrap(status(Mode::Managed, Ex::NotInstalled)));
    assert_eq!(last(), Command::Executor(executor::Command::Install));
    enter(&mut rt);
    assert_eq!(
        last(),
        Command::Executor(executor::Command::Install),
        "↵ waits for the install"
    );
    let id = rec.id_of(|c| matches!(c, Command::Executor(executor::Command::Install)));
    reply(&mut rt, id, wrap(status(Mode::Managed, Ex::Running)));
    assert!(
        matches!(last(), Command::Config(config::Command::Assign { assignment })
        if assignment.loadout == "executor" && assignment.scope == config::Scope::Global)
    );
    let id = rec.id_of(|c| matches!(c, Command::Config(_)));
    reply(
        &mut rt,
        id,
        Reply::Config(config::Reply::Changed {
            rev: Default::default(),
            changed: true,
        }),
    );
    assert_eq!(
        rt.state.onboarding.fact(Step::Tools),
        Some("Executor holds your tools")
    );
    assert_eq!(rt.state.onboarding.step, Step::Project);
}

/// Connect to a commander already running: ↵ opens the Fleet UI's connect dialog, and once the app
/// is linked to that other commander, onboarding gives way to the app on it.
#[test]
fn joining_another_commander_opens_the_app_on_it() {
    let (mut rt, _) = runtime(|s| {
        super::scenes::commander(s);
        connected(s);
    });
    rt.click("commander-join");
    rt.frame(1.0 / 60.0);
    assert_eq!(super::primary_action(&rt.state).as_deref(), Some("Paste a link"));
    enter(&mut rt);
    assert!(rt.state.machines.connect.is_some(), "the connect dialog");
    assert!(rt.state.onboarding.open);
    rt.update(|s: &mut State, _| {
        s.apply(Update::Connected {
            machine: MachineId("tower".into()),
            log: "log-tower".into(),
        })
    });
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.onboarding.open, "the app opens on tower");
}

/// "Set up again" from the command palette's registry reopens onboarding at the commander step.
#[test]
fn set_up_again_is_an_action() {
    let (mut rt, _) = runtime(connected);
    let action = crate::keys::actions::AREAS
        .iter()
        .flat_map(|area| area.iter())
        .find(|a| a.id == "setup.again")
        .expect("registered");
    assert!(action.palette, "offered in ⌘K");
    let run = action.run;
    rt.update(move |s: &mut State, tx| run(s, tx));
    assert!(rt.state.onboarding.open);
    assert_eq!(rt.state.onboarding.step, Step::Commander);
}

/// F3: "Add another machine" makes a link only once other machines can reach the commander.
/// Choosing the LAN there asks the commander to listen on it; the link shows once it does. Where
/// the command line chose, the choice shows why and takes no press.
#[test]
fn a_machine_can_be_added_once_other_machines_reach_the_commander() {
    use ftll_protocol::machine::{self, Network, Reach};
    let (mut rt, rec) = runtime(|s| {
        connected(s);
        s.onboarding.open = true;
    });
    rt.update(|s, _| s.onboarding_go(Step::Machines));
    rt.frame(1.0 / 60.0);
    let read = rec.id_of(|c| matches!(c, Command::Machine(machine::Command::Network)));
    let network = |reach, fixed: Option<&str>| Network {
        reach: Some(reach),
        reach_fixed: fixed.map(str::to_owned),
        ..Network::default()
    };
    reply(
        &mut rt,
        read,
        Reply::Network {
            network: network(Reach::ThisMachine, None),
        },
    );
    assert!(
        rt.find("machine-reach-needed").is_some(),
        "the step says what to turn on"
    );
    assert!(rt.find("machine-add").is_none(), "no link that can't work");
    // Return enables LAN access. Later leaves the network alone.
    assert!(rt.find("onboarding-continue").is_some() && rt.find("onboarding-back").is_some());
    assert!(rt.find("machine-later").is_some());

    rt.click("reach-Other machines");
    rt.frame(1.0 / 60.0);
    let set = rec.id_of(|c| matches!(c, Command::Machine(machine::Command::Reach { reach: Reach::Lan })));
    assert!(
        rt.find("machine-add").is_none(),
        "not until the construct listens there"
    );
    reply(
        &mut rt,
        set,
        Reply::Network {
            network: network(Reach::Lan, None),
        },
    );
    rt.click("machine-add");
    rt.frame(1.0 / 60.0);
    assert!(matches!(
        rec.asked().last(),
        Some(Command::Machine(machine::Command::DevicePair { .. }))
    ));

    // Started with --listen: the choice shows where, says why, and sends nothing.
    let (mut rt, rec) = runtime(|s| {
        connected(s);
        s.onboarding.open = true;
    });
    rt.update(|s, _| s.onboarding_go(Step::Machines));
    rt.frame(1.0 / 60.0);
    let read = rec.id_of(|c| matches!(c, Command::Machine(machine::Command::Network)));
    let why = "The command line chose where this construct listens (--listen loopback).";
    reply(
        &mut rt,
        read,
        Reply::Network {
            network: network(Reach::ThisMachine, Some(why)),
        },
    );
    rt.click("reach-Other machines");
    rt.frame(1.0 / 60.0);
    assert!(
        !rec.asked()
            .iter()
            .any(|c| matches!(c, Command::Machine(machine::Command::Reach { .. })))
    );
    assert!(rt.elements().iter().any(|e| e.text.as_deref() == Some(why)));
}

// Roles (O2)

#[derive(Default)]
struct Starts {
    commander: Mutex<u32>,
    remote: Option<String>,
    asks: Mutex<u32>,
    kept: Mutex<u32>,
    surveys: Mutex<u32>,
    revealed: Mutex<u32>,
    removes: Mutex<Vec<ftll_client::this_mac::Footprint>>,
    scopes: Mutex<Vec<ftll_client::this_mac::Removal>>,
    clients: Mutex<u32>,
    locals: Mutex<u32>,
}

impl crate::machines::Connector for Starts {
    fn join(&self, _: String, _: u64) {}

    fn go_local(&self) {
        *self.locals.lock().unwrap() += 1;
    }

    fn remote(&self) -> Option<String> {
        self.remote.clone()
    }

    fn commander(&self) {
        *self.commander.lock().unwrap() += 1;
    }

    fn browse(&self, _: bool) {}

    fn ask(&self, _: ftll_client::Nearby, _: u64) {
        *self.asks.lock().unwrap() += 1;
    }

    fn stop_ask(&self) {}

    fn keep_running(&self) {
        *self.kept.lock().unwrap() += 1;
    }

    fn show_data_folder(&self) {
        *self.revealed.lock().unwrap() += 1;
    }

    fn survey(&self) {
        *self.surveys.lock().unwrap() += 1;
    }

    fn remove_from_mac(
        &self,
        found: ftll_client::this_mac::Footprint,
        scope: ftll_client::this_mac::Removal,
    ) {
        self.removes.lock().unwrap().push(found);
        self.scopes.lock().unwrap().push(scope);
    }

    fn become_client(&self, _: ftll_client::this_mac::Footprint) {
        *self.clients.lock().unwrap() += 1;
    }

    fn disconnect(&self) {}

    fn remote_key(&self) -> Option<String> {
        None
    }
}

/// A first launch connects to nothing. The welcome asks what this Mac is for, by keys alone: a
/// client opens the connect dialog and starts nothing; the commander starts `ftll up` once, says
/// why if it takes long, and when it answers moves on to the agent check.
#[test]
fn the_role_comes_first_and_only_the_commander_starts_anything() {
    let starts = Arc::new(Starts::default());
    let connector = starts.clone();
    let (mut rt, rec) = runtime(|s| {
        super::scenes::welcome(s);
        s.store.connection = Connection::default();
    });
    rt.update(move |s: &mut State, _| s.machines.connector = Some(connector));
    rt.frame(1.0 / 60.0);
    // A client by default: the case with nothing to start.
    assert_eq!(
        super::primary_action(&rt.state).as_deref(),
        Some("Connect to my construct")
    );
    assert!(rt.find("topology-Welcome").is_some());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("role-client")
                && e.help.as_deref().is_some_and(|h| h.contains("no ports")))
    );
    key(&mut rt, Key::Text("2".into()), Mods::default());
    assert!(rt.find("topology-Local").is_some());
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Run my construct on this Mac"))
    );
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("role-commander")
                && e.help.as_deref().is_some_and(|h| h.contains("ftll up")))
    );
    key(&mut rt, Key::Up, Mods::default());
    assert_eq!(rt.state.role_pick(), ftll_client::role::Role::Client);

    enter(&mut rt);
    assert!(rt.state.machines.connect.is_some(), "the connect dialog");
    assert_eq!(*starts.commander.lock().unwrap(), 0, "a client starts nothing");
    rt.update(|s: &mut State, _| s.close_connect());
    rt.frame(1.0 / 60.0);

    key(&mut rt, Key::Text("2".into()), Mods::default());
    enter(&mut rt);
    enter(&mut rt);
    assert_eq!(*starts.commander.lock().unwrap(), 1, "started once");
    assert_eq!(super::primary_action(&rt.state).as_deref(), Some("Starting FTLL"));
    assert!(rt.find("onboarding-progress").is_some());
    rt.update(|s: &mut State, _| {
        s.apply(Update::Disconnected {
            reason: "connection refused".into(),
        })
    });
    rt.frame(1.0 / 60.0);
    assert!(
        rt.find("welcome-trouble").is_none(),
        "the first tries are expected to fail"
    );
    rt.update(|s: &mut State, _| s.onboarding.now += 30.0);
    rt.frame(1.0 / 60.0);
    assert!(rt.find("welcome-trouble").is_some());

    rt.update(|s: &mut State, _| {
        s.apply(Update::Connected {
            machine: MachineId("forge".into()),
            log: "log-forge".into(),
        })
    });
    rt.frame(1.0 / 60.0);
    assert!(
        rt.state.onboarding.open,
        "a joined construct would close it; this one is ours"
    );
    assert!(rt.find("starting").is_some() && rt.find("welcome-roles").is_none());
    let first = rec.id_of(|c| matches!(c, Command::Setup(setup::Command::State)));
    rt.update(|s, _| {
        s.apply(Update::Disconnected {
            reason: "link dropped".into(),
        });
        s.apply(Update::Connected {
            machine: MachineId("forge".into()),
            log: "new-link".into(),
        });
    });
    reply(
        &mut rt,
        first,
        Reply::Setup(setup::Reply::Progress {
            progress: Progress {
                finished: true,
                ..Progress::default()
            },
        }),
    );
    assert!(rt.find("starting").is_some());
    enter(&mut rt);
    assert_eq!(*starts.commander.lock().unwrap(), 1);
    let state = rec.id_of(|c| matches!(c, Command::Setup(setup::Command::State)));
    reply(
        &mut rt,
        state,
        Reply::Setup(setup::Reply::Progress {
            progress: Progress {
                step: Step::Welcome,
                finished: false,
                facts: Vec::new(),
                saved: None,
                folder: None,
            },
        }),
    );
    assert_eq!(rt.state.onboarding.step, Step::Agent);
    assert_eq!(
        rt.state.onboarding.fact(Step::Commander),
        Some("forge is the commander")
    );
    assert!(
        rec.asked()
            .iter()
            .any(|c| matches!(c, Command::Setup(setup::Command::Doctor { .. })))
    );
}

/// A client on a fresh Mac: whichever commander answers after the connect dialog is the one it
/// joined, and the app opens on it.
#[test]
fn a_fresh_client_opens_on_the_commander_it_joined() {
    let (mut rt, rec) = runtime_sized(
        |s| {
            super::scenes::welcome(s);
            s.store.connection = Connection::default();
        },
        (1440., 900.),
    );
    enter(&mut rt);
    assert!(rt.state.machines.connect.is_some());
    let connector = Arc::new(Starts::default());
    rt.update(move |s, _| s.machines.connector = Some(connector));
    let link = "ftll://10.0.0.2:7420/#aaaqeayeaudaocajbifqydiob4.a4dqobyha4dqobyha4dqobyha4dqobyha4dqobyha4dqobyha4dq";
    let clipboard = rune::clipboard::memory();
    clipboard.set_text(link);
    rt.use_clipboard(&clipboard);
    rt.click("connect-paste");
    rt.frame(1. / 60.);
    rt.frame(1. / 60.);
    assert!(rt.find("connect-go").is_some());
    assert!(rt.state.machines.connect.as_ref().unwrap().link.is_single_line());
    enter(&mut rt);
    assert!(rt.state.machines.connect.as_ref().unwrap().busy.is_some());
    rt.update(move |s, _| s.follow_link(link));
    key(&mut rt, Key::Escape, Mods::default());
    rt.frame(1. / 60.);
    assert!(rt.find("topology-Connecting").is_some());
    rt.update(|s, _| s.joined(1, Ok("tower".into())));
    rt.frame(1. / 60.);
    assert!(rt.find("connecting").is_some());
    assert!(rt.find("welcome").is_none());
    rt.update(|s: &mut State, _| {
        s.apply(Update::Connected {
            machine: MachineId("tower".into()),
            log: "log-tower".into(),
        })
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.find("step-Done").is_some());
    assert!(rt.find("done-login").is_none());
    assert!(rt.elements().iter().any(|e| {
        e.text
            .as_deref()
            .is_some_and(|text| text.starts_with("Connected to your construct on tower."))
    }));
    rt.settle_all();
    let nodes = rt.elements();
    let caption = |word: &str| {
        nodes
            .iter()
            .find(|e| !e.exiting && e.text.as_deref() == Some(word))
            .unwrap_or_else(|| panic!("missing {word}"))
    };
    let host = caption("tower");
    let role = caption("Construct");
    assert_eq!(role.rect[1] - host.rect[1] - host.rect[3], 1.);
    assert!(!host.text_cut && !role.text_cut);
    enter(&mut rt);
    assert!(rt.find("tour-Commander").is_some());
    enter(&mut rt);
    key(&mut rt, Key::Escape, Mods::default());
    assert!(rt.find("tour-Commander").is_some());
    rt.click("onboarding-back");
    rt.frame(1. / 60.);
    assert!(rt.find("step-Done").is_some());
    rt.click("open-ftll");
    rt.frame(1. / 60.);
    assert!(
        rec.saved().is_none(),
        "a client never saves the construct's setup"
    );
    assert!(!rt.state.onboarding.open, "the app opens on tower");
    let (mut asking, _) = runtime(super::scenes::connect_asking);
    assert!(asking.find("connect-phrase").is_some());
    asking.click("connect-use-link");
    asking.frame(1. / 60.);
    assert!(asking.find("connect-link").is_some());
    asking.paste(link);
    asking.frame(1. / 60.);
    assert!(asking.find("connect-go").is_some());
    assert!(
        !asking
            .elements()
            .iter()
            .any(|el| el.text.as_deref().is_some_and(|t| t.contains(link)))
    );
    assert!(asking.find("connect-phrase").is_none());
    asking.update(|s, _| s.asked_phrase(1, "a late answer".into()));
    assert!(asking.state.machines.connect.as_ref().unwrap().asking.is_none());
    // The same link arriving from the OS still needs confirmation. A fast
    // connection can arrive before the app gets the pairing receipt.
    let (mut direct, _) = runtime(super::scenes::launch);
    direct.update(move |s, _| {
        s.machines.connector = Some(Arc::new(Starts::default()));
        s.follow_link(link);
    });
    direct.frame(1. / 60.);
    assert!(direct.find("connect-go").is_some());
    direct.click("connect-go");
    direct.update(|s, _| {
        s.apply(Update::Connected {
            machine: MachineId("tower".into()),
            log: "log-tower".into(),
        });
        s.joined(1, Ok("tower".into()));
    });
    direct.frame(1. / 60.);
    assert!(direct.find("step-Done").is_some());
    // Paired now: later links never bring the commander's own setup to this Mac.
    let paired = Arc::new(Starts {
        remote: Some("tower".into()),
        ..Starts::default()
    });
    rt.update(move |s: &mut State, _| {
        s.machines.connector = Some(paired);
        s.apply(Update::Connected {
            machine: MachineId("tower".into()),
            log: "log-tower".into(),
        })
    });
    rt.frame(1.0 / 60.0);
    assert!(
        !rec.asked()
            .iter()
            .any(|c| matches!(c, Command::Setup(setup::Command::State))),
        "a client asks no setup state"
    );
}

/// "Connect to my commander" is setup's own page, not a dialog over an app this Mac doesn't run:
/// a refused ask says so, ↵ asks again, and esc goes back to the welcome.
#[test]
fn a_refused_ask_can_be_asked_again_from_setups_own_page() {
    let starts = Arc::new(Starts::default());
    let connector = starts.clone();
    let (mut rt, _) = runtime(|s| {
        super::scenes::welcome(s);
    });
    rt.update(move |s: &mut State, _| s.machines.connector = Some(connector));
    enter(&mut rt);
    assert!(rt.find("connect-step").is_some() && rt.find("connect-dialog").is_none());
    rt.update(|s: &mut State, _| crate::machines::scenes::found(s));
    rt.frame(1.0 / 60.0);
    let id = rt.state.machines.connect.as_ref().unwrap().nearby[0].id;
    rt.click(&format!("nearby-ask-{id}"));
    rt.frame(1.0 / 60.0);
    assert!(rt.find("connect-waiting").is_some(), "the live line");
    rt.update(|s: &mut State, _| s.joined(1, Err("The construct denied this device.".into())));
    rt.frame(1.0 / 60.0);
    assert!(rt.find("connect-waiting").is_none() && rt.find("connect-ask-again").is_some());
    enter(&mut rt);
    assert_eq!(*starts.asks.lock().unwrap(), 2, "asked again");
    key(&mut rt, Key::Escape, Mods::default());
    key(&mut rt, Key::Escape, Mods::default());
    assert!(rt.state.machines.connect.is_none());
    assert!(rt.find("welcome").is_some(), "back on the welcome");
}

/// Done on a commander offers "Start FTLL when you log in", on by default. Continue installs the service
/// once and waits for it; a failure says why and keeps setup open, and turning the option off
/// opens the app without it. A success opens the app.
#[test]
fn done_makes_the_commander_a_login_service_unless_turned_off() {
    for works in [false, true] {
        let starts = Arc::new(Starts::default());
        let connector = starts.clone();
        let (mut rt, _) = runtime(super::scenes::done);
        rt.update(move |s: &mut State, _| s.machines.connector = Some(connector));
        rt.frame(1.0 / 60.0);
        assert!(
            rt.find("done-login").is_some() && rt.state.login_chosen(),
            "on by default"
        );
        rt.click("onboarding-continue");
        rt.frame(1. / 60.);
        enter(&mut rt);
        assert_eq!(*starts.kept.lock().unwrap(), 1, "installed once");
        assert!(rt.state.onboarding.open && rt.find("onboarding-progress").is_some());
        if works {
            rt.update(|s: &mut State, _| s.kept_running(Ok(())));
            rt.frame(1.0 / 60.0);
            assert!(rt.find("done-facts").is_some());
            assert!(rt.find("done-login").is_none());
            rt.click("open-ftll");
            rt.frame(1. / 60.);
            assert!(!rt.state.onboarding.open);
            continue;
        }
        rt.update(|s: &mut State, _| s.kept_running(Err("launchctl refused".into())));
        rt.frame(1.0 / 60.0);
        assert!(rt.state.onboarding.open && rt.find("onboarding-error").is_some());
        rt.click("done-login");
        rt.frame(1.0 / 60.0);
        assert!(!rt.state.login_chosen());
        rt.click("onboarding-continue");
        rt.frame(1. / 60.);
        assert_eq!(*starts.kept.lock().unwrap(), 1, "not again");
        assert!(rt.find("done-facts").is_some());
        rt.click("open-ftll");
        rt.frame(1. / 60.);
        assert!(!rt.state.onboarding.open, "opened without the service");
    }
}

/// Settings › This Mac: opening it surveys this Mac; Remove needs its confirm, then removes
/// exactly what the survey found; a failure keeps the confirm open with why; success offers Quit.
#[test]
fn this_mac_removes_what_it_found_only_after_a_confirm() {
    let starts = Arc::new(Starts::default());
    let connector = starts.clone();
    let (mut rt, _) = runtime_sized(
        |s| {
            connected(s);
            s.machines.connector = None;
        },
        (1180.0, 1600.0),
    );
    rt.update(move |s: &mut State, _| {
        s.machines.connector = Some(connector);
        s.open_settings_page(ftll_protocol::settings::Page::ThisMac);
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(*starts.surveys.lock().unwrap(), 1);
    assert!(rt.find("this-mac-loading").is_some());
    let mut found = ftll_client::this_mac::Footprint {
        role: Some(ftll_client::role::Role::Client),
        device: "MacBook Pro · Apple M4 Pro · macOS 26.2".into(),
        keychain: vec!["token".into()],
        keychain_store: "a file only you can read",
        ..Default::default()
    };
    found.folders.push(ftll_client::this_mac::Folder {
        kind: ftll_client::this_mac::FolderKind::Data,
        path: "/tmp/home/.ftll".into(),
        bytes: 4096,
    });
    let answer = found.clone();
    rt.update(move |s: &mut State, _| s.surveyed(answer));
    rt.frame(1.0 / 60.0);
    assert!(rt.find("this-mac-keychain").is_some() && rt.find("this-mac-port").is_none());
    assert!(
        rt.elements().iter().any(|e| e.text.as_deref()
            == Some("This Mac is a viewer. Your construct assigns work to the machines in your fleet.")),
        "a client says it runs no agents"
    );
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some(found.device.as_str()))
    );
    rt.click("this-mac-link");
    rt.frame(1. / 60.);
    assert!(rt.find("this-mac-details").is_some());
    if cfg!(target_os = "macos") {
        rt.click("this-mac-reveal");
        rt.frame(1. / 60.);
        assert_eq!(*starts.revealed.lock().unwrap(), 1);
        assert!(starts.removes.lock().unwrap().is_empty());
    }
    rt.click("this-mac-remove-open");
    rt.frame(1.0 / 60.0);
    assert!(
        starts.removes.lock().unwrap().is_empty(),
        "nothing goes before the confirm"
    );
    rt.click("this-mac-remove-confirm");
    rt.frame(1.0 / 60.0);
    assert_eq!(*starts.removes.lock().unwrap(), [found.clone()]);
    assert_eq!(
        *starts.scopes.lock().unwrap(),
        [ftll_client::this_mac::Removal::App]
    );
    rt.update(|s: &mut State, _| s.removed_from_mac(Err("Could not delete /tmp/home/.ftll".into())));
    rt.frame(1.0 / 60.0);
    assert!(rt.find("this-mac-error").is_some() && rt.find("this-mac-remove-confirm").is_some());
    rt.update(|s: &mut State, _| s.removed_from_mac(Ok(vec!["Deleted /tmp/home/.ftll.".into()])));
    rt.frame(1.0 / 60.0);
    assert!(rt.find("this-mac-quit").is_some());
}

/// O2: a commander's Remove is deliberate. Its key is disabled until the machine's name is typed,
/// ↵ on the open confirm removes nothing (focus starts on Cancel), and esc cancels.
#[test]
fn a_commanders_removal_needs_its_name_typed_and_enter_never_removes() {
    let starts = Arc::new(Starts::default());
    let connector = starts.clone();
    let (mut rt, _) = runtime_sized(connected, (1180.0, 1600.0));
    rt.update(move |s: &mut State, _| {
        s.machines.connector = Some(connector);
        s.open_settings_page(ftll_protocol::settings::Page::ThisMac);
        s.surveyed(ftll_client::this_mac::Footprint {
            role: Some(ftll_client::role::Role::Commander),
            keychain: vec!["commander".into()],
            ..Default::default()
        });
    });
    rt.frame(1.0 / 60.0);
    rt.click("this-mac-remove-open");
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.settings.this_mac.erase && rt.state.settings.this_mac.typed.text.is_empty());
    rt.click("this-mac-erase");
    rt.frame(1.0 / 60.0);
    assert!(
        rt.find("this-mac-backup").is_some(),
        "the way to Backups, before anything goes"
    );
    enter(&mut rt);
    assert!(starts.removes.lock().unwrap().is_empty(), "↵ removes nothing");
    assert!(
        rt.state.settings.this_mac.confirming,
        "and leaves the confirm as it was"
    );
    rt.click("this-mac-remove-confirm");
    rt.frame(1.0 / 60.0);
    assert!(
        starts.removes.lock().unwrap().is_empty(),
        "disabled until the name is typed"
    );
    rt.update(|s: &mut State, _| s.settings.this_mac.typed = rune::TextEdit::new("forg"));
    rt.frame(1.0 / 60.0);
    rt.click("this-mac-remove-confirm");
    rt.frame(1.0 / 60.0);
    assert!(
        starts.removes.lock().unwrap().is_empty(),
        "a near miss isn't the name"
    );
    rt.update(|s: &mut State, _| s.settings.this_mac.typed = rune::TextEdit::new("forge"));
    rt.frame(1.0 / 60.0);
    key(&mut rt, Key::Escape, Mods::default());
    assert!(!rt.state.settings.this_mac.confirming, "esc is Cancel");
    assert!(starts.removes.lock().unwrap().is_empty());
    rt.click("this-mac-remove-open");
    rt.frame(1.0 / 60.0);
    assert!(!rt.state.settings.this_mac.erase && rt.state.settings.this_mac.typed.text.is_empty());
    rt.click("this-mac-erase");
    rt.frame(1.0 / 60.0);
    rt.update(|s: &mut State, _| s.settings.this_mac.typed = rune::TextEdit::new("forge"));
    rt.frame(1.0 / 60.0);
    enter(&mut rt);
    assert!(starts.removes.lock().unwrap().is_empty());
    rt.click("this-mac-remove-confirm");
    rt.frame(1.0 / 60.0);
    assert_eq!(
        *starts.scopes.lock().unwrap(),
        [ftll_client::this_mac::Removal::IncludingConstruct]
    );
    assert_eq!(
        starts.removes.lock().unwrap().len(),
        1,
        "removed once the name matches"
    );
}

/// O2: changing role from Settings › This Mac. A commander's confirm says what stops and what
/// stays; once its FTLL stopped, setup opens on Connect. A client's confirm starts this Mac's own
/// commander and setup waits for it. Nothing changes before the confirm, and esc cancels.
#[test]
fn changing_role_says_what_moves_then_hands_over_to_setup() {
    use ftll_client::role::Role;
    for role in [Role::Commander, Role::Client] {
        let starts = Arc::new(Starts {
            remote: (role == Role::Client).then(|| "hq".into()),
            ..Starts::default()
        });
        let connector = starts.clone();
        let (mut rt, _) = runtime_sized(connected, (1180.0, 1600.0));
        rt.update(move |s: &mut State, _| {
            s.machines.connector = Some(connector);
            s.open_settings_page(ftll_protocol::settings::Page::ThisMac);
            s.surveyed(ftll_client::this_mac::Footprint {
                role: Some(role),
                ..Default::default()
            });
        });
        rt.frame(1.0 / 60.0);
        rt.click("this-mac-change-open");
        rt.frame(1.0 / 60.0);
        key(&mut rt, Key::Escape, Mods::default());
        assert!(!rt.state.settings.this_mac.changing, "esc cancels");
        rt.click("this-mac-change-open");
        rt.frame(1.0 / 60.0);
        assert_eq!(
            (*starts.clients.lock().unwrap(), *starts.locals.lock().unwrap()),
            (0, 0),
            "nothing before the confirm"
        );
        assert_eq!(
            rt.find("this-mac-backup").is_some(),
            role == Role::Commander,
            "a construct is shown the way to Backups"
        );
        if role == Role::Client {
            rt.click("this-mac-change-confirm");
            rt.frame(1.0 / 60.0);
            assert!(rt.find("connect-link").is_some());
            assert_eq!(*starts.locals.lock().unwrap(), 0);
            rt.update(|s, _| {
                s.close_connect();
                s.open_settings_page(ftll_protocol::settings::Page::ThisMac);
            });
            rt.frame(1.0 / 60.0);
            rt.click("this-mac-change-open");
            rt.frame(1.0 / 60.0);
            rt.click("this-mac-local");
            rt.frame(1.0 / 60.0);
        }
        rt.click("this-mac-change-confirm");
        rt.frame(1.0 / 60.0);
        match role {
            Role::Commander => {
                assert_eq!(*starts.clients.lock().unwrap(), 1);
                rt.update(|s: &mut State, _| s.became_client(Err("launchctl refused".into())));
                rt.frame(1.0 / 60.0);
                assert!(rt.find("this-mac-change-error").is_some() && !rt.state.onboarding.open);
                rt.update(|s: &mut State, _| s.became_client(Ok(())));
                rt.frame(1.0 / 60.0);
                assert!(rt.state.onboarding.open && rt.find("connect-step").is_some());
            }
            Role::Client => {
                assert_eq!(*starts.locals.lock().unwrap(), 1, "forgets hq, starts this Mac's");
                assert!(rt.state.onboarding.open && rt.state.onboarding.starting.is_some());
            }
        }
    }
}

#[test]
fn subscription_choices_keep_control_with_the_user() {
    let (mut rt, rec) = runtime_sized(crate::settings::scenes::onboarding_usage, (1350., 900.));
    let detail = |rt: &Runtime<State>, key: &str| {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.key.as_deref() == Some(key))
            .unwrap()
            .text
            .unwrap()
    };
    assert!(detail(&rt, "ob-usage-work").starts_with("Limit reached · Resets in "));
    assert_eq!(detail(&rt, "ob-usage-personal"), "Near limit · 86% used");
    key(&mut rt, Key::Text("+".into()), Mods::default());
    assert!(rt.find("account-provider-openai").is_some());
    key(&mut rt, Key::Escape, Mods::default());
    assert!(rt.find("account-provider-openai").is_none());
    rt.click("ob-manage-work");
    rt.frame(1. / 60.);
    assert!(rt.find("account-manage").is_some());
    key(&mut rt, Key::Escape, Mods::default());
    assert_eq!(rt.state.onboarding.step, Step::Accounts);
    rt.click("ob-add-account");
    rt.frame(1. / 60.);
    assert!(rt.find("account-provider-openai").is_some());
    assert!(rt.find("ob-manage-personal").is_some());
    key(&mut rt, Key::Escape, Mods::default());
    assert!(rt.find("account-provider-openai").is_none());
    rt.update(|s, _| {
        let id = ftll_protocol::credential::AccountId::from("personal");
        let usage = s.settings.accounts.usage.get_mut(&id).unwrap();
        usage.meters[0].reading = ftll_protocol::credential::Reading::Allowance {
            percent: 20,
            limited: false,
        };
    });
    rt.frame(1. / 60.);
    assert_eq!(detail(&rt, "ob-usage-personal"), "Available");
    rt.update(|s, _| s.sidebar.clock = Some(s.sidebar.now() + 90 * 60_000));
    rt.frame(1. / 60.);
    assert_eq!(detail(&rt, "ob-usage-work"), "Usage not reported");
    assert!(!rec.asked().iter().any(|c| matches!(
        c,
        Command::Account(ftll_protocol::credential::Command::Activate { .. })
    )));
    rt.click("ob-add-account");
    rt.frame(1. / 60.);
    rt.click("onboarding-leave");
    rt.frame(1. / 60.);
    assert!(!rt.state.onboarding.open);
    let (mut model, _) = runtime(super::scenes::accounts_first_model);
    assert!(
        model
            .elements()
            .iter()
            .any(|el| el.text.as_deref() == Some("Your model is ready."))
    );
    model.click("ob-add-account");
    model.frame(1. / 60.);
    assert!(model.find("account-provider-openai").is_some());
    let (mut browser, _) = runtime(super::scenes::accounts_chatgpt);
    assert!(browser.find("sign-in-open").is_some());
    browser.click("sign-in-cancel");
    browser.frame(1. / 60.);
    assert!(browser.state.settings.providers.sign_in.is_none());
    assert!(browser.find("account-providers").is_some());
}

#[test]
fn nearby_times_leave_same_named_constructs_distinguishable() {
    let (mut rt, _) = runtime(super::scenes::connect);
    let first = rt.state.machines.connect.as_ref().unwrap().nearby[0].clone();
    assert_eq!(first.name, "Iris");
    let id = first.id;
    let time = format!("discovery-time-{id}");
    let key = format!("nearby-key-{id}");
    assert!(rt.find(&time).is_some() && rt.find(&key).is_none());
    let other = ftll_client::Nearby::sample(42, &first.name, "linux", "127.0.0.1:1234".parse().unwrap());
    let other_key = format!("nearby-key-{}", other.id);
    rt.update(move |s: &mut State, _| s.nearby_seen(ftll_client::Seen::Found(other)));
    rt.frame(1. / 60.);
    assert!(rt.find(&key).is_some() && rt.find(&other_key).is_some());
    assert!(rt.find(&time).is_some());
}

#[test]
fn the_check_can_be_left_or_retried_without_advancing_setup() {
    let (mut repairing, _) = runtime(super::scenes::agent_fixing);
    repairing.click("agent-background");
    repairing.frame(1. / 60.);
    assert!(repairing.state.onboarding.open && repairing.state.onboarding.fixing.busy());
    let (mut rt, _) = runtime(super::scenes::agent_checking);
    key(&mut rt, Key::Escape, Mods::default());
    reply(
        &mut rt,
        "doctor".into(),
        Reply::Setup(setup::Reply::Report { report: report(true) }),
    );
    assert!(rt.state.onboarding.report.is_none());
    assert_eq!(rt.state.onboarding.step, Step::Welcome);
    let (mut rt, rec) = runtime(super::scenes::agent_failed);
    rt.click("agent-details");
    rt.frame(1. / 60.);
    assert!(rt.find("check-details").is_some());
    enter(&mut rt);
    assert!(matches!(
        rec.asked().last(),
        Some(Command::Setup(setup::Command::Doctor { .. }))
    ));
    enter(&mut rt);
    assert!(!rt.state.onboarding.open);
    assert!(rt.state.onboarding.fact(Step::Agent).is_none());
}

#[test]
fn satellite_links_hide_the_invitation_and_expire_before_copy() {
    let (mut rt, rec) = runtime(super::scenes::machines_pairing);
    let secret = rt
        .state
        .onboarding
        .pairing
        .as_ref()
        .unwrap()
        .link
        .split_once('#')
        .unwrap()
        .1;
    assert!(rt.find("pairing-copy").is_some());
    assert!(
        !rt.elements()
            .iter()
            .any(|el| el.text.as_deref().is_some_and(|t| t.contains(secret)))
    );
    rt.update(|s: &mut State, _| s.onboarding.pairing.as_mut().unwrap().expires = 0);
    rt.frame(1. / 60.);
    assert!(rt.find("pairing-copy").is_none() && !rt.state.onboarding.waiting_for_machine());
    rt.click("machine-add");
    rt.frame(1. / 60.);
    assert!(matches!(
        rec.asked().last(),
        Some(Command::Machine(ftll_protocol::machine::Command::DevicePair {
            role: ftll_protocol::link::Role::Satellite,
            ..
        }))
    ));
    let (mut joined, rec) = runtime(super::scenes::machines_joined);
    let diagram = joined.elements();
    assert!(diagram.iter().any(|e| e.text.as_deref() == Some("cedar")));
    let fresh = joined.state.onboarding.pairing.take().unwrap();
    joined.update(|_, _| {});
    joined.frame(1. / 60.);
    assert!(joined.find("pairing-copy").is_none());
    joined.click("machine-add");
    joined.frame(1. / 60.);
    let request = rec.id_of(|c| {
        matches!(
            c,
            Command::Machine(ftll_protocol::machine::Command::DevicePair { .. })
        )
    });
    reply(&mut joined, request, Reply::Pairing { pairing: fresh });
    assert!(joined.find("pairing-copy").is_some() && joined.state.onboarding.waiting_for_machine());
    enter(&mut joined);
    assert!(joined.state.machines.open && !joined.state.onboarding.open);
    assert_eq!(joined.state.fleet.tab, crate::fleet::Tab::Map);
}

#[test]
fn an_empty_scan_can_be_repeated_before_continuing() {
    let (mut rt, rec) = runtime(super::scenes::import_empty);
    rt.click("import-again");
    rt.frame(1. / 60.);
    assert!(rt.state.onboarding.scanning.busy());
    let id = rec.id_of(|c| matches!(c, Command::Setup(setup::Command::ImportScan { .. })));
    reply(&mut rt, id, Reply::Setup(setup::Reply::Scan { scan: scan() }));
    assert!(rt.find("found").is_some());
    rt.click("onboarding-skip");
    rt.frame(1. / 60.);
    assert_eq!(rt.state.onboarding.step, Step::Tools);
}
