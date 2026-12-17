//! The daemons' runtime benchmarks (Q2): the real `ftll` binary and scripted satellites as child
//! processes, each in a throwaway data folder with the file keychain on port 0, and the app's real
//! `ftll-client` linked to the commander. Each metric prints one JSON line (`{"bench":"daemon",…}`)
//! with the machine's load average, so runs compare. Release only (they time the wall clock):
//!
//! `cargo test --release -p ftll-cli --test it perf:: -- --nocapture`

#[cfg(target_os = "macos")]
mod live;
mod scale;

use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use ftll_client::{Client as App, ClientConfig, Outbox, Topic, Update};
use ftll_protocol::machine::{self, MachineStatus};
use ftll_protocol::{Command, Event, LogId, Reply, Seq, StreamItem, Thread};
use ftll_testkit::fleet::{Launcher, UP_LISTENING, spawn};
use ftll_testkit::{Client, Fleet};
use serde_json::json;

const FTLL: &str = env!("CARGO_BIN_EXE_ftll");
/// Only a real hang reaches it.
const WAIT: Duration = Duration::from_secs(60);
/// The deltas a streamed burst holds.
const FLOOD: usize = 20_000;
/// The tool calls an item burst holds, each running then done: events the satellite can't join.
const ITEMS: usize = 2_000;

/// The one-minute load average: compare runs within a load band.
fn load() -> f64 {
    std::process::Command::new("sysctl")
        .args(["-n", "vm.loadavg"])
        .output()
        .ok()
        .and_then(|out| {
            String::from_utf8_lossy(&out.stdout)
                .split_whitespace()
                .find_map(|word| word.parse().ok())
        })
        .unwrap_or(f64::NAN)
}

fn emit(metric: &str, value: serde_json::Value) {
    println!(
        "{}",
        json!({"bench": "daemon", "metric": metric, "value": value, "load": load()})
    );
}

/// A process's resident memory, in MiB.
fn rss_mib(pid: u32) -> f64 {
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &pid.to_string()])
        .output()
        .expect("ps");
    let kib: f64 = String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .expect("an rss");
    kib / 1024.0
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

async fn online(client: &mut Client, name: &str) {
    let deadline = Instant::now() + WAIT;
    loop {
        let Ok(Reply::Machines { machines }) = client.command(Command::Machine(machine::Command::List)).await
        else {
            panic!("the construct lists machines")
        };
        if machines
            .iter()
            .any(|m| m.id.as_str() == name && m.status == MachineStatus::Online)
        {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "{name} never came online: {machines:?}"
        );
        tokio::time::sleep(Duration::from_millis(2)).await;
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

fn send(text: &str, thread: &Thread) -> Command {
    Command::MessageSend {
        thread: thread.id.clone(),
        text: text.into(),
        attachments: Vec::new(),
        delivery: ftll_protocol::composer::Delivery::Queue,
    }
}

/// An app linked to the commander, every update stamped with when it arrived.
struct Watcher {
    app: App,
    rx: mpsc::Receiver<(Instant, Update)>,
}

impl Watcher {
    fn start(addr: std::net::SocketAddr, auth: String) -> Self {
        let (tx, rx) = mpsc::channel();
        let app = App::start(
            ClientConfig {
                addr,
                launch: None,
                name: "perf".into(),
                handshake_timeout: Duration::from_secs(10),
                auth: Some(auth),
                remote: None,
            },
            move |update| {
                let _ = tx.send((Instant::now(), update));
            },
        )
        .unwrap();
        Self { app, rx }
    }

    /// The arrival of the first update `until` accepts.
    fn until(&self, what: &str, mut until: impl FnMut(&Update) -> bool) -> Instant {
        let deadline = Instant::now() + WAIT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let (at, update) = self
                .rx
                .recv_timeout(left)
                .unwrap_or_else(|_| panic!("timed out waiting for {what}"));
            if until(&update) {
                return at;
            }
        }
    }

    fn event(update: &Update, thread: &Thread, want: impl Fn(&Event) -> bool) -> bool {
        matches!(update, Update::Stream { topic: Topic::Thread(t), item: StreamItem::Event(record) }
            if *t == thread.id && want(&record.event))
    }
}

/// A commander with one scripted satellite, a thread on it, and an app watching the thread.
struct Bench {
    fleet: Fleet,
    root: tempfile::TempDir,
    _folder: tempfile::TempDir,
    control: Client,
    thread: Thread,
    log: LogId,
    watcher: Watcher,
}

impl Bench {
    async fn start() -> Self {
        let root = tempfile::tempdir().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let mut fleet = Fleet::with_commander(FTLL, root.path())
            .unwrap()
            .launch_with(Launcher::this_test_binary("scripted_satellite"));
        fleet.add_satellite().unwrap();
        let mut control = fleet.commander().client().await;
        online(&mut control, "sat-0").await;
        let mut direct = fleet.satellite(0).client().await;
        let log = direct.welcome.log.clone().unwrap();
        let thread = thread_on(&mut direct, folder.path()).await;
        let watcher = Watcher::start(fleet.commander().addr, fleet.commander().credential());
        watcher.until("the thread in the shell", |update| match update {
            Update::Stream {
                item: StreamItem::Shell(snapshot),
                ..
            } => snapshot.threads.iter().any(|t| t.id == thread.id),
            update => {
                Watcher::event(update, &thread, |_| false)
                    || matches!(update, Update::Stream { item: StreamItem::Event(r), .. }
                    if matches!(&r.event, Event::ThreadCreated { thread: t } if t.id == thread.id))
            }
        });
        watcher.app.watch(thread.id.clone());
        watcher.until("the thread's snapshot", |update| {
            matches!(update, Update::Stream { item: StreamItem::Thread(s), .. } if s.thread.id == thread.id)
        });
        Self {
            fleet,
            root,
            _folder: folder,
            control,
            thread,
            log,
            watcher,
        }
    }

    /// Sends `text` through the commander and waits for its run to finish; returns when the
    /// send was made, its first token arrived and its run finished, as the app saw them.
    async fn turn(&mut self, text: &str) -> (Instant, Instant, Instant) {
        let sent = Instant::now();
        self.control.command(send(text, &self.thread)).await.unwrap();
        let thread = self.thread.clone();
        let first = self.watcher.until("the first token", |u| {
            Watcher::event(u, &thread, |e| matches!(e, Event::ItemTextAppended { .. }))
        });
        let done = self.watcher.until("the run to finish", |u| {
            Watcher::event(u, &thread, |e| matches!(e, Event::RunFinished { .. }))
        });
        (sent, first, done)
    }

    /// Sends `text` through the commander; returns when it was sent and when the app saw its run
    /// finish. For runs with no text, which have no first token.
    async fn run(&mut self, text: &str) -> (Instant, Instant) {
        let sent = Instant::now();
        self.control.command(send(text, &self.thread)).await.unwrap();
        let thread = self.thread.clone();
        let done = self.watcher.until("the run to finish", |u| {
            Watcher::event(u, &thread, |e| matches!(e, Event::RunFinished { .. }))
        });
        (sent, done)
    }

    /// The last event in the commander's mirror of the satellite's log.
    fn mirrored(&self) -> Option<Seq> {
        let path = self
            .root
            .path()
            .join("commander")
            .join("mirrors")
            .join(format!("{}.sqlite", self.log));
        let store = ftll_store::Store::open_mirror(&path, &self.log).ok()?;
        store.last_seq().ok()
    }

    fn satellite_log(&self) -> ftll_store::Store {
        let path = self.root.path().join("sat-0").join("ftlld.sqlite");
        ftll_store::Store::open(&path, &[]).unwrap()
    }

    /// The last event in the satellite's own log.
    fn logged(&self) -> Seq {
        self.satellite_log().last_seq().unwrap()
    }

    /// The satellite's log once a run that started after `after` finished in it: its last event.
    async fn run_logged_after(&self, after: Seq) -> Seq {
        let deadline = Instant::now() + WAIT;
        loop {
            let events = self.satellite_log().log_after(after, usize::MAX).unwrap();
            if events
                .iter()
                .any(|r| matches!(r.event, Event::RunFinished { .. }))
            {
                return events.last().map_or(after, |r| r.seq);
            }
            assert!(
                Instant::now() < deadline,
                "the satellite never logged the run's end"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

fn up_command(binary: &Path, data: &Path) -> std::process::Command {
    let mut command = std::process::Command::new(binary);
    command
        .args([
            "up",
            "--port",
            "0",
            "--name",
            "home",
            "--no-opencode",
            "--data-dir",
        ])
        .arg(data)
        // Never a person's real keychain.
        .env(ftll_testkit::fleet::KEYCHAIN.0, ftll_testkit::fleet::KEYCHAIN.1)
        .env("RUST_LOG", "warn");
    command
}

fn wait_for_home(runtime: &tokio::runtime::Runtime, addr: std::net::SocketAddr, data: &Path) {
    let token =
        ftll_link::pairing::read_local_token(&data.join("commander").join(ftll_link::pairing::LOCAL_TOKEN))
            .unwrap()
            .expect("a local token");
    runtime.block_on(async {
        let mut client = Client::connect_as(
            addr,
            Some(ftll_protocol::machine::Credential::Local(token).to_auth()),
        )
        .await;
        online(&mut client, "home").await;
    });
}

fn stop_up(child: &mut std::process::Child) {
    let _ = std::process::Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status();
    assert!(child.wait().unwrap().success(), "ftll up stopped cleanly");
}

#[cfg(target_os = "macos")]
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-cli --test it perf::installed_build"
)]
fn installed_build_restarts_within_the_up_budget() {
    use crate::release::{Stopping, build};
    use ftll_release::install::{Swap, Target, says_version};

    let runtime = tokio::runtime::Runtime::new().unwrap();
    let version = ftll_release::fake::newer_versions().0;
    let stage = tempfile::tempdir().unwrap();
    let new = stage.path().join("ftll");
    build(&new, Some(&version));
    let expected = version.parse().unwrap();
    says_version(&new, &expected).unwrap();
    let mut restarts = [Duration::ZERO; 3];
    for elapsed in &mut restarts {
        let dir = tempfile::tempdir().unwrap();
        let installed = dir.path().join("bin/ftll");
        let data = dir.path().join("data");
        build(&installed, None);
        let start = || {
            let mut command = up_command(&installed, &data);
            command.env("HOME", dir.path());
            let (child, addr) = spawn(command, UP_LISTENING, "installed ftll up").unwrap();
            let child = Stopping(child);
            wait_for_home(&runtime, addr, &data);
            child
        };

        let mut old = start();
        let install = Instant::now();
        Swap::put(&Target::of(&installed), &new).unwrap();
        assert!(old.0.try_wait().unwrap().is_none());
        // Measure the outage separately from the work done while the old build serves.
        let restart = Instant::now();
        stop_up(&mut old.0);
        let mut current = start();
        *elapsed = restart.elapsed();
        let total = install.elapsed();
        says_version(&installed, &expected).unwrap();
        stop_up(&mut current.0);
        emit(
            "up.installed",
            json!({"restart_ms": ms(*elapsed), "install_to_ready_ms": ms(total), "errors": 0}),
        );
    }
    restarts.sort();
    assert!(
        restarts[1] < Duration::from_millis(500),
        "restart to ready {restarts:?}"
    );
}

/// `ftll up`, this machine's commander and satellite in one process, from exec to listening and
/// to its satellite online, and its memory at rest.
#[test]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-cli --test it perf:: -- --nocapture"
)]
fn ftll_up_starts_quickly_and_rests_small() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (mut listening, mut ready) = (Vec::new(), Vec::new());
    let mut rest = 0.0;
    for _ in 0..3 {
        let data = tempfile::tempdir().unwrap();
        let command = up_command(Path::new(FTLL), data.path());
        let started = Instant::now();
        let (mut child, addr) = spawn(command, UP_LISTENING, "ftll up").unwrap();
        listening.push(started.elapsed());
        wait_for_home(&runtime, addr, data.path());
        ready.push(started.elapsed());
        // At rest: a moment after start, nothing asked of it.
        std::thread::sleep(Duration::from_millis(500));
        rest = rss_mib(child.id());
        emit(
            "up.sample",
            json!({"ready_ms": ms(*ready.last().unwrap()), "rss_mib": rest}),
        );
        stop_up(&mut child);
    }
    let best = |samples: &[Duration]| samples.iter().copied().min().unwrap();
    emit("up.listening_ms", json!(ms(best(&listening))));
    emit("up.ready_ms", json!(ms(best(&ready))));
    emit("up.rss_rest_mib", json!(rest));
    assert!(
        best(&ready) < Duration::from_millis(500),
        "ftll up took {:?} to be ready",
        best(&ready)
    );
    // Its satellite joins its commander in memory, in about 15 ms. Hashing the binary in software
    // for the build both announce (U6) took 250 ms of it, before the satellite dialed (Q2).
    let joined = listening
        .iter()
        .zip(&ready)
        .map(|(listening, ready)| ready.saturating_sub(*listening))
        .min()
        .unwrap();
    emit("up.joined_ms", json!(ms(joined)));
    assert!(
        joined < Duration::from_millis(150),
        "ftll up's satellite took {joined:?} to join its commander"
    );
}

/// Through a commander to a scripted satellite and back to an app linked to the commander: a
/// message's first token, a 20,000-delta burst and a 2,000-tool-call burst end to end, the
/// commander's mirror catching up on a tool-call burst it was down for, and both daemons' memory
/// under that load.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[cfg_attr(
    debug_assertions,
    ignore = "wall-clock budget, release only: cargo test --release -p ftll-cli --test it perf:: -- --nocapture"
)]
async fn a_message_streams_back_through_the_commander_quickly() {
    let mut bench = Bench::start().await;
    let commander = bench.fleet.commander().pid();
    let satellite = bench.fleet.satellite(0).pid();
    emit("commander.rss_rest_mib", json!(rss_mib(commander)));
    emit("satellite.rss_rest_mib", json!(rss_mib(satellite)));

    // Send to first token, as the app sees it: the commander routes the send, the satellite starts
    // the run, the backend answers, the satellite logs it and the commander mirrors and publishes it.
    let mut first = Vec::new();
    for _ in 0..21 {
        let (sent, token, _) = bench.turn("say hi").await;
        first.push(token - sent);
    }
    first.sort();
    let p50 = first[first.len() / 2];
    emit(
        "e2e.send_to_first_token_ms",
        json!({"p50": ms(p50), "max": ms(first[first.len() - 1]), "n": first.len()}),
    );

    // Ingest: a burst of deltas, from the send to the app seeing the run finish after the last.
    // The satellite joins deltas that come faster than it writes, so the log holds fewer events.
    let before = bench.logged();
    let (sent, _, done) = bench.turn(&format!("flood {FLOOD}")).await;
    let burst = done - sent;
    let events = bench.logged().0 - before.0;
    emit(
        "ingest.burst",
        json!({"deltas": FLOOD, "log_events": events, "ms": ms(burst), "deltas_per_s": FLOOD as f64 / burst.as_secs_f64()}),
    );
    // Ingest of events that can't be joined: tool calls, each upserted running and then done.
    let before = bench.logged();
    let (sent, done) = bench.run(&format!("items {ITEMS}")).await;
    let items = done - sent;
    let events = bench.logged().0 - before.0;
    emit(
        "ingest.items",
        json!({"items": ITEMS, "log_events": events, "ms": ms(items), "events_per_s": events as f64 / items.as_secs_f64()}),
    );
    // Opening the thread, now 2,000 tool calls and a 20,000-delta reply long: another app asks
    // for it and gets its snapshot through the commander's mirror, best of five.
    let opener = Watcher::start(bench.fleet.commander().addr, bench.fleet.commander().credential());
    let mut opened = Vec::new();
    for _ in 0..5 {
        let id = bench.thread.id.clone();
        let started = Instant::now();
        opener.app.watch(id.clone());
        let at = opener.until("the thread's snapshot", |update| {
            matches!(update, Update::Stream { item: StreamItem::Thread(s), .. } if s.thread.id == id)
        });
        opened.push(at - started);
        opener.app.unwatch(bench.thread.id.clone());
    }
    let open = opened.iter().copied().min().unwrap();
    emit("thread.open_ms", json!({"best": ms(open), "items": ITEMS}));
    // Part of the thread switch's 50 ms budget (docs/DESIGN.md §8.1): 4 ms when measured (Q2).
    assert!(
        open < Duration::from_millis(50),
        "opening the thread took {open:?}"
    );
    emit("commander.rss_load_mib", json!(rss_mib(commander)));
    emit("satellite.rss_load_mib", json!(rss_mib(satellite)));

    // Catch-up: the commander down while the satellite streams a burst, then back.
    bench.fleet.kill_commander().unwrap();
    let mut direct = bench.fleet.satellite(0).client().await;
    let before = bench.logged();
    direct
        .command(send(&format!("items {ITEMS}"), &bench.thread))
        .await
        .unwrap();
    let target = bench.run_logged_after(before).await;
    let behind = target.0 - bench.mirrored().map_or(0, |s| s.0);
    let restarted = Instant::now();
    bench.fleet.restart_commander().unwrap();
    let deadline = Instant::now() + WAIT;
    while bench.mirrored() < Some(target) {
        assert!(Instant::now() < deadline, "the mirror never caught up");
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    let caught_up = restarted.elapsed();
    let load_rss = [rss_mib(bench.fleet.commander().pid()), rss_mib(satellite)];
    emit(
        "mirror.catch_up",
        json!({"events": behind, "ms": ms(caught_up), "per_s": behind as f64 / caught_up.as_secs_f64()}),
    );
    emit(
        "commander.rss_after_catch_up_mib",
        json!(rss_mib(bench.fleet.commander().pid())),
    );

    drop(bench.watcher);
    bench.fleet.stop().unwrap();
    // Regression guards, an order of magnitude past what they measure (docs/DESIGN.md §8.1).
    assert!(p50 < Duration::from_millis(50), "send to first token p50 {p50:?}");
    let per_s = events as f64 / items.as_secs_f64();
    assert!(per_s > 5_000.0, "ingest of tool calls: {per_s:.0} events/s");
    assert!(
        caught_up < Duration::from_secs(3),
        "the mirror caught up on {behind} events in {caught_up:?}"
    );
    assert!(
        load_rss.iter().all(|&mib| mib < 200.0),
        "memory under load: {load_rss:?} MiB"
    );
}
