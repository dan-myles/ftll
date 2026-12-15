//! What the commander adds to a streamed reply's latency: the same thread watched by one app
//! linked to the satellite and one linked to the commander, both real `ftll-client` connections
//! on loopback, and each delta's arrival compared between them. The commander mirrors the delta
//! (one SQLite transaction) and publishes it; the budget is 2 ms at p99 (`docs/COMMANDER.md`,
//! §1.3), measured in release:
//!
//! `cargo test --release -p ftll-commander --test it latency:: -- --nocapture`
//!
//! The budget is on the wall clock, so the test runs in release builds only.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ftll_backend::{BackendEventKind, SessionId};
use ftll_client::{Client as App, ClientConfig, Outbox, Update};
use ftll_commander::Commander;
use ftll_protocol::{Command, Event, Reply, StreamItem, ThreadId};
use ftll_testkit::{Client, Daemon};

const DELTAS: usize = 1_000;
const PACE: Duration = Duration::from_millis(2);

/// The p99 the commander may add, in microseconds.
const BUDGET: u64 = 2_000;

type Arrivals = Arc<Mutex<HashMap<usize, Instant>>>;

/// An app watching `thread` at `addr`, recording when each `<n>` marker arrives.
fn watch(addr: SocketAddr, auth: Option<String>, thread: ThreadId, name: &str) -> (App, Arrivals) {
    let arrivals: Arrivals = Arc::default();
    let (ready, watching) = std::sync::mpsc::channel();
    let seen = arrivals.clone();
    let app = App::start(
        ClientConfig {
            addr,
            launch: None,
            name: name.into(),
            handshake_timeout: Duration::from_secs(10),
            auth,
            remote: None,
        },
        move |update| {
            let Update::Stream { item, .. } = update else {
                return;
            };
            match item {
                StreamItem::Thread(_) => {
                    let _ = ready.send(());
                }
                StreamItem::Event(record) => {
                    if let Event::ItemTextAppended { text, .. } = record.event {
                        let now = Instant::now();
                        let mut seen = seen.lock().unwrap();
                        for marker in text.split('<').filter_map(|part| part.strip_suffix('>')) {
                            seen.insert(marker.parse().unwrap(), now);
                        }
                    }
                }
                StreamItem::Shell(_)
                | StreamItem::Git(_)
                | StreamItem::Fleet(_)
                | StreamItem::Hub(_)
                | StreamItem::Grep(_)
                | StreamItem::Automations(_)
                | StreamItem::Queue(_)
                | StreamItem::Board(_)
                | StreamItem::Flows(_) => {}
            }
        },
    )
    .unwrap();
    app.watch(thread);
    watching
        .recv_timeout(Duration::from_secs(10))
        .expect("the app gets the thread's snapshot");
    (app, arrivals)
}

fn percentile(sorted: &[u64], p: f64) -> u64 {
    sorted[((sorted.len() - 1) as f64 * p).round() as usize]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-commander --test it latency::"
)]
async fn the_commander_adds_under_2_ms_at_p99_to_a_streamed_delta() {
    let root = tempfile::tempdir().unwrap();
    let folder = tempfile::tempdir().unwrap();
    let commander = Commander::open(&root.path().join("commander"), "hq")
        .await
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let commander_addr = listener.local_addr().unwrap();
    tokio::spawn({
        let commander = commander.clone();
        async move {
            let _ = commander.serve(listener).await;
        }
    });
    let sat_dir = root.path().join("sat");
    std::fs::create_dir_all(&sat_dir).unwrap();
    let mut daemon = Daemon::start(&sat_dir).await;
    let local = commander.trust().local_credential();
    let target = ftll_satellite::uplink::Target {
        addr: commander_addr.to_string(),
        pin: None,
        auth: Some(local.clone()),
        iroh: None,
    };
    daemon.dial_commander("sat", target, Duration::from_secs(10));

    let mut control = Client::connect(daemon.addr).await;
    let Ok(Reply::Project { project }) = control
        .command(Command::ProjectAdd {
            path: folder.path().to_str().unwrap().into(),
        })
        .await
    else {
        panic!("a project")
    };
    let Ok(Reply::Thread { thread }) = control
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
    // "hang" opens a reply and leaves the run going, for the deltas below.
    let Ok(Reply::MessageSent { run, .. }) = control
        .command(Command::MessageSend {
            thread: thread.id.clone(),
            text: "hang".into(),
            attachments: Vec::new(),
            delivery: ftll_protocol::composer::Delivery::Queue,
        })
        .await
    else {
        panic!("a run")
    };
    let started = daemon
        .backend
        .sessions_started
        .load(std::sync::atomic::Ordering::SeqCst);
    let session = SessionId(format!("ses_{}", started - 1));
    // The commander must have the thread before an app can watch it there.
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let id = thread.id.clone();
        if commander.read(move |core| core.thread_log(&id).is_some()).await {
            break;
        }
        assert!(Instant::now() < deadline, "the thread reaches the commander");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let (_direct, direct) = watch(daemon.addr, None, thread.id.clone(), "direct");
    let (_through, through) = watch(
        commander_addr,
        Some(local),
        thread.id.clone(),
        "through the commander",
    );

    let key = format!("text:{run}");
    let mut sent = Vec::with_capacity(DELTAS);
    for marker in 0..DELTAS {
        sent.push(Instant::now());
        daemon.backend.emit(
            &session,
            &run,
            BackendEventKind::TextDelta {
                key: key.clone(),
                text: format!("<{marker}>"),
            },
        );
        tokio::time::sleep(PACE).await;
    }
    let deadline = Instant::now() + Duration::from_secs(30);
    while direct.lock().unwrap().len() < DELTAS || through.lock().unwrap().len() < DELTAS {
        assert!(Instant::now() < deadline, "every delta reaches both apps");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    let (direct, through) = (direct.lock().unwrap(), through.lock().unwrap());
    let mut added: Vec<u64> = Vec::with_capacity(DELTAS);
    let mut total: Vec<u64> = Vec::with_capacity(DELTAS);
    for (marker, at) in sent.iter().enumerate() {
        let (direct, through) = (direct[&marker], through[&marker]);
        added.push(through.saturating_duration_since(direct).as_micros() as u64);
        total.push(through.duration_since(*at).as_micros() as u64);
    }
    added.sort_unstable();
    total.sort_unstable();
    let p99 = percentile(&added, 0.99);
    println!(
        "commander delta latency over {DELTAS} deltas: added p50 {} µs, p99 {p99} µs, max {} µs; backend to app through the commander p50 {} µs, p99 {} µs",
        percentile(&added, 0.5),
        added[added.len() - 1],
        percentile(&total, 0.5),
        percentile(&total, 0.99),
    );
    assert!(
        p99 < BUDGET,
        "the commander added {p99} µs at p99, over {BUDGET} µs"
    );
}
