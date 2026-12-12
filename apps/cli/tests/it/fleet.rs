//! Satellites as child processes, and an app's link to one of them surviving a kill and a restart.

use std::collections::HashSet;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use ftll_client::{Client as App, ClientConfig, Outbox, Topic, Update};
use ftll_protocol::{Command, Event, Reply, Request, RequestId, Seq, StreamItem};
use ftll_testkit::Fleet;

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
const WAIT: Duration = Duration::from_secs(60);

/// Everything the app reported, in order.
struct Seen {
    rx: mpsc::Receiver<Update>,
    log: Vec<Update>,
}

impl Seen {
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

    fn replied(&mut self, id: &RequestId) {
        // The in-flight command may have replied before Disconnected. Waiting for that
        // event, or for another command's reply, already put this reply in the log.
        if self.replies_to(id) != 0 {
            return;
        }
        self.wait(
            "a reply",
            |update| matches!(update, Update::Replied { request, .. } if request == id),
        );
    }

    fn replies_to(&self, id: &RequestId) -> usize {
        self.log
            .iter()
            .filter(|update| matches!(update, Update::Replied { request, .. } if request == id))
            .count()
    }
}

fn add(folder: &std::path::Path) -> Command {
    Command::ProjectAdd {
        path: folder.to_str().unwrap().into(),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_app_resumes_after_its_satellite_is_killed_and_restarted() {
    let root = tempfile::tempdir().unwrap();
    let folders: Vec<_> = (0..6).map(|_| tempfile::tempdir().unwrap()).collect();
    let mut fleet = Fleet::new(FTLL, root.path());
    let ours = fleet.add_satellite().unwrap();
    let other = fleet.add_satellite().unwrap();

    // The other satellite has a project of its own, which the app must never see.
    let mut elsewhere = fleet.satellite(other).client().await;
    assert!(elsewhere.command(add(folders[5].path())).await.is_ok());

    let (tx, rx) = mpsc::channel();
    let app = App::start(
        ClientConfig {
            addr: fleet.satellite(ours).addr,
            launch: None,
            name: "fleet test".into(),
            handshake_timeout: WAIT,
            auth: None,
            remote: None,
        },
        move |update| {
            let _ = tx.send(update);
        },
    )
    .unwrap();
    let mut seen = Seen { rx, log: Vec::new() };
    seen.wait("the shell snapshot", |update| {
        matches!(
            update,
            Update::Stream {
                item: StreamItem::Shell(_),
                ..
            }
        )
    });
    for folder in &folders[..2] {
        let id = app.send(add(folder.path()));
        seen.replied(&id);
    }

    // Killed with a command on its way: it may or may not have run it.
    let in_flight = app.send(add(folders[2].path()));
    fleet.kill(ours).unwrap();
    // Asked for once the app knows the satellite is down.
    seen.wait("the app to see its link go", |update| {
        matches!(update, Update::Disconnected { .. })
    });
    let while_down = app.send(add(folders[3].path()));
    // The fleet holds its port while it is down: no other process can take it before the restart.
    let taken = std::net::TcpListener::bind(fleet.satellite(ours).addr);
    assert!(
        taken.is_err(),
        "the port was free for anyone while the satellite was down"
    );
    fleet.restart(ours).unwrap();
    seen.replied(&in_flight);
    seen.replied(&while_down);
    // Live again after the restart.
    let after = app.send(add(folders[4].path()));
    seen.replied(&after);

    let connects = seen
        .log
        .iter()
        .filter(|update| matches!(update, Update::Connected { .. }))
        .count();
    assert_eq!(connects, 2, "it linked again once the satellite was back");
    for id in [&in_flight, &while_down, &after] {
        assert_eq!(seen.replies_to(id), 1, "one reply per command");
    }

    // What the satellite's log holds after the app's first snapshot, read on a fresh link.
    let snapshot_seq = seen
        .log
        .iter()
        .find_map(|update| match update {
            Update::Stream {
                item: StreamItem::Shell(snapshot),
                ..
            } => Some(snapshot.seq),
            _ => None,
        })
        .unwrap();
    let mut fresh = fleet.satellite(ours).client().await;
    // The log's head now, from a snapshot on a link of its own: what both readers below read up
    // to. Waiting for that event, not for a quiet spell, holds under any load.
    let head = {
        let mut probe = fleet.satellite(ours).client().await;
        probe
            .request(Request::SubscribeShell { after: None })
            .await
            .unwrap();
        loop {
            if let (_, StreamItem::Shell(snapshot)) = probe.next_stream_within(WAIT).await {
                break snapshot.seq;
            }
        }
    };
    let reached = |update: &Update| matches!(update, Update::Stream { topic: Topic::Shell, item: StreamItem::Event(record) } if record.seq >= head);
    if !seen.log.iter().any(&reached) {
        seen.wait("the app to hear the log's last event", reached);
    }
    let Ok(Reply::Projects { projects }) = fresh.command(Command::ProjectList).await else {
        panic!("projects are listed")
    };
    let mut paths: Vec<_> = projects.iter().map(|project| project.path.clone()).collect();
    paths.sort();
    let mut expected: Vec<_> = folders[..5]
        .iter()
        .map(|folder| {
            let real = folder.path().canonicalize().unwrap();
            real.to_str().unwrap().to_owned()
        })
        .collect();
    expected.sort();
    assert_eq!(
        paths, expected,
        "each project once, and none from the other satellite"
    );

    let _ = fresh
        .request(Request::SubscribeShell {
            after: Some(snapshot_seq),
        })
        .await
        .unwrap();
    let mut logged = Vec::new();
    let mut at = snapshot_seq;
    while at < head {
        if let (_, StreamItem::Event(record)) = fresh.next_stream_within(WAIT).await {
            at = record.seq;
            if record.event.in_shell() {
                logged.push(record.seq);
            }
        }
    }
    let received: Vec<Seq> = seen
        .log
        .iter()
        .filter_map(|update| match update {
            Update::Stream {
                topic: Topic::Shell,
                item: StreamItem::Event(record),
            } if record.event.in_shell() => Some(record.seq),
            _ => None,
        })
        .collect();
    let unique: HashSet<_> = received.iter().collect();
    assert_eq!(unique.len(), received.len(), "no event twice: {received:?}");
    assert!(
        received.windows(2).all(|pair| pair[0] < pair[1]),
        "in log order: {received:?}"
    );
    assert_eq!(received, logged, "no event lost across the restart");
    assert!(
        seen.log.iter().any(|update| matches!(
            update,
            Update::Stream { item: StreamItem::Event(record), .. }
                if matches!(record.event, Event::ProjectAdded { .. })
        )),
        "the app saw projects arrive as events"
    );

    drop(app);
    fleet.stop().unwrap();
}
