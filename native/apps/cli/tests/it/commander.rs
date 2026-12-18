//! `ftll commander` with satellites as child processes that dial it: one fleet per test, an app
//! (the real `ftll-client`) linked to the commander only, and satellites or the commander killed
//! mid-stream and restarted.
//!
//! The satellites run on the scripted backend: this test binary plays one when the fleet starts
//! it so (`scripted_satellite` in `main.rs`). Their "drip N" reply streams N deltas, 5 ms apart.
//!
//! The iroh test at the end pairs a satellite with `ftll pair` and `ftll join` over iroh, so it
//! dials the commander by key through the commander's own relay setup, and puts it through the
//! same kills.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use ftll_client::{Client as App, ClientConfig, Outbox, Topic, Update};
use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::{
    Command, Event, EventRecord, LogId, Reply, Seq, StreamItem, Thread, ThreadId, TurnItemBody,
};
use ftll_testkit::fleet::Launcher;
use ftll_testkit::{Client, Fleet};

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

/// Polls the commander's registry until every named machine is online.
async fn online(fleet: &Fleet, names: &[&str]) -> Vec<machine::Machine> {
    let mut client = fleet.commander().client().await;
    let deadline = Instant::now() + WAIT;
    loop {
        let Ok(Reply::Machines { machines }) = client.command(Command::Machine(machine::Command::List)).await
        else {
            panic!("the construct lists machines")
        };
        let up = names.iter().all(|name| {
            machines
                .iter()
                .any(|m| m.id.as_str() == *name && m.status == MachineStatus::Online)
        });
        if up {
            return machines;
        }
        assert!(
            Instant::now() < deadline,
            "machines {names:?} never came online: {machines:?}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn thread_on(client: &mut Client, folder: &Path) -> Thread {
    let Ok(Reply::Project { project }) = client
        .command(Command::ProjectAdd {
            path: folder.to_str().unwrap().into(),
        })
        .await
    else {
        panic!("a project")
    };
    let Ok(Reply::Thread { thread }) = client
        .command(Command::ThreadCreate {
            project: project.id,
            title: None,
            model: None,
            workspace: Default::default(),
        })
        .await
    else {
        panic!("a thread")
    };
    thread
}

/// An app linked to the commander, and everything it reported.
struct Watcher {
    _app: App,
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
                name: "commander test".into(),
                handshake_timeout: Duration::from_secs(5),
                auth: Some(fleet.commander().credential()),
                remote: None,
            },
            move |update| {
                let _ = tx.send(update);
            },
        )
        .unwrap();
        Self {
            _app: app,
            rx,
            log: Vec::new(),
        }
    }

    fn watch(&self, thread: &ThreadId) {
        self._app.watch(thread.clone());
    }

    /// Waits for an update `until` accepts, keeping every update on the way.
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

    /// Waits until `count` deltas of `thread` have arrived.
    fn deltas(&mut self, thread: &ThreadId, count: usize) {
        let thread = thread.clone();
        let seen = std::cell::Cell::new(self.thread_events(&thread).iter().filter(|r| is_delta(r)).count());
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

    /// Waits for `thread` to have finished `runs` runs.
    fn finished(&mut self, thread: &ThreadId, runs: usize) {
        let thread = thread.clone();
        let seen = std::cell::Cell::new(
            self.thread_events(&thread)
                .iter()
                .filter(|r| matches!(r.event, Event::RunFinished { .. }))
                .count(),
        );
        if seen.get() >= runs {
            return;
        }
        self.wait("a run to finish", |update| {
            if let Update::Stream {
                topic: Topic::Thread(t),
                item:
                    StreamItem::Event(EventRecord {
                        event: Event::RunFinished { .. },
                        ..
                    }),
            } = update
                && *t == thread
            {
                seen.set(seen.get() + 1);
            }
            seen.get() >= runs
        });
    }

    fn snapshot_seq(&self, thread: &ThreadId) -> Seq {
        self.log
            .iter()
            .find_map(|update| match update {
                Update::Stream {
                    item: StreamItem::Thread(snapshot),
                    ..
                } if snapshot.thread.id == *thread => Some(snapshot.seq),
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

    /// The thread's assistant text, folded from the snapshot and events the app received.
    fn text(&self, thread: &ThreadId) -> Vec<String> {
        let mut view = None;
        for update in &self.log {
            match update {
                Update::Stream {
                    item: StreamItem::Thread(snapshot),
                    ..
                } if snapshot.thread.id == *thread => {
                    view = Some(ftll_client::ThreadView::from_snapshot(snapshot.clone()))
                }
                Update::Stream {
                    topic: Topic::Thread(t),
                    item: StreamItem::Event(record),
                } if t == thread => view.as_mut().expect("a snapshot first").apply(record),
                _ => {}
            }
        }
        view.expect("a snapshot")
            .items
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

/// Every event in a log's SQLite file: a satellite's database or a commander mirror.
fn events_in(path: &Path, mirror_of: Option<&LogId>) -> Vec<EventRecord> {
    let store = match mirror_of {
        Some(log) => ftll_store::Store::open_mirror(path, log).unwrap(),
        None => ftll_store::Store::open(path, &[]).unwrap(),
    };
    store.log_after(Seq(0), usize::MAX).unwrap()
}

fn mirror_path(root: &Path, log: &LogId) -> PathBuf {
    root.join("commander")
        .join("mirrors")
        .join(format!("{log}.sqlite"))
}

fn satellite_db(root: &Path, name: &str) -> PathBuf {
    root.join(name).join("ftlld.sqlite")
}

/// Waits until the commander's mirror of `log` equals the satellite's log, and returns it.
async fn converged(root: &Path, satellite: &str, log: &LogId) -> Vec<EventRecord> {
    let deadline = Instant::now() + WAIT;
    loop {
        let origin = events_in(&satellite_db(root, satellite), None);
        let mirror = events_in(&mirror_path(root, log), Some(log));
        if origin == mirror {
            return mirror;
        }
        assert!(
            Instant::now() < deadline,
            "the mirror has {} events, the satellite {}",
            mirror.len(),
            origin.len()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// What the app saw of `thread` is exactly the mirror's events after its snapshot: none twice,
/// none missing, in order.
fn saw_exactly(watcher: &Watcher, thread: &ThreadId, mirror: &[EventRecord]) {
    let got = watcher.thread_events(thread);
    let seqs: Vec<Seq> = got.iter().map(|record| record.seq).collect();
    let unique: HashSet<&Seq> = seqs.iter().collect();
    assert_eq!(unique.len(), seqs.len(), "no event twice");
    assert!(seqs.windows(2).all(|pair| pair[0] < pair[1]), "in log order");
    let after = watcher.snapshot_seq(thread);
    let want: Vec<EventRecord> = mirror
        .iter()
        .filter(|record| record.seq > after && record.event.thread() == Some(thread))
        .cloned()
        .collect();
    assert_eq!(got.len(), want.len(), "no event missing");
    assert_eq!(got, want);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_satellite_killed_mid_run_comes_back_and_its_mirror_ends_equal_to_its_log() {
    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let mut fleet = fleet(root.path(), 2);
    online(&fleet, &["sat-0", "sat-1"]).await;

    // A thread made directly on satellite 2, as an agent or another tool would.
    let mut direct = fleet.satellite(1).client().await;
    let log = direct.welcome.log.clone().unwrap();
    let thread = thread_on(&mut direct, folder.path()).await;

    let mut app = Watcher::start(&fleet);
    app.wait("the shell", |update| {
        matches!(update, Update::Stream { item: StreamItem::Shell(snapshot), .. }
            if snapshot.threads.iter().any(|t| t.id == thread.id))
            || matches!(update, Update::Stream { item: StreamItem::Event(EventRecord { event: Event::ThreadCreated { thread: t }, .. }), .. }
            if t.id == thread.id)
    });
    app.watch(&thread.id);
    app.wait("the thread's snapshot", |update| {
        matches!(update, Update::Stream { item: StreamItem::Thread(snapshot), .. } if snapshot.thread.id == thread.id)
    });
    let snapshot = app
        .log
        .iter()
        .find_map(|update| match update {
            Update::Stream {
                item: StreamItem::Thread(snapshot),
                ..
            } => Some(snapshot.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        snapshot.log.as_ref(),
        Some(&log),
        "the snapshot names satellite 2's log"
    );

    direct
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "drip 400".into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await
        .unwrap();
    app.deltas(&thread.id, 40);

    // Killed mid-run, then back: the run ends interrupted, and the mirror catches up.
    fleet.kill(1).unwrap();
    std::thread::sleep(Duration::from_millis(300));
    fleet.restart(1).unwrap();
    online(&fleet, &["sat-1"]).await;
    app.finished(&thread.id, 1);
    // Composer: the message the dead satellite had admitted is sent again (the backend may not
    // have it), as a run of its own.
    app.finished(&thread.id, 2);

    // It streams again after the restart.
    let mut direct = fleet.satellite(1).client().await;
    direct
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "drip 30".into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await
        .unwrap();
    app.finished(&thread.id, 3);
    let text = app.text(&thread.id);
    let second: String = (0..30).map(|i| format!("{i} ")).collect();
    assert_eq!(text.last(), Some(&second));

    let mirror = converged(root.path(), "sat-1", &log).await;
    saw_exactly(&app, &thread.id, &mirror);
    // The first satellite's mirror is its own log, untouched by the other's.
    let other = fleet.satellite(0).client().await.welcome.log.clone().unwrap();
    converged(root.path(), "sat-0", &other).await;
    drop(app);
    fleet.stop().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_commander_killed_mid_stream_resumes_its_mirror_from_its_cursor() {
    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let mut fleet = fleet(root.path(), 1);
    online(&fleet, &["sat-0"]).await;
    let mut direct = fleet.satellite(0).client().await;
    let log = direct.welcome.log.clone().unwrap();
    let thread = thread_on(&mut direct, folder.path()).await;

    let mut app = Watcher::start(&fleet);
    // The commander has the thread once it is in the app's sidebar.
    app.wait("the thread in the sidebar", |update| match update {
        Update::Stream {
            item: StreamItem::Shell(snapshot),
            ..
        } => snapshot.threads.iter().any(|t| t.id == thread.id),
        Update::Stream {
            item:
                StreamItem::Event(EventRecord {
                    event: Event::ThreadCreated { thread: t },
                    ..
                }),
            ..
        } => t.id == thread.id,
        _ => false,
    });
    app.watch(&thread.id);
    app.wait("the thread's snapshot", |update| {
        matches!(update, Update::Stream { item: StreamItem::Thread(snapshot), .. } if snapshot.thread.id == thread.id)
    });
    direct
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "drip 600".into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await
        .unwrap();
    app.deltas(&thread.id, 50);

    // The commander dies mid-stream; the run goes on, its log the buffer.
    fleet.kill_commander().unwrap();
    std::thread::sleep(Duration::from_millis(400));
    fleet.restart_commander().unwrap();
    online(&fleet, &["sat-0"]).await;
    app.finished(&thread.id, 1);

    let expected: String = (0..600).map(|i| format!("{i} ")).collect();
    assert_eq!(app.text(&thread.id), [expected], "every delta once, in order");
    let mirror = converged(root.path(), "sat-0", &log).await;
    saw_exactly(&app, &thread.id, &mirror);
    let connects = app
        .log
        .iter()
        .filter(|update| matches!(update, Update::Connected { .. }))
        .count();
    assert_eq!(connects, 2, "the app linked again to the restarted commander");
    drop(app);
    fleet.stop().unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ftll_satellite_registers_with_ftll_commander() {
    // The real `ftll satellite`, no backend, dialing the real `ftll commander`.
    let root = tempfile::tempdir().unwrap();
    let mut fleet = Fleet::with_commander(FTLL, root.path()).unwrap();
    fleet.add_satellite().unwrap();
    let machines = online(&fleet, &["sat-0"]).await;
    let machine = &machines[0];
    assert_eq!(machine.os, std::env::consts::OS);
    assert!(machine.software.starts_with("ftll "));
    let direct = fleet.satellite(0).client().await;
    assert_eq!(Some(&machine.log), direct.welcome.log.as_ref());
    fleet.stop().unwrap();
}

// iroh

/// `ftll args…` with the file keychain, to completion.
fn ftll(args: &[&str]) -> std::process::Output {
    std::process::Command::new(FTLL)
        .args(args)
        .env(ftll_testkit::fleet::KEYCHAIN.0, ftll_testkit::fleet::KEYCHAIN.1)
        .env("RUST_LOG", "warn")
        .stdin(std::process::Stdio::null())
        .output()
        .expect("ftll runs")
}

fn out(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// `ftll <command> --port P --data-dir <commander> args…` on the commander's machine.
fn local(fleet: &Fleet, command: &str, args: &[&str]) -> std::process::Output {
    let port = fleet.commander().addr.port().to_string();
    let data = fleet.commander().data_dir.display().to_string();
    let mut all = vec![command, "--port", &port, "--data-dir", &data];
    all.extend_from_slice(args);
    ftll(&all)
}

/// An iroh pairing link from `ftll pair`, iroh being the default.
fn iroh_link(fleet: &Fleet) -> ftll_link::pairing::IrohLink {
    let output = local(fleet, "pair", &[]);
    assert!(output.status.success(), "ftll pair: {}", out(&output.stderr));
    let stdout = out(&output.stdout);
    assert!(stdout.contains("Construct key:"), "{stdout}");
    let line = stdout
        .lines()
        .find_map(|line| {
            line.trim()
                .strip_prefix("ftll://")
                .map(|rest| format!("ftll://{rest}"))
        })
        .unwrap_or_else(|| panic!("no link in:\n{stdout}"));
    line.parse().unwrap_or_else(|error| panic!("{line:?}: {error:?}"))
}

fn join(link: &str, dir: &Path, name: &str) -> std::process::Output {
    ftll(&[
        "join",
        link,
        "--name",
        name,
        "--data-dir",
        &dir.display().to_string(),
    ])
}

fn launch_joined(dir: &Path, name: &str) -> ftll_testkit::fleet::Satellite {
    ftll_testkit::fleet::Satellite::launch(
        &Launcher::this_test_binary("scripted_satellite"),
        dir,
        name,
        0,
        None,
    )
    .unwrap()
}

/// The route `name`'s link takes once it is `want`, or the last one seen when it never gets there.
/// Online in the registry a moment before its link is in the commander's map; and iroh may carry a
/// new link over the relay until it has found the direct path, which takes longer on a loaded
/// machine.
async fn route_becomes(fleet: &Fleet, name: &str, want: machine::Route) -> Option<machine::Route> {
    let deadline = Instant::now() + WAIT;
    loop {
        let route = online(fleet, &[name])
            .await
            .into_iter()
            .find(|m| m.id.as_str() == name)
            .and_then(|m| m.route);
        if route == Some(want) || Instant::now() > deadline {
            return route;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A satellite paired over iroh dials the commander by key; a run streams through it while the
/// satellite and then the commander are killed and restarted, and the app sees every delta once,
/// in order. The satellite keeps where the restarted commander is now, and `ftll machines` and
/// `ftll doctor` say how the link travels.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_satellite_joined_over_iroh_streams_and_resumes_after_restarts() {
    use ftll_link::pairing::{Joined, RelayHint};
    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let mut fleet = Fleet::with_commander(FTLL, root.path()).unwrap();

    let link = iroh_link(&fleet);
    assert!(matches!(link.target.relay, RelayHint::Commander(_)), "{link:?}");
    let dir = root.path().join("sat-0");
    let joined = join(&link.to_string(), &dir, "sat-0");
    assert!(joined.status.success(), "ftll join: {}", out(&joined.stderr));
    assert!(
        out(&joined.stdout).contains("over iroh"),
        "{}",
        out(&joined.stdout)
    );

    // On loopback, the LAN.
    let satellite = launch_joined(&dir, "sat-0");
    assert_eq!(
        route_becomes(&fleet, "sat-0", machine::Route::Lan).await,
        Some(machine::Route::Lan)
    );
    let listed = out(&local(&fleet, "machines", &[]).stdout);
    assert!(
        listed.contains("sat-0") && listed.contains("online, lan"),
        "{listed}"
    );

    let mut direct = satellite.client().await;
    let log = direct.welcome.log.clone().unwrap();
    let thread = thread_on(&mut direct, folder.path()).await;
    let mut app = Watcher::start(&fleet);
    app.wait("the thread in the sidebar", |update| match update {
        Update::Stream {
            item: StreamItem::Shell(snapshot),
            ..
        } => snapshot.threads.iter().any(|t| t.id == thread.id),
        Update::Stream {
            item:
                StreamItem::Event(EventRecord {
                    event: Event::ThreadCreated { thread: t },
                    ..
                }),
            ..
        } => t.id == thread.id,
        _ => false,
    });
    app.watch(&thread.id);
    app.wait("the thread's snapshot", |update| {
        matches!(update, Update::Stream { item: StreamItem::Thread(snapshot), .. } if snapshot.thread.id == thread.id)
    });

    direct
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "drip 400".into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await
        .unwrap();
    app.deltas(&thread.id, 40);
    // S4: on the port it held across the kill, which nothing else can take meanwhile.
    let satellite = satellite.kill_and_restart().unwrap();
    assert_eq!(
        route_becomes(&fleet, "sat-0", machine::Route::Lan).await,
        Some(machine::Route::Lan)
    );
    app.finished(&thread.id, 1);

    // Composer: the message the killed satellite had admitted is sent again (the backend may not
    // have it), as a run of its own; this one waits in the queue behind it.
    let mut direct = satellite.client().await;
    direct
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "drip 300".into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await
        .unwrap();
    app.deltas(&thread.id, 60);
    fleet.kill_commander().unwrap();
    fleet.restart_commander().unwrap();
    assert_eq!(
        route_becomes(&fleet, "sat-0", machine::Route::Lan).await,
        Some(machine::Route::Lan)
    );
    app.finished(&thread.id, 3);
    let expected: String = (0..300).map(|i| format!("{i} ")).collect();
    assert_eq!(
        app.text(&thread.id).last(),
        Some(&expected),
        "every delta once, in order"
    );
    let mirror = converged(root.path(), "sat-0", &log).await;
    saw_exactly(&app, &thread.id, &mirror);

    // The restarted commander's relay may have moved; the satellite keeps where it is now.
    let now = iroh_link(&fleet).target;
    let deadline = Instant::now() + WAIT;
    loop {
        let record = Joined::load(&dir).unwrap().unwrap();
        let addrs: Vec<String> = now.addrs.iter().map(ToString::to_string).collect();
        if record.relay.as_deref() == Some(now.relay.to_string().as_str()) && record.addrs == addrs {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "commander.json kept {record:?}; the construct is at {now}"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    let install = crate::doctor::Installation::new(root.path());
    let doctor = install
        .command()
        .args(["--port", &fleet.commander().addr.port().to_string(), "--data-dir"])
        .arg(root.path())
        .output()
        .unwrap();
    install.check();
    let report = out(&doctor.stdout);
    assert!(
        report.contains(&format!("iroh key is {}", link.target.id)),
        "{report}"
    );
    assert!(report.contains("Relay mode auto: its own relay"), "{report}");
    assert!(
        report.contains("The satellite sat-0 links over iroh, lan"),
        "{report}"
    );
    drop(app);
    drop(satellite);
    fleet.stop().unwrap();
}

/// A link whose key was changed reaches nobody, and `ftll join` says so and saves nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn joining_with_a_wrong_key_fails() {
    let root = tempfile::tempdir().unwrap();
    let fleet = Fleet::with_commander(FTLL, root.path()).unwrap();
    let mut link = iroh_link(&fleet);
    link.target.id = ftll_link::iroh::SecretKey::generate().public();
    let output = join(&link.to_string(), &root.path().join("sat"), "sat");
    assert!(!output.status.success());
    assert!(
        out(&output.stderr).contains("could not join"),
        "{}",
        out(&output.stderr)
    );
    assert!(
        ftll_link::pairing::Joined::load(&root.path().join("sat"))
            .unwrap()
            .is_none()
    );
    fleet.stop().unwrap();
}

#[test]
fn a_restarted_mirror_keeps_old_and_new_items_in_transcript_order() {
    use ftll_commander::mirror::Mirror;
    use ftll_protocol::{ItemStatus, TurnItem, TurnItemId};
    use ftll_satellite::threads::{new_item_id, new_thread};

    let dir = tempfile::tempdir().unwrap();
    let mut source = ftll_store::Store::open_in_memory(&[]).unwrap();
    let project = ftll_satellite::projects::new_project("/work".into(), 1);
    let thread = new_thread(project.id.clone(), "scripted", None, None, 1);
    // Old v4 IDs sort on either side of the new ones. Only the ordinal orders the transcript.
    let ids = [
        TurnItemId::from("itm_ffffffffffff4fff8fffffffffffffff"),
        new_item_id(),
        TurnItemId::from("itm_00000000000040008000000000000000"),
        new_item_id(),
    ];
    let item = |i: usize, text: &str| TurnItem {
        id: ids[i].clone(),
        thread: thread.id.clone(),
        run: None,
        ordinal: i as u64 + 1,
        status: ItemStatus::Completed,
        body: TurnItemBody::UserMessage {
            text: text.into(),
            attachments: vec![],
        },
        parent: None,
        started_at: None,
        ended_at: None,
    };
    let upsert = |item| Event::ItemUpserted { item };
    let rows = source
        .append_events(vec![
            Event::ProjectAdded { project },
            Event::ThreadCreated {
                thread: thread.clone(),
            },
            upsert(item(0, "one")),
            upsert(item(1, "two")),
            upsert(item(2, "three")),
            upsert(item(3, "four")),
            upsert(item(0, "one edited")),
            upsert(item(1, "two edited")),
        ])
        .unwrap();

    // Replay the prefix as well as the new events after the mirror reopens.
    let open = || Mirror::open(dir.path(), source.log(), "sat".into(), Seq(0), Seq(0)).unwrap();
    open().append(rows[..5].to_vec(), 1).unwrap();
    let mut mirror = open();
    assert_eq!(mirror.append(rows.clone(), 2).unwrap(), rows[5..]);
    let snapshot = mirror
        .store()
        .unwrap()
        .thread_snapshot(&thread.id)
        .unwrap()
        .unwrap();
    assert_eq!(
        snapshot.items,
        [
            item(0, "one edited"),
            item(1, "two edited"),
            item(2, "three"),
            item(3, "four")
        ]
    );
}
