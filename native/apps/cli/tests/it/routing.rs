//! Routing through `ftll commander` with satellites as child processes (`docs/COMMANDER.md`
//! §7.2, C4b): the app and the test reach the satellites only through the commander, which
//! places projects and threads on a chosen satellite, routes every command there, fails a send
//! to an offline one at once, and queues one until it is back, across a commander restart too.
//!
//! The satellites run on the scripted backend: this test binary plays one when the fleet starts
//! it so (`scripted_satellite` in `main.rs`). Their "drip N" reply streams N deltas, 5 ms apart.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use ftll_client::{Client as App, ClientConfig, Outbox, Topic, Update};
use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::placement::{self, Delivery, Place};
use ftll_protocol::{
    Command, ErrorCode, Event, EventRecord, LogId, MachineId, Project, Reply, Seq, StreamItem, Thread,
    ThreadId, TurnItemBody,
};
use ftll_testkit::fleet::Launcher;
use ftll_testkit::{Client, Fleet};

mod changes;
mod issues;
mod move_ui;
mod swarms;

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const WAIT: Duration = Duration::from_secs(60);

fn fleet(root: &Path, satellites: usize) -> Fleet {
    let mut fleet = Fleet::with_commander(FTLL, root)
        .unwrap()
        .launch_with(Launcher::this_test_binary("scripted_satellite"));
    for _ in 0..satellites {
        fleet.add_satellite().unwrap();
    }
    fleet
}

async fn machines(client: &mut Client) -> Vec<machine::Machine> {
    let Ok(Reply::Machines { machines }) = client.command(Command::Machine(machine::Command::List)).await
    else {
        panic!("the construct lists machines")
    };
    machines
}

/// Polls the commander's registry until each named machine has `status`.
async fn until_status(fleet: &Fleet, names: &[&str], status: MachineStatus) {
    let mut client = fleet.commander().client().await;
    let deadline = Instant::now() + WAIT;
    loop {
        let known = machines(&mut client).await;
        let there = names
            .iter()
            .all(|name| known.iter().any(|m| m.id.as_str() == *name && m.status == status));
        if there {
            return;
        }
        assert!(Instant::now() < deadline, "{names:?} never {status:?}: {known:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A project on `machine` and a thread placed there, both through the commander.
async fn thread_on(client: &mut Client, folder: &Path, machine: &str) -> (Project, Thread) {
    let add = Command::Placement(placement::Command::ProjectAdd {
        path: folder.to_str().unwrap().into(),
        machine: Some(machine.into()),
        project: None,
    });
    let reply = client.command(add).await;
    let Ok(Reply::Project { project }) = reply else {
        panic!("a project: {reply:?}")
    };
    let create = Command::Placement(placement::Command::ThreadCreate {
        project: project.id.clone(),
        title: None,
        model: None,
        workspace: Default::default(),
        on: Place::Machine {
            machine: machine.into(),
        },
    });
    let Ok(Reply::Thread { thread }) = client.command(create).await else {
        panic!("a thread")
    };
    assert_eq!(thread.machine.as_ref().map(MachineId::as_str), Some(machine));
    (project, thread)
}

fn send(thread: &ThreadId, text: &str) -> Command {
    Command::MessageSend {
        thread: thread.clone(),
        text: text.into(),
        attachments: Default::default(),
        delivery: Default::default(),
    }
}

/// An app linked to the commander, and everything it reported.
struct Watcher {
    app: App,
    rx: mpsc::Receiver<Update>,
    log: Vec<Update>,
}

impl Watcher {
    fn start(fleet: &Fleet) -> Self {
        let (tx, rx) = mpsc::channel();
        let app = App::start(
            ClientConfig {
                addr: fleet.commander().addr,
                launch: None,
                name: "routing test".into(),
                auth: Some(fleet.commander().credential()),
                handshake_timeout: Duration::from_secs(5),
                remote: None,
            },
            move |update| {
                let _ = tx.send(update);
            },
        )
        .unwrap();
        Self {
            app,
            rx,
            log: Vec::new(),
        }
    }

    fn wait(&mut self, what: &str, until: impl Fn(&Update) -> bool) {
        let deadline = Instant::now() + WAIT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let update = self
                .rx
                .recv_timeout(left)
                .unwrap_or_else(|_| panic!("timed out waiting for {what}"));
            let done = until(&update);
            self.log.push(update);
            if done {
                return;
            }
        }
    }

    fn watch(&mut self, thread: &ThreadId) {
        self.app.watch(thread.clone());
        let id = thread.clone();
        self.wait("the thread's snapshot", |update| {
            matches!(update, Update::Stream { item: StreamItem::Thread(snapshot), .. } if snapshot.thread.id == id)
        });
    }

    fn count(&self, thread: &ThreadId, pick: impl Fn(&EventRecord) -> bool) -> usize {
        self.thread_events(thread).iter().filter(|r| pick(r)).count()
    }

    fn deltas(&mut self, thread: &ThreadId, count: usize) {
        let seen = std::cell::Cell::new(self.count(thread, is_delta));
        let thread = thread.clone();
        self.wait("deltas", |update| {
            if let Update::Stream {
                topic: Topic::Thread(t),
                item: StreamItem::Event(record),
            } = update
                && *t == thread
                && is_delta(record)
            {
                seen.set(seen.get() + 1);
            }
            seen.get() >= count
        });
    }

    fn finished(&mut self, thread: &ThreadId, runs: usize) {
        let done = |r: &EventRecord| matches!(r.event, Event::RunFinished { .. });
        let seen = std::cell::Cell::new(self.count(thread, done));
        if seen.get() >= runs {
            return;
        }
        let thread = thread.clone();
        self.wait("a run to finish", |update| {
            if let Update::Stream {
                topic: Topic::Thread(t),
                item: StreamItem::Event(record),
            } = update
                && *t == thread
                && done(record)
            {
                seen.set(seen.get() + 1);
            }
            seen.get() >= runs
        });
    }

    fn snapshot(&self, thread: &ThreadId) -> ftll_protocol::ThreadSnapshot {
        self.log
            .iter()
            .find_map(|update| match update {
                Update::Stream {
                    item: StreamItem::Thread(snapshot),
                    ..
                } if snapshot.thread.id == *thread => Some(snapshot.clone()),
                _ => None,
            })
            .expect("a snapshot of the thread")
    }

    fn thread_events(&self, thread: &ThreadId) -> Vec<EventRecord> {
        self.log
            .iter()
            .filter_map(|update| match update {
                Update::Stream {
                    topic: Topic::Thread(t),
                    item: StreamItem::Event(record),
                } if t == thread => Some(record.clone()),
                _ => None,
            })
            .collect()
    }

    fn text(&self, thread: &ThreadId) -> Vec<String> {
        let mut view = ftll_client::ThreadView::from_snapshot(self.snapshot(thread));
        for record in self.thread_events(thread) {
            view.apply(&record);
        }
        view.items
            .iter()
            .filter_map(|item| match &item.body {
                TurnItemBody::AssistantMessage { text, .. } => Some(text.clone()),
                _ => None,
            })
            .collect()
    }
}

fn is_delta(record: &EventRecord) -> bool {
    matches!(record.event, Event::ItemTextAppended { .. })
}

fn events_in(path: &Path, mirror_of: Option<&LogId>) -> Vec<EventRecord> {
    let store = match mirror_of {
        Some(log) => ftll_store::Store::open_mirror(path, log).unwrap(),
        None => ftll_store::Store::open(path, &[]).unwrap(),
    };
    store.log_after(Seq(0), usize::MAX).unwrap()
}

fn satellite_db(root: &Path, name: &str) -> PathBuf {
    root.join(name).join("ftlld.sqlite")
}

/// Waits until the commander's mirror of `log` equals satellite `name`'s log, and returns it.
async fn converged(root: &Path, name: &str, log: &LogId) -> Vec<EventRecord> {
    let mirror = root
        .join("commander")
        .join("mirrors")
        .join(format!("{log}.sqlite"));
    let deadline = Instant::now() + WAIT;
    loop {
        let origin = events_in(&satellite_db(root, name), None);
        let mirrored = events_in(&mirror, Some(log));
        if origin == mirrored {
            return mirrored;
        }
        assert!(
            Instant::now() < deadline,
            "the mirror has {} events, the satellite {}",
            mirrored.len(),
            origin.len()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The app saw exactly the mirror's events of `thread` after its snapshot: none twice, none
/// missing, in order.
fn saw_exactly(watcher: &Watcher, thread: &ThreadId, mirror: &[EventRecord]) {
    let got = watcher.thread_events(thread);
    let seqs: Vec<Seq> = got.iter().map(|record| record.seq).collect();
    assert_eq!(
        seqs.iter().collect::<HashSet<_>>().len(),
        seqs.len(),
        "no event twice"
    );
    assert!(seqs.windows(2).all(|pair| pair[0] < pair[1]), "in log order");
    let after = watcher.snapshot(thread).seq;
    let want: Vec<EventRecord> = mirror
        .iter()
        .filter(|record| record.seq > after && record.event.thread() == Some(thread))
        .cloned()
        .collect();
    assert_eq!(got.len(), want.len(), "no event missing");
    assert_eq!(got, want);
}

fn user_messages(events: &[EventRecord], thread: &ThreadId, text: &str) -> usize {
    events
        .iter()
        .filter(|record| match &record.event {
            Event::ItemUpserted { item } => {
                item.thread == *thread
                    && matches!(&item.body, TurnItemBody::UserMessage { text: t, .. } if t == text)
            }
            _ => false,
        })
        .count()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_thread_made_on_satellite_2_through_the_commander_streams_through_its_kill_and_restart() {
    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let mut fleet = fleet(root.path(), 2);
    until_status(&fleet, &["sat-0", "sat-1"], MachineStatus::Online).await;

    let mut client = fleet.commander().client().await;
    let (_, thread) = thread_on(&mut client, folder.path(), "sat-1").await;
    let mut app = Watcher::start(&fleet);
    app.watch(&thread.id);
    let snapshot = app.snapshot(&thread.id);
    assert_eq!(
        snapshot.thread.machine.as_ref().map(MachineId::as_str),
        Some("sat-1")
    );
    let log = snapshot
        .log
        .clone()
        .expect("the snapshot names satellite 2's log");

    let sent = client.command(send(&thread.id, "drip 400")).await;
    assert!(matches!(sent, Ok(Reply::MessageSent { .. })), "{sent:?}");
    app.deltas(&thread.id, 40);

    // Killed mid-run and back: the run ends interrupted, and the mirror catches up.
    fleet.kill(1).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    fleet.restart(1).unwrap();
    until_status(&fleet, &["sat-1"], MachineStatus::Online).await;
    app.finished(&thread.id, 1);
    // Composer: the message the dead satellite had admitted is sent again (the backend may not
    // have it), as a run of its own.
    app.finished(&thread.id, 2);

    // Through the commander again, after the restart.
    let mut client = fleet.commander().client().await;
    let sent = client.command(send(&thread.id, "drip 30")).await;
    assert!(matches!(sent, Ok(Reply::MessageSent { .. })), "{sent:?}");
    app.finished(&thread.id, 3);
    let second: String = (0..30).map(|i| format!("{i} ")).collect();
    assert_eq!(app.text(&thread.id).last(), Some(&second));

    let mirror = converged(root.path(), "sat-1", &log).await;
    saw_exactly(&app, &thread.id, &mirror);
    // Satellite 1 never saw the thread.
    assert!(
        events_in(&satellite_db(root.path(), "sat-0"), None)
            .iter()
            .all(|record| record.event.thread() != Some(&thread.id))
    );
    drop(app);
    fleet.stop().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_queued_send_survives_a_commander_restart_and_runs_once_when_its_satellite_is_back() {
    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let mut fleet = fleet(root.path(), 2);
    until_status(&fleet, &["sat-0", "sat-1"], MachineStatus::Online).await;
    let mut client = fleet.commander().client().await;
    let (_, thread) = thread_on(&mut client, folder.path(), "sat-1").await;
    let mut app = Watcher::start(&fleet);
    app.watch(&thread.id);
    client.command(send(&thread.id, "say before")).await.unwrap();
    app.finished(&thread.id, 1);

    // Satellite 2 down.
    fleet.kill(1).unwrap();
    until_status(&fleet, &["sat-1"], MachineStatus::Offline).await;

    // Still readable, by an app that had never seen it.
    let mut reader = Watcher::start(&fleet);
    reader.watch(&thread.id);
    assert_eq!(reader.text(&thread.id), ["before"]);

    // A send now fails at once; one sent to wait is queued.
    let refused = client.command(send(&thread.id, "say queued")).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::Unreachable);
    let id = client.id();
    let delivery = Delivery::WhenOnline { ttl: 10 * 60 * 1000 };
    let queued = client
        .command_with(id.clone(), send(&thread.id, "say queued"), delivery)
        .await;
    assert!(matches!(queued, Ok(Reply::Queued { .. })), "{queued:?}");

    // The commander dies between storing it and delivering it, and comes back.
    fleet.kill_commander().unwrap();
    fleet.restart_commander().unwrap();
    let mut client = fleet.commander().client().await;
    let still = client
        .command_with(id.clone(), send(&thread.id, "say queued"), delivery)
        .await;
    assert!(
        matches!(still, Ok(Reply::Queued { .. })),
        "the outbox survived: {still:?}"
    );

    // Satellite 2 back: it runs once.
    fleet.restart(1).unwrap();
    until_status(&fleet, &["sat-1"], MachineStatus::Online).await;
    let deadline = Instant::now() + WAIT;
    let delivered = loop {
        match client
            .command_with(id.clone(), send(&thread.id, "say queued"), delivery)
            .await
        {
            Ok(Reply::Queued { .. }) => {
                assert!(Instant::now() < deadline, "never delivered");
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            outcome => break outcome,
        }
    };
    assert!(
        matches!(delivered, Ok(Reply::MessageSent { .. })),
        "{delivered:?}"
    );
    app.finished(&thread.id, 2);
    assert_eq!(app.text(&thread.id).last().map(String::as_str), Some("queued"));
    let log = app.snapshot(&thread.id).log.unwrap();
    let mirror = converged(root.path(), "sat-1", &log).await;
    assert_eq!(
        user_messages(&mirror, &thread.id, "say queued"),
        1,
        "run exactly once"
    );
    saw_exactly(&app, &thread.id, &mirror);
    drop((app, reader));
    fleet.stop().unwrap();
}

// Fleet UI
/// The real app, headless on the wall clock (`ftll-desktop --realtime --script`), against this
/// fleet: it opens Machines, pairs a third satellite (the test runs `ftll join` with the link the
/// app shows, then starts it), starts a thread on that satellite from the new-thread picker,
/// sends a message, and the reply streams back. `scripts/e2e/machines-ui.sh` builds the app and
/// runs it.
#[test]
#[ignore = "needs ftll-desktop built beside ftll; run scripts/e2e/machines-ui.sh"]
fn the_app_pairs_a_third_satellite_and_runs_a_thread_on_it() {
    use std::io::{BufRead, BufReader};
    use std::process::Stdio;

    let root = tempfile::tempdir().unwrap();
    let root = root.path();
    let desktop = Path::new(FTLL).with_file_name("ftll-desktop");
    assert!(
        desktop.is_file(),
        "build ftll-desktop first: {}",
        desktop.display()
    );
    let fleet = fleet(root, 1);
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let project = runtime.block_on(async {
        until_status(&fleet, &["sat-0"], MachineStatus::Online).await;
        let mut client = fleet.commander().client().await;
        let folder = root.join("site");
        std::fs::create_dir_all(&folder).unwrap();
        let add = Command::Placement(placement::Command::ProjectAdd {
            path: folder.canonicalize().unwrap().to_str().unwrap().into(),
            machine: Some("sat-0".into()),
            project: None,
        });
        let Ok(Reply::Project { project }) = client.command(add).await else {
            panic!("a project")
        };
        project
    });

    // The app's part. Waits ride `wait_s` on the key they need; the pause before New thread is
    // the test's time to start the satellite and add its checkout.
    let script = serde_json::json!([
        {"t": 0.5, "key": "rail-machines", "wait_s": 30},
        {"t": 1.0, "key": "pair-machine", "wait_s": 10},
        {"t": 1.3, "key": "pair-reveal", "wait_s": 15},
        {"t": 1.5, "type": "move", "key": "pairing-link", "wait_s": 15},
        {"t": 1.6, "type": "mark", "name": "link"},
        {"t": 2.5, "key": "pair-done"},
        {"t": 2.8, "key": "fleet-tabs-Machines", "wait_s": 60},
        {"t": 3.0, "type": "move", "key": "machine-sat-3", "wait_s": 60},
        {"t": 3.1, "type": "mark", "name": "paired"},
        {"t": 10.0, "key": format!("new-thread-{}", project.id)},
        {"t": 10.5, "key": "place-sat-3", "wait_s": 10},
        {"t": 11.5, "focus_key": "composer-input", "wait_s": 15},
        {"t": 12.0, "type": "type", "text": "say hello from sat-3"},
        {"t": 13.5, "type": "key", "name": "Enter"},
        {"t": 20.0, "type": "mark", "name": "end"}
    ]);
    let out = root.join("out");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("script.json"), script.to_string()).unwrap();
    let mut app = std::process::Command::new(&desktop)
        .args(["--realtime", "--script"])
        .arg(out.join("script.json"))
        .arg("--tree")
        .arg(out.join("tree.json"))
        .args(["--tree-at", "mark:link+0.3"])
        .arg("--snap")
        .arg(out.join("final.png"))
        .args(["--size", "1440x900", "--at", "mark:end"])
        .env("FTLL_PORT", fleet.commander().addr.port().to_string())
        .env("FTLL_DATA_DIR", root)
        .env(ftll_testkit::fleet::KEYCHAIN.0, ftll_testkit::fleet::KEYCHAIN.1)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let marks = BufReader::new(app.stdout.take().unwrap());
    let mut lines = marks.lines();
    let mut until_mark = |name: &str| loop {
        let line = lines.next().expect("the app exited early").unwrap();
        if line.starts_with(&format!("rune-mark {name} ")) {
            return;
        }
    };

    until_mark("link");
    // The link the app shows, from its accessibility tree.
    let tree = out.join("tree.0.json");
    let deadline = Instant::now() + WAIT;
    let text = loop {
        if let Ok(text) = std::fs::read_to_string(&tree)
            && text.contains("pairing-link")
        {
            break text;
        }
        assert!(
            Instant::now() < deadline,
            "the app never wrote {}",
            tree.display()
        );
        std::thread::sleep(Duration::from_millis(100));
    };
    let start = text.find("ftll://").expect("a link in the tree");
    let link: String = text[start..].chars().take_while(|c| *c != '"').collect();
    println!("the app's pairing link: {}…", &link[..link.len().min(40)]);
    let sat3 = root.join("sat-3");
    let joined = std::process::Command::new(FTLL)
        .args(["join", &link, "--name", "sat-3", "--data-dir"])
        .arg(&sat3)
        .env(ftll_testkit::fleet::KEYCHAIN.0, ftll_testkit::fleet::KEYCHAIN.1)
        .output()
        .unwrap();
    assert!(
        joined.status.success(),
        "ftll join: {}",
        String::from_utf8_lossy(&joined.stderr)
    );
    let third = ftll_testkit::fleet::Satellite::launch(
        &Launcher::this_test_binary("scripted_satellite"),
        &sat3,
        "sat-3",
        0,
        None,
    )
    .unwrap();
    runtime.block_on(async {
        until_status(&fleet, &["sat-3"], MachineStatus::Online).await;
        let mut client = fleet.commander().client().await;
        let folder = root.join("site-3");
        std::fs::create_dir_all(&folder).unwrap();
        let attach = Command::Placement(placement::Command::ProjectAdd {
            path: folder.canonicalize().unwrap().to_str().unwrap().into(),
            machine: Some("sat-3".into()),
            project: Some(project.id.clone()),
        });
        assert!(matches!(client.command(attach).await, Ok(Reply::Project { .. })));
    });
    until_mark("paired");
    until_mark("end");
    let status = app.wait().unwrap();
    assert!(status.success(), "ftll-desktop exited with {status}");

    // The thread runs on sat-3, and the app showed its reply.
    let threads = runtime.block_on(async {
        let mut client = fleet.commander().client().await;
        let Ok(Reply::Projects { projects }) = client.command(Command::ProjectList).await else {
            panic!("projects")
        };
        assert!(
            projects
                .iter()
                .any(|p| p.id == project.id && p.checkouts.len() == 2)
        );
        third_threads(&third).await
    });
    assert_eq!(threads.len(), 1, "one thread made on sat-3: {threads:?}");
    let final_tree = std::fs::read_to_string(out.join("tree.json")).unwrap();
    assert!(final_tree.contains("hello from sat-3"), "the reply is on screen");
    println!("final snapshot: {}", out.join("final.png").display());
    if let Ok(keep) = std::env::var("FTLL_KEEP_UI_RUN") {
        let keep = PathBuf::from(keep);
        std::fs::create_dir_all(&keep).unwrap();
        for file in ["final.png", "tree.json", "tree.0.json", "script.json"] {
            let _ = std::fs::copy(out.join(file), keep.join(file));
        }
    }
    drop(third);
    fleet.stop().unwrap();
}

/// The threads satellite `sat` holds, asked of it directly.
async fn third_threads(sat: &ftll_testkit::fleet::Satellite) -> Vec<Thread> {
    let mut client = sat.client().await;
    let id = client.id();
    let Ok(Reply::Subscribed) = client
        .request_as(id.clone(), ftll_protocol::Request::SubscribeShell { after: None })
        .await
    else {
        panic!("sat-3's shell")
    };
    match client.next_item().await {
        StreamItem::Shell(shell) => shell.threads,
        other => panic!("a shell snapshot, got {other:?}"),
    }
}

/// The real desktop against a disposable fleet, with a scripted satellite and no model account.
/// Search opens the same thread in the title bar. The map keeps the pinned Construct visible.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "build ftll-desktop beside ftll and run scripts/e2e/frame.sh"]
async fn desktop_frame_opens_a_search_hit_as_a_tab_and_inspects_its_machine() {
    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let fleet = fleet(root.path(), 1);
    until_status(&fleet, &["sat-0"], MachineStatus::Online).await;
    let mut client = fleet.commander().client().await;
    let (_, thread) = thread_on(&mut client, folder.path(), "sat-0").await;
    let id = thread.id;
    client
        .command(Command::ThreadRename {
            thread: id.clone(),
            title: "Quartz rendering".into(),
        })
        .await
        .unwrap();

    let script = serde_json::json!([
        {"t": 0.1, "type": "move", "key": format!("thread-{id}"), "wait_s": 60},
        {"t": 0.2, "key": "rail-search"},
        {"t": 0.3, "focus_key": "sidebar-search", "wait_s": 60},
        {"t": 0.4, "type": "type", "text": "quartz", "every": 0.01},
        {"t": 0.6, "key": format!("hit-{id}"), "wait_s": 60},
        {"t": 0.8, "type": "move", "key": format!("title-of-{id}"), "wait_s": 60},
        {"t": 1.0, "key": "sidebar-toggle"},
        {"t": 1.1, "type": "move", "key": format!("tab-{id}"), "wait_s": 60},
        {"t": 1.4, "type": "mark", "name": "before"},
        {"t": 1.6, "key": "sidebar-toggle"},
        {"t": 1.9, "key": "rail-machines", "wait_s": 60},
        {"t": 2.2, "key": "fleet-tabs-Map", "wait_s": 60},
        {"t": 2.6, "key": "map-node-m-sat-0", "wait_s": 60},
        {"t": 3.5, "type": "mark", "name": "after"}
    ]);
    let (tabs, map) = super::e2e_composer::run_desktop(root.path(), fleet.commander().addr, script).await;
    let tab = format!("tab-{id}");
    assert!(
        tabs.iter()
            .any(|e| e["key"] == tab && e["label"] == "Quartz rendering" && e["inert"] != true)
    );
    for key in [
        "chief-open",
        "chief-mark",
        "map-construct",
        "machine-sat-0",
        "map-side-close",
    ] {
        assert!(
            map.iter().any(|e| e["key"] == key && e["inert"] != true),
            "missing {key}"
        );
    }
    // The inspector slides in. Its controls exist before they can be hit,
    // so check the settled button at the final mark instead of moving to it mid-slide.
    let close = map
        .iter()
        .find(|e| e["key"] == "map-side-close" && e["inert"] != true)
        .unwrap();
    let [x, y, w, h]: [f64; 4] = serde_json::from_value(close["rect"].clone()).unwrap();
    assert!(
        x >= 0. && y >= 0. && w > 0. && h > 0. && x + w <= 1180. && y + h <= 760.,
        "{close}"
    );
    println!(
        "Found Quartz rendering on sat-0, opened its tab, then inspected sat-0 beside the Construct hub."
    );
    fleet.stop().unwrap();
}

/// A word that appears only in the transcript must come from the mirror, not the local
/// title index. After the jump the same result stays visible until the sidebar is hidden.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "build ftll-desktop beside ftll and run scripts/e2e/search.sh"]
async fn desktop_search_jumps_to_a_mirrored_message_and_runs_a_command() {
    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let fleet = fleet(root.path(), 1);
    until_status(&fleet, &["sat-0"], MachineStatus::Online).await;
    let mut client = fleet.commander().client().await;
    let (_, thread) = thread_on(&mut client, folder.path(), "sat-0").await;
    let id = thread.id;
    let mut watcher = Watcher::start(&fleet);
    watcher.watch(&id);
    client.command(send(&id, "say tourmaline")).await.unwrap();
    watcher.finished(&id, 1);
    client
        .command(Command::ThreadRename {
            thread: id.clone(),
            title: "Mineral samples".into(),
        })
        .await
        .unwrap();
    let script = serde_json::json!([
        {"t": 0.1, "type": "move", "key": format!("thread-{id}"), "wait_s": 60},
        {"t": 0.2, "key": "rail-search"},
        {"t": 0.3, "focus_key": "sidebar-search", "wait_s": 60},
        {"t": 0.4, "type": "type", "text": "tourmaline", "every": 0.01},
        {"t": 0.6, "key": format!("hit-{id}"), "wait_s": 60},
        {"t": 0.8, "type": "move", "key": "find-count", "wait_s": 60},
        {"t": 1.1, "type": "mark", "name": "before"},
        {"t": 1.2, "type": "key", "cmd": true, "name": "k"},
        {"t": 1.3, "focus_key": "palette-query", "wait_s": 60},
        {"t": 1.4, "type": "type", "text": ">hide all panes", "every": 0.01},
        {"t": 1.7, "type": "move", "key": "palette-no-command", "wait_s": 60},
        {"t": 1.8, "key": "palette-query-clear"},
        {"t": 2.0, "focus_key": "palette-query", "wait_s": 60},
        {"t": 2.1, "type": "type", "text": ">hide sidebar", "every": 0.01},
        {"t": 2.4, "key": "palette-action-sidebar.toggle", "wait_s": 60},
        {"t": 2.6, "type": "move", "key": format!("tab-{id}"), "wait_s": 60},
        {"t": 3.1, "type": "mark", "name": "after"}
    ]);
    let (results, tabs) = super::e2e_composer::run_desktop(root.path(), fleet.commander().addr, script).await;
    for key in [format!("hit-{id}"), "find-count".into(), "find-next".into()] {
        assert!(
            results.iter().any(|e| e["key"] == key && e["inert"] != true),
            "missing {key}"
        );
    }
    let tab = format!("tab-{id}");
    assert!(
        tabs.iter()
            .any(|e| e["key"] == tab && e["label"] == "Mineral samples" && e["inert"] != true)
    );
    for key in ["sidebar-search", "palette-query"] {
        assert!(!tabs.iter().any(|e| e["key"] == key && e["inert"] != true));
    }
    fleet.stop().unwrap();
}

/// The visible source changes, but the address and its preview survive the round trip.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "build ftll-desktop beside ftll and run scripts/e2e/repo-picker.sh"]
async fn desktop_repo_picker_keeps_the_address_separate_from_github_search() {
    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let fleet = fleet(root.path(), 1);
    until_status(&fleet, &["sat-0"], MachineStatus::Online).await;
    let mut client = fleet.commander().client().await;
    let (_, thread) = thread_on(&mut client, folder.path(), "sat-0").await;
    let script = serde_json::json!([
        {"t":0.1, "type":"move", "key":format!("thread-{}",thread.id), "wait_s":60},
        {"t":0.2, "key":"add-project", "wait_s":60},
        {"t":0.5, "focus_key":"clone-url", "wait_s":60},
        {"t":0.6, "type":"type", "text":"octocat/hello-world", "every":0.01},
        {"t":0.9, "type":"move", "key":"clone-preview", "wait_s":60},
        {"t":1.0, "key":"clone-github"},
        {"t":1.3, "focus_key":"clone-query", "wait_s":60},
        {"t":1.4, "type":"type", "text":"different", "every":0.01},
        {"t":1.8, "type":"mark", "name":"before"},
        {"t":2.0, "key":"clone-paste"},
        {"t":2.3, "type":"move", "key":"clone-preview", "wait_s":60},
        {"t":2.7, "type":"mark", "name":"after"}
    ]);
    let (github, paste) = super::e2e_composer::run_desktop(root.path(), fleet.commander().addr, script).await;
    let shows =
        |tree: &[serde_json::Value], key: &str| tree.iter().any(|e| e["key"] == key && e["inert"] != true);
    assert!(shows(&github, "clone-query") && !shows(&github, "clone-preview"));
    assert!(shows(&paste, "clone-url") && !shows(&paste, "clone-query"));
    assert!(paste.iter().any(|e| e["text"] == "octocat / hello-world"));
    println!("The GitHub search and repository URL kept separate drafts. The original preview returned.");
    fleet.stop().unwrap();
}

/// The upstream accepts the Construct's connection and deliberately stays silent.
/// This keeps the progress sheet open until Cancel reaches the selected satellite.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "build ftll-desktop beside ftll and run scripts/e2e/repo-picker.sh"]
async fn desktop_repo_picker_clones_into_a_selected_folder_and_cancels() {
    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let fleet = fleet(root.path(), 1);
    until_status(&fleet, &["sat-0"], MachineStatus::Online).await;
    let mut client = fleet.commander().client().await;
    let (_, thread) = thread_on(&mut client, folder.path(), "sat-0").await;
    let upstream = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("git://{}/example/app.git", upstream.local_addr().unwrap());
    let path = root.path().canonicalize().unwrap().join("selected");
    let script = serde_json::json!([
        {"t":0.1,"type":"move","key":format!("thread-{}",thread.id),"wait_s":60},
        {"t":0.2,"key":"add-project","wait_s":60},
        {"t":0.5,"focus_key":"clone-url","wait_s":60},
        {"t":0.6,"type":"type","text":url,"every":0.005},
        {"t":1.1,"key":"clone-into","wait_s":60},
        {"t":1.4,"key":"checkout-path","wait_s":60},
        {"t":1.5,"type":"type","text":path,"every":0.005},
        {"t":2.3,"type":"mark","name":"before"},
        {"t":2.4,"key":"checkout-go"},
        {"t":2.7,"type":"move","key":"clone-hide","wait_s":60},
        {"t":3.1,"key":"clone-stop","wait_s":60},
        {"t":3.3,"type":"move","key":"clone-dismiss","wait_s":60},
        {"t":3.6,"type":"mark","name":"after"}
    ]);
    let (form, stopped) = super::e2e_composer::run_desktop(root.path(), fleet.commander().addr, script).await;
    assert!(
        form.iter()
            .any(|e| e["key"] == "checkout-dialog" && e["inert"] != true)
    );
    assert!(stopped.iter().any(|e| e["text"] == "Stopped cloning app"));
    let Reply::Repo(ftll_protocol::repo::Reply::Clones { jobs }) = client
        .command(Command::Repo(ftll_protocol::repo::Command::CloneList {
            machine: Some("sat-0".into()),
        }))
        .await
        .unwrap()
    else {
        panic!("expected clone jobs");
    };
    let job = jobs.iter().find(|job| job.url == url).expect("the new checkout");
    assert_eq!(Path::new(&job.path), path);
    assert_eq!(job.state, ftll_protocol::repo::CloneState::Cancelled);
    assert!(!path.exists());
    println!(
        "Chose a destination in the desktop, followed the job and cancelled it. The selected folder was removed."
    );
    fleet.stop().unwrap();
}

/// Start on the more recent of two conversations. Send once to move down the sidebar,
/// then use the palette to send again and start a fresh thread.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "build ftll-desktop beside ftll and run scripts/e2e-composer.sh --move"]
async fn the_app_moves_after_each_accepted_send() {
    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let fleet = fleet(root.path(), 1);
    until_status(&fleet, &["sat-0"], MachineStatus::Online).await;
    let mut client = fleet.commander().client().await;
    let (project, older) = thread_on(&mut client, folder.path(), "sat-0").await;
    let mut watcher = Watcher::start(&fleet);
    watcher.watch(&older.id);
    client.command(send(&older.id, "say first")).await.unwrap();
    watcher.finished(&older.id, 1);
    let Ok(Reply::Thread { thread: recent }) = client
        .command(Command::ThreadCreate {
            project: project.id,
            title: None,
            model: None,
            workspace: Default::default(),
        })
        .await
    else {
        panic!("a second thread")
    };
    watcher.watch(&recent.id);
    client.command(send(&recent.id, "say second")).await.unwrap();
    watcher.finished(&recent.id, 1);

    let script = serde_json::json!([
        {"t": 0.1, "key": format!("thread-{}", recent.id), "wait_s": 60},
        {"t": 0.2, "type": "move", "key": "transcript-items", "wait_s": 60},
        {"t": 0.3, "focus_key": "composer-input", "wait_s": 60},
        {"t": 0.4, "type": "type", "text": "say move down", "every": 0.005},
        {"t": 0.6, "type": "key", "cmd": true, "name": "Enter"},
        {"t": 0.7, "type": "move", "key": format!("title-of-{}", older.id), "wait_s": 60},
        {"t": 0.8, "type": "move", "key": "transcript-items", "wait_s": 60},
        {"t": 0.9, "focus_key": "composer-input", "wait_s": 60},
        {"t": 1.0, "type": "type", "text": "say start fresh", "every": 0.005},
        {"t": 1.2, "type": "key", "cmd": true, "name": "k"},
        {"t": 1.3, "focus_key": "palette-query", "wait_s": 60},
        {"t": 1.4, "type": "type", "text": "Send and start", "every": 0.005},
        {"t": 1.6, "type": "mark", "name": "before"},
        {"t": 1.7, "key": "palette-action-composer.sendBackground", "wait_s": 60},
        {"t": 1.8, "type": "move", "key": "transcript-empty", "wait_s": 60},
        {"t": 2.0, "type": "mark", "name": "after"}
    ]);
    let (_, tree) = super::e2e_composer::run_desktop(root.path(), fleet.commander().addr, script).await;
    let threads = third_threads(fleet.satellite(0)).await;
    assert_eq!(threads.len(), 3);
    let fresh = threads
        .iter()
        .find(|t| t.id != older.id && t.id != recent.id)
        .unwrap();
    assert!(
        tree.iter()
            .any(|el| el["key"] == format!("title-of-{}", fresh.id))
    );
    for (thread, reply) in [(recent, "move down"), (older, "start fresh")] {
        watcher.finished(&thread.id, 2);
        let texts = watcher.text(&thread.id);
        assert_eq!(texts.len(), 2);
        assert_eq!(texts.last().unwrap(), reply);
    }
    println!("The two replies landed in their original threads. The app opened the new thread.");
    drop(watcher);
    fleet.stop().unwrap();
}

/// The route the commander sees the app `name`'s link take, once it is `want`.
async fn app_route_becomes(owner: &mut Client, name: &str, want: machine::Route) {
    let deadline = Instant::now() + WAIT;
    loop {
        let Ok(Reply::Network { network }) = owner.command(Command::Machine(machine::Command::Network)).await
        else {
            panic!("the construct reports its network")
        };
        let route = network
            .links
            .iter()
            .find(|l| l.name == name)
            .and_then(|l| l.route);
        if route == Some(want) {
            return;
        }
        assert!(Instant::now() < deadline, "{name} never went {want:?}: {route:?}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// T1: iroh's paths are the ordered routes. An app paired over iroh links directly (here through
/// a UDP proxy, its one direct path); the direct path dies mid-turn, and the turn carries on
/// through the commander's relay: one user message, one reply to the send, every delta once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_direct_path_dies_mid_turn_and_the_turn_finishes_once_through_the_commanders_relay() {
    use ftll_link::pairing::{IrohLink, Joined, RelayHint};
    use ftll_link::testing::UdpProxy;
    use ftll_protocol::link::Role;

    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let fleet = fleet(root.path(), 1);
    until_status(&fleet, &["sat-0"], MachineStatus::Online).await;
    let mut owner = fleet.commander().client().await;
    let (_, thread) = thread_on(&mut owner, folder.path(), "sat-0").await;
    let Ok(Reply::Pairing { pairing }) = owner
        .command(Command::Machine(machine::Command::DevicePair {
            role: Role::Client,
            scopes: vec![machine::Scope::Read, machine::Scope::Operate],
            ttl_secs: None,
            host: None,
            transport: None,
            fleet: None,
        }))
        .await
    else {
        panic!("the construct issues a link")
    };
    let link: IrohLink = pairing.link.parse().unwrap();
    assert!(matches!(link.target.relay, RelayHint::Commander(_)), "{link:?}");
    // The commander's endpoint is IPv4 loopback only; the app's will be IPv6 loopback only.
    let upstream = *link.target.addrs.first().expect("the construct's direct address");
    assert!(upstream.is_ipv4(), "{upstream}");
    let proxy = UdpProxy::start(upstream).await.unwrap();

    let dir = root.path().join("app");
    let joined = std::process::Command::new(FTLL)
        .args([
            "join",
            &link.to_string(),
            "--role",
            "client",
            "--name",
            "roaming",
            "--data-dir",
        ])
        .arg(&dir)
        .env("FTLL_KEYCHAIN", "file")
        .output()
        .unwrap();
    assert!(
        joined.status.success(),
        "{}",
        String::from_utf8_lossy(&joined.stderr)
    );
    let mut record = Joined::load(&dir).unwrap().unwrap();
    record.addrs = vec![proxy.front.to_string()];
    record.save(&dir).unwrap();
    let mut remote = ftll_client::remote::load_in(&dir, &ftll_keychain::Keychain::file(&dir))
        .unwrap()
        .unwrap();
    remote.bind_iroh("[::1]:0".parse().unwrap());
    let mut config = ftll_client::local_config("roaming");
    config.remote(remote);
    let (tx, rx) = mpsc::channel();
    let app = App::start(config, move |update| {
        let _ = tx.send(update);
    })
    .unwrap();
    let mut roaming = Watcher {
        app,
        rx,
        log: Vec::new(),
    };
    roaming.watch(&thread.id);
    app_route_becomes(&mut owner, "roaming", machine::Route::Lan).await;

    let id = roaming.app.send(send(&thread.id, "drip 400"));
    roaming.deltas(&thread.id, 40);
    proxy.cut();
    app_route_becomes(&mut owner, "roaming", machine::Route::RelayedCommander).await;
    roaming.finished(&thread.id, 1);
    roaming.app.send(send(&thread.id, "say after"));
    roaming.finished(&thread.id, 2);

    let expected: String = (0..400).map(|i| format!("{i} ")).collect();
    assert_eq!(roaming.text(&thread.id), [expected, "after".to_owned()]);
    let replies = roaming
        .log
        .iter()
        .filter(
            |u| matches!(u, Update::Replied { request, reply: Reply::MessageSent { .. } } if request == &id),
        )
        .count();
    assert_eq!(replies, 1, "one answer to the send");
    let events = events_in(&satellite_db(root.path(), "sat-0"), None);
    assert_eq!(user_messages(&events, &thread.id, "drip 400"), 1, "one turn");
    saw_exactly(&roaming, &thread.id, &events);
    println!("The direct path died mid-turn; the turn finished once through the construct's relay.");
    drop(roaming);
    drop(proxy);
    fleet.stop().unwrap();
}

/// Search opens the command that produced the match. The side panel must not consume the draft.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "build ftll-desktop beside ftll and run scripts/e2e/thread-reading.sh"]
async fn desktop_finds_a_folded_command_and_retains_the_follow_up_in_details() {
    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let fleet = fleet(root.path(), 1);
    until_status(&fleet, &["sat-0"], MachineStatus::Online).await;
    let mut client = fleet.commander().client().await;
    let (_, thread) = thread_on(&mut client, folder.path(), "sat-0").await;
    let mut watcher = Watcher::start(&fleet);
    watcher.watch(&thread.id);
    client.command(send(&thread.id, "shell")).await.unwrap();
    watcher.finished(&thread.id, 1);
    let mut view = ftll_client::ThreadView::from_snapshot(watcher.snapshot(&thread.id));
    for record in watcher.thread_events(&thread.id) {
        view.apply(&record);
    }
    let run = &view.runs[0].id;
    let draft = "Explain the file list";
    let script = serde_json::json!([
        {"t": 0.1, "key": format!("thread-{}", thread.id), "wait_s": 60},
        {"t": 0.2, "type": "move", "key": format!("byline-head-{run}"), "wait_s": 60},
        {"t": 0.3, "type": "key", "cmd": true, "name": "f"},
        {"t": 0.4, "focus_key": "find-input", "wait_s": 60},
        {"t": 0.5, "type": "type", "text": "README.md", "every": 0.01},
        {"t": 0.7, "type": "key", "name": "Enter"},
        {"t": 0.9, "type": "move", "key": "find-current", "wait_s": 60},
        {"t": 1.1, "type": "mark", "name": "before"},
        {"t": 1.2, "key": "find-close"},
        {"t": 1.4, "focus_key": "composer-input", "wait_s": 60},
        {"t": 1.5, "type": "type", "text": draft, "every": 0.005},
        {"t": 1.8, "type": "key", "cmd": true, "name": "i"},
        {"t": 2.0, "type": "move", "key": "details-machine", "wait_s": 60},
        {"t": 2.6, "type": "mark", "name": "after"}
    ]);
    let (found, details) =
        super::e2e_composer::run_desktop_at_size(root.path(), fleet.commander().addr, script, "1440x1000")
            .await;
    assert!(
        found
            .iter()
            .any(|e| e["key"] == "find-count" && e["text"] == "1 of 1")
    );
    assert!(found.iter().any(|e| e["key"] == "find-current"));
    assert!(
        details
            .iter()
            .any(|e| e["key"] == "composer-input" && e["text"] == draft)
    );
    assert!(details.iter().any(|e| e["key"] == "details-status"));
    assert!(!details.iter().any(|e| e["key"] == "find-input"));
    println!("Found README.md inside a folded command on sat-0. Details opened with the follow-up intact.");
    drop(watcher);
    fleet.stop().unwrap();
}

/// Exercise a real failing turn without signing in or spending a model allowance.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "build ftll-desktop beside ftll and run scripts/e2e/recovery.sh"]
async fn desktop_opens_the_failed_turn_and_filters_models_without_sending_another_turn() {
    use super::e2e_composer::{run_desktop_at_size, snapshot};
    use serde_json::json;

    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let fleet = fleet(root.path(), 1);
    until_status(&fleet, &["sat-0"], MachineStatus::Online).await;
    let mut client = fleet.commander().client().await;
    let (_, thread) = thread_on(&mut client, folder.path(), "sat-0").await;
    let id = thread.id;
    snapshot(&mut client, &id).await;
    client.command(send(&id, "refused login")).await.unwrap();
    let error = tokio::time::timeout(WAIT, async {
        let mut error = None;
        loop {
            let StreamItem::Event(record) = client.next_item_within(WAIT).await else {
                continue;
            };
            match record.event {
                Event::ItemUpserted { item }
                    if item.thread == id && matches!(item.body, TurnItemBody::Error { .. }) =>
                {
                    error = Some(item.id)
                }
                Event::RunFinished { thread, .. } if thread == id => {
                    break error.expect("failed turn reported an error");
                }
                _ => {}
            }
        }
    })
    .await
    .expect("scripted refusal arrived");

    let script = json!([
        {"t":0.1,"key":format!("thread-{id}"),"wait_s":60},
        {"t":0.2,"key":format!("error-details-{error}"),"wait_s":60},
        {"t":0.3,"type":"move","key":format!("error-message-{error}"),"wait_s":60},
        {"t":0.9,"type":"mark","name":"before"},
        {"t":1.0,"key":format!("error-details-{error}"),"wait_s":60},
        {"t":1.2,"key":"model-chip","wait_s":60},
        {"t":1.4,"focus_key":"model-search","wait_s":60},
        {"t":1.6,"type":"paste","text":"unknown-provider-fixture"},
        {"t":1.8,"type":"move","key":"model-search-empty","wait_s":60},
        {"t":2.4,"type":"mark","name":"after"}
    ]);
    let (details, filtered) =
        run_desktop_at_size(root.path(), fleet.commander().addr, script, "1440x900").await;
    for key in [
        format!("recover-{error}"),
        format!("copy-error-{error}"),
        format!("diagnose-error-{error}"),
    ] {
        assert!(
            details.iter().any(|el| el["key"] == key && el["exiting"] != true),
            "missing {key}"
        );
    }
    assert!(
        filtered
            .iter()
            .any(|el| el["key"] == "model-search-empty" && el["exiting"] != true)
    );
    let mut observer = fleet.commander().client().await;
    assert_eq!(snapshot(&mut observer, &id).await.runs.len(), 1);
    println!("Desktop opened the refused login, inspected the error and filtered models. One turn ran.");
    fleet.stop().unwrap();
}

/// Use the satellite's actual fork history. A snapshot of an ordinary thread with a different
/// label wouldn't exercise the boundary between copied items and new runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "build ftll-desktop beside ftll and run scripts/e2e/side.sh"]
async fn desktop_shows_the_fork_beside_its_source_and_opens_the_parent() {
    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let fleet = fleet(root.path(), 1);
    until_status(&fleet, &["sat-0"], MachineStatus::Online).await;
    let mut client = fleet.commander().client().await;
    let (_, source) = thread_on(&mut client, folder.path(), "sat-0").await;
    let mut watcher = Watcher::start(&fleet);
    watcher.watch(&source.id);
    client.command(send(&source.id, "say Copper")).await.unwrap();
    watcher.finished(&source.id, 1);
    let Reply::Thread { thread: side } = client
        .command(Command::ThreadSideChat { thread: source.id })
        .await
        .unwrap()
    else {
        panic!("a side conversation")
    };
    watcher.watch(&side.id);
    client.command(send(&side.id, "say Indigo")).await.unwrap();
    watcher.finished(&side.id, 1);
    let script = serde_json::json!([
        {"t": 0.1, "key": format!("thread-{}", side.id), "wait_s": 60},
        {"t": 0.3, "type": "move", "key": "side-history-items", "wait_s": 60},
        {"t": 0.8, "type": "mark", "name": "before"},
        {"t": 1.0, "key": "side-parent", "wait_s": 60},
        {"t": 1.2, "type": "move", "key": "transcript-items", "wait_s": 60},
        {"t": 1.3, "focus_key": "composer-input", "wait_s": 60},
        {"t": 1.4, "type": "type", "text": "/si", "every": 0.01},
        {"t": 1.6, "type": "move", "key": "slash-side", "wait_s": 60},
        {"t": 2.1, "type": "mark", "name": "after"}
    ]);
    let (split, parent) =
        super::e2e_composer::run_desktop_at_size(root.path(), fleet.commander().addr, script, "1440x900")
            .await;
    let active = |e: &&serde_json::Value| e["inert"] != true;
    let message =
        |tree: &[serde_json::Value], words: &str| tree.iter().filter(active).any(|e| e["text"] == words);
    assert!(message(&split, "say Copper") && message(&split, "say Indigo"));
    assert!(message(&parent, "say Copper") && !message(&parent, "say Indigo"));
    assert!(parent.iter().filter(active).any(|e| e["key"] == "slash-side"));
    println!(
        "The fork showed both turns. Opening its parent restored only the original turn and /si offered /side."
    );
    fleet.stop().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "build ftll-desktop beside ftll and run scripts/e2e/images.sh"]
async fn desktop_reads_the_sent_images_and_skips_a_log_in_the_viewer() {
    use super::e2e_composer::{PIXEL, run_desktop_at_size};
    use ftll_protocol::Attachment;
    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let fleet = fleet(root.path(), 1);
    until_status(&fleet, &["sat-0"], MachineStatus::Online).await;
    let mut client = fleet.commander().client().await;
    let (_, thread) = thread_on(&mut client, folder.path(), "sat-0").await;
    let mut watcher = Watcher::start(&fleet);
    watcher.watch(&thread.id);
    let image = |name: &str| Attachment::Inline {
        name: name.into(),
        mime: "image/png".into(),
        data: PIXEL.to_vec().into(),
    };
    client
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "say Both arrived".into(),
            attachments: vec![
                image("first.png"),
                Attachment::Inline {
                    name: "scene.log".into(),
                    mime: "text/plain".into(),
                    data: b"render".to_vec().into(),
                },
                image("second.png"),
            ],
            delivery: Default::default(),
        })
        .await
        .unwrap();
    watcher.finished(&thread.id, 1);
    let mut view = ftll_client::ThreadView::from_snapshot(watcher.snapshot(&thread.id));
    for record in watcher.thread_events(&thread.id) {
        view.apply(&record);
    }
    let item = view
        .items
        .iter()
        .find(|i| matches!(i.body, TurnItemBody::UserMessage { .. }))
        .unwrap();
    let script = serde_json::json!([
        {"t": 0.1, "key": format!("thread-{}", thread.id), "wait_s": 60},
        {"t": 0.3, "type": "move", "key": format!("thumb-{}-2",item.id), "wait_s": 60},
        {"t": 0.5, "key": format!("thumb-{}-0",item.id), "wait_s": 60},
        {"t": 0.7, "type": "move", "key": "zoomed-image", "wait_s": 60},
        {"t": 1.0, "type": "mark", "name": "before"},
        {"t": 1.2, "key": "image-next"},
        {"t": 1.8, "type": "mark", "name": "after"}
    ]);
    let (first, second) = run_desktop_at_size(root.path(), fleet.commander().addr, script, "1440x900").await;
    for (tree, name) in [(&first, "first.png"), (&second, "second.png")] {
        assert!(
            tree.iter()
                .any(|e| e["key"] == "image-title" && e["text"] == name)
        );
        assert!(tree.iter().any(|e| e["key"] == "zoomed-image"));
    }
    println!("The desktop opened first.png and Next skipped scene.log to show second.png.");
    fleet.stop().unwrap();
}

/// Filtering reaches the satellite, but picking a reference only edits the local draft.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "build ftll-desktop beside ftll and run scripts/e2e/compose.sh"]
async fn desktop_combines_a_thread_and_a_file_without_sending() {
    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("cobalt.rs"), "fn main() {}").unwrap();
    let fleet = fleet(root.path(), 1);
    until_status(&fleet, &["sat-0"], MachineStatus::Online).await;
    let mut client = fleet.commander().client().await;
    let (project, source) = thread_on(&mut client, folder.path(), "sat-0").await;
    client
        .command(Command::ThreadRename {
            thread: source.id.clone(),
            title: "Cobalt rendering".into(),
        })
        .await
        .unwrap();
    let Reply::Thread { thread } = client
        .command(Command::Placement(placement::Command::ThreadCreate {
            project: project.id,
            title: Some("Review rendering".into()),
            model: None,
            workspace: Default::default(),
            on: Place::Machine {
                machine: "sat-0".into(),
            },
        }))
        .await
        .unwrap()
    else {
        panic!("a thread")
    };
    let reference = format!("mention-thread-{}", source.id);
    let script = serde_json::json!([
        {"t": 0.1, "key": format!("thread-{}", thread.id), "wait_s": 60},
        {"t": 0.2, "focus_key": "composer-input", "wait_s": 60},
        {"t": 0.3, "type": "type", "text": "Review @cobalt", "every": 0.01},
        {"t": 0.8, "type": "move", "key": "mention-file-cobalt.rs", "wait_s": 60},
        {"t": 1.0, "type": "mark", "name": "before"},
        {"t": 1.2, "key": reference, "wait_s": 60},
        {"t": 1.6, "focus_key": "composer-input", "wait_s": 60},
        {"t": 1.7, "type": "type", "text": "@cobalt.rs", "every": 0.01},
        {"t": 2.3, "key": "mention-file-cobalt.rs", "wait_s": 60},
        {"t": 2.9, "type": "mark", "name": "after"}
    ]);
    let (menu, draft) = super::e2e_composer::run_desktop(root.path(), fleet.commander().addr, script).await;
    assert!(menu.iter().any(|e| e["key"] == reference));
    assert!(menu.iter().any(|e| e["key"] == "mention-file-cobalt.rs"));
    let input = draft.iter().find(|e| e["key"] == "composer-input").unwrap();
    let text = input["text"].as_str().unwrap();
    assert!(
        text.contains(source.id.as_str()) && text.ends_with("@cobalt.rs "),
        "{text}"
    );
    let snapshot = super::e2e_composer::snapshot(&mut client, &thread.id).await;
    assert!(snapshot.runs.is_empty() && snapshot.queue.is_empty() && snapshot.items.is_empty());
    println!("Picked Cobalt rendering and cobalt.rs in the same draft. No runs, items or queued messages.");
    fleet.stop().unwrap();
}

/// Stopping a run leaves two real messages waiting. The desktop can reverse their order
/// before resuming. The satellite then drains the queue without a second click.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "build ftll-desktop beside ftll and run scripts/e2e/queue.sh"]
async fn desktop_reorders_and_resumes_a_stopped_queue() {
    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let fleet = fleet(root.path(), 1);
    until_status(&fleet, &["sat-0"], MachineStatus::Online).await;
    let mut client = fleet.commander().client().await;
    let (_, thread) = thread_on(&mut client, folder.path(), "sat-0").await;
    let mut watcher = Watcher::start(&fleet);
    watcher.watch(&thread.id);
    let Reply::MessageSent { run, .. } = client.command(send(&thread.id, "hang")).await.unwrap() else {
        panic!("a running turn")
    };
    let mut ids = Vec::new();
    for words in ["say Cobalt", "say Amber"] {
        let Reply::MessageQueued { id } = client.command(send(&thread.id, words)).await.unwrap() else {
            panic!("a queued message")
        };
        ids.push(id);
    }
    client
        .command(Command::RunInterrupt {
            thread: thread.id.clone(),
            run,
        })
        .await
        .unwrap();
    watcher.finished(&thread.id, 1);
    let script = serde_json::json!([
        {"t": 0.1, "key": format!("thread-{}", thread.id), "wait_s": 60},
        {"t": 0.4, "key": format!("queued-up-{}", ids[1]), "wait_s": 60},
        {"t": 0.6, "type": "move", "key": format!("queued-up-{}", ids[0]), "wait_s": 60},
        {"t": 1.2, "type": "mark", "name": "before"},
        {"t": 1.5, "key": "queue-next", "wait_s": 60},
        {"t": 2.6, "type": "mark", "name": "after"}
    ]);
    let (queued, _) = super::e2e_composer::run_desktop(root.path(), fleet.commander().addr, script).await;
    assert!(
        queued
            .iter()
            .any(|e| e["key"] == "queue-next" && e["label"] == "Resume queue")
    );
    watcher.finished(&thread.id, 3);
    let replies = watcher.text(&thread.id);
    assert!(
        replies.ends_with(&["Amber".to_owned(), "Cobalt".to_owned()]),
        "{replies:?}"
    );
    assert!(
        super::e2e_composer::snapshot(&mut client, &thread.id)
            .await
            .queue
            .is_empty()
    );
    println!("Moved Amber above Cobalt, resumed once and received Amber then Cobalt. The queue is empty.");
    fleet.stop().unwrap();
}
