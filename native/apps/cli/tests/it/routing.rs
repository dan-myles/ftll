use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use ftll_client::{Client as App, ClientConfig, Outbox, Topic, Update};
use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::placement::{self, Place};
use ftll_protocol::{Command, Event, EventRecord, MachineId, Project, Reply, StreamItem, Thread, ThreadId};
use ftll_testkit::fleet::Launcher;
use ftll_testkit::{Client, Fleet};

mod changes;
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
}
