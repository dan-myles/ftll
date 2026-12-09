//! Routing through `ftll commander` with satellites as child processes (`docs/COMMANDER.md`
//! §7.2, C4b): the app and the test reach the satellites only through the commander, which
//! places projects and threads on a chosen satellite, routes every command there, fails a send
//! to an offline one at once, and queues one until it is back, across a commander restart too.
//!
//! The satellites run on the scripted backend: this test binary plays one when the fleet starts
//! it so (`scripted_satellite` below). Their "drip N" reply streams N deltas, 5 ms apart.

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

async fn machines(client: &mut Client) -> Vec<machine::Machine> {
    let Ok(Reply::Machines { machines }) = client.command(Command::Machine(machine::Command::List)).await
    else {
        panic!("the commander lists machines")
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
    let Ok(Reply::Project { project }) = client.command(add).await else {
        panic!("a project")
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
                    && matches!(&item.body, TurnItemBody::UserMessage { text: t } if t == text)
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

    // Through the commander again, after the restart.
    let mut client = fleet.commander().client().await;
    let sent = client.command(send(&thread.id, "drip 30")).await;
    assert!(matches!(sent, Ok(Reply::MessageSent { .. })), "{sent:?}");
    app.finished(&thread.id, 2);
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
