//! How long a streamed reply's text takes to reach the app, through the real satellite server
//! and the real `ftll-client` connection on loopback: from the backend handing the orchestrator a
//! delta to the client's `on_update` seeing it.
//!
//! `delta_latency` is a measurement, run by hand:
//! `cargo test --release -p ftll-testkit --test link_latency -- --ignored --nocapture`.
//! `chat_stays_fast_while_a_100_mb_blob_moves_on_the_same_link` is the guarantee lanes make: bulk
//! bytes never hold up chat. Its budget is on the wall clock, so it runs in release builds only:
//! `cargo test --release -p ftll-testkit --test link_latency -- --nocapture`.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ftll_backend::{BackendEventKind, SessionId};
use ftll_client::{Client as App, ClientConfig, Outbox, Update};
use ftll_protocol::{Command, Event, Reply, RunId, StreamItem};
use ftll_testkit::{Client, Daemon};

/// A thread with a run that stays open, and an app watching it.
struct Bench {
    daemon: Daemon,
    session: SessionId,
    run: RunId,
    app: App,
    /// When each marked delta reached the app.
    arrivals: Arc<Mutex<Vec<(usize, Instant)>>>,
    _dirs: (tempfile::TempDir, tempfile::TempDir),
}

impl Bench {
    async fn start() -> Self {
        let data = tempfile::tempdir().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let daemon = Daemon::start(data.path()).await;
        let mut control = Client::connect(daemon.addr).await;
        let Ok(Reply::Project { project }) = control
            .command(Command::ProjectAdd {
                path: folder.path().to_str().unwrap().into(),
            })
            .await
        else {
            panic!("the project is added")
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
            panic!("the thread is created")
        };
        // "hang" starts a reply and leaves the run open, for the deltas below.
        let Ok(Reply::MessageSent { run, .. }) = control
            .command(Command::MessageSend {
                thread: thread.id.clone(),
                text: "hang".into(),
            })
            .await
        else {
            panic!("the message is sent")
        };
        let started = daemon
            .backend
            .sessions_started
            .load(std::sync::atomic::Ordering::SeqCst);
        let session = SessionId(format!("ses_{}", started - 1));

        let arrivals = Arc::new(Mutex::new(Vec::new()));
        let (ready, watching) = std::sync::mpsc::channel();
        let seen = arrivals.clone();
        let app = App::start(
            ClientConfig {
                addr: daemon.addr,
                launch: None,
                name: "latency".into(),
                handshake_timeout: Duration::from_secs(10),
                auth: None,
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
                            for marker in markers(&text) {
                                seen.push((marker, now));
                            }
                        }
                    }
                    StreamItem::Shell(_) | StreamItem::Git(_) => {}
                }
            },
        )
        .unwrap();
        app.watch(thread.id.clone());
        watching
            .recv_timeout(Duration::from_secs(10))
            .expect("the app gets the thread's snapshot");
        Self {
            daemon,
            session,
            run,
            app,
            arrivals,
            _dirs: (data, folder),
        }
    }

    /// Streams `count` deltas, one every `pace`, and returns each one's latency in microseconds,
    /// with when it was sent.
    async fn stream(&self, count: usize, pace: Duration) -> Vec<(Instant, u64)> {
        self.arrivals.lock().unwrap().clear();
        let key = format!("text:{}", self.run);
        let mut sent = Vec::with_capacity(count);
        for marker in 0..count {
            sent.push(Instant::now());
            self.daemon.backend.emit(
                &self.session,
                &self.run,
                BackendEventKind::TextDelta {
                    key: key.clone(),
                    text: format!("<{marker}>"),
                },
            );
            tokio::time::sleep(pace).await;
        }
        let deadline = Instant::now() + Duration::from_secs(30);
        while self.arrivals.lock().unwrap().len() < count {
            assert!(Instant::now() < deadline, "every delta arrives");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let arrivals = self.arrivals.lock().unwrap();
        let mut latencies = vec![(sent[0], 0); count];
        for &(marker, at) in arrivals.iter() {
            latencies[marker] = (sent[marker], at.duration_since(sent[marker]).as_micros() as u64);
        }
        latencies
    }
}

fn markers(text: &str) -> impl Iterator<Item = usize> + '_ {
    text.split('<')
        .filter_map(|piece| piece.strip_suffix('>'))
        .filter_map(|n| n.parse().ok())
}

fn percentile(sorted: &[u64], p: f64) -> u64 {
    let at = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[at]
}

fn summary(label: &str, latencies: &mut [u64]) -> (u64, u64) {
    latencies.sort_unstable();
    let (p50, p99) = (percentile(latencies, 0.50), percentile(latencies, 0.99));
    println!(
        "{label}: n={} p50={:.3}ms p99={:.3}ms max={:.3}ms",
        latencies.len(),
        p50 as f64 / 1000.0,
        p99 as f64 / 1000.0,
        *latencies.last().unwrap() as f64 / 1000.0,
    );
    (p50, p99)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "a measurement: run with --ignored --nocapture, in release"]
async fn delta_latency() {
    let bench = Bench::start().await;
    // Warm up, then measure.
    bench.stream(100, Duration::from_millis(2)).await;
    let mut latencies: Vec<u64> = bench
        .stream(2000, Duration::from_millis(2))
        .await
        .into_iter()
        .map(|(_, latency)| latency)
        .collect();
    summary("delta latency, loopback", &mut latencies);
    drop(bench.app);
}

// Links
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-testkit --test link_latency"
)]
async fn chat_stays_fast_while_a_100_mb_blob_moves_on_the_same_link() {
    let bench = Bench::start().await;
    let size = 100 * 1024 * 1024;
    let bytes: Vec<u8> = (0..size).map(|i| (i * 31 % 251) as u8).collect();
    let expected = ftll_client::blob_id(&bytes);
    let stored = tokio::time::timeout(Duration::from_secs(120), bench.app.put_blob(bytes))
        .await
        .expect("the upload finishes")
        .unwrap()
        .expect("the blob is stored");
    assert_eq!(stored, expected);

    // Baseline, then the same stream while the blob comes back down the same link.
    let mut quiet: Vec<u64> = bench
        .stream(300, Duration::from_millis(2))
        .await
        .into_iter()
        .map(|(_, latency)| latency)
        .collect();
    summary("deltas, link idle", &mut quiet);

    // Fetch it again and again while the deltas stream, noting when each fetch ran.
    let fetching = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let fetcher = {
        let (app, blob, fetching) = (bench.app.clone(), stored.clone(), fetching.clone());
        tokio::spawn(async move {
            let mut windows = Vec::new();
            while fetching.load(std::sync::atomic::Ordering::SeqCst) {
                let started = Instant::now();
                let got = tokio::time::timeout(Duration::from_secs(120), app.get_blob(blob.clone()))
                    .await
                    .expect("the download finishes")
                    .unwrap()
                    .expect("the blob comes back");
                let ended = Instant::now();
                assert_eq!(got.len(), size);
                assert_eq!(ftll_client::blob_id(&got), blob, "byte for byte");
                windows.push((started, ended));
            }
            windows
        })
    };
    let latencies = bench.stream(2000, Duration::from_millis(1)).await;
    fetching.store(false, std::sync::atomic::Ordering::SeqCst);
    let windows = fetcher.await.unwrap();
    let moved: Duration = windows.iter().map(|(start, end)| *end - *start).sum();
    println!(
        "{} fetches of the 100 MB blob, {:.0} MB/s",
        windows.len(),
        windows.len() as f64 * size as f64 / 1e6 / moved.as_secs_f64()
    );
    // Only deltas sent while a fetch was moving bytes count.
    let mut during: Vec<u64> = latencies
        .into_iter()
        .filter(|(sent, _)| windows.iter().any(|(start, end)| start <= sent && sent < end))
        .map(|(_, latency)| latency)
        .collect();
    assert!(
        during.len() >= 500,
        "enough deltas overlap the transfers to measure: {}",
        during.len()
    );
    let (_, p99) = summary("deltas, during the 100 MB lane", &mut during);
    assert!(
        p99 < 5_000,
        "chat delta p99 stays under 5 ms while the lane runs: {:.3} ms",
        p99 as f64 / 1000.0
    );
}
