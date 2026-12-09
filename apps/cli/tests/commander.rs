//! `ftll commander` with satellites as child processes that dial it: one fleet per test, an app
//! (the real `ftll-client`) linked to the commander only, and satellites or the commander killed
//! mid-stream and restarted.
//!
//! The satellites run on the scripted backend: this test binary plays one when the fleet starts
//! it so (`scripted_satellite` below). Their "drip N" reply streams N deltas, 5 ms apart.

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
const WAIT: Duration = Duration::from_secs(30);

/// Not a test: the scripted satellite the fleets below start. Does nothing in a normal run.
#[test]
fn scripted_satellite() {
    ftll_testkit::scripted::satellite_entry();
}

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
            panic!("the commander lists machines")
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

    // It streams again after the restart.
    let mut direct = fleet.satellite(1).client().await;
    direct
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "drip 30".into(),
        })
        .await
        .unwrap();
    app.finished(&thread.id, 2);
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
