//! Machines linked over an SSH session the commander keeps open: `ssh … ftll satellite --stdio`.
//!
//! Each runs on a task of its own that opens the session, serves the satellite's link as any
//! other satellite's (registration, the mirror, commands), and opens it again with backoff when
//! it drops: the machine slept, the network moved, the commander restarted. The satellite on the
//! other end is trusted as the SSH user that started it, and may register only as the machine
//! it was added as.
//!
//! They are kept in `ssh.json` in the commander's folder, written whole and renamed into place,
//! so the next start links them again. A machine is written there once it first came online, and
//! taken out before its session is stopped.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ftll_link::transport::stdio::{CommandDialer, Said};
use ftll_link::{Dialer, Link, Trusted};
use ftll_protocol::MachineId;
use ftll_protocol::link::Role;
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

use super::remote::Remote;
use crate::Commander;

/// The file in the commander's folder that keeps them.
pub const FILE: &str = "ssh.json";
/// How long the satellite on the other end has to say hello: it starts its agent backend first.
pub const HELLO: Duration = Duration::from_secs(120);
/// The first wait before opening a dropped session again, doubling up to [`MOST`].
const FIRST: Duration = Duration::from_secs(1);
const MOST: Duration = Duration::from_secs(60);
/// A session that stayed up this long starts the backoff over.
const STABLE: Duration = Duration::from_secs(30);

/// One machine linked over SSH, as `ssh.json` keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kept {
    pub machine: MachineId,
    /// What `ssh` takes.
    pub target: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dir: Option<String>,
}

impl Kept {
    pub fn remote(&self) -> Remote {
        Remote::new(self.target.clone(), self.port, self.dir.clone())
    }
}

/// How a session ended, for whoever waits on its first one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ended {
    /// Still opening, or up.
    No,
    /// It ended; what `ssh` and the satellite last said, and why the link closed.
    Yes { said: String, why: String },
}

/// A running link task: stopping it closes its session and ends the task.
struct Running {
    kept: Kept,
    stop: watch::Sender<bool>,
}

/// Every machine linked over SSH now, and the file that keeps them.
#[derive(Default)]
pub struct Links {
    running: Mutex<HashMap<MachineId, Running>>,
    /// One write of `ssh.json` at a time, each from what it holds then.
    writing: tokio::sync::Mutex<()>,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// What `ssh.json` in `dir` holds; nothing when it isn't there or can't be read.
pub fn read(dir: &Path) -> Vec<Kept> {
    match std::fs::read(dir.join(FILE)) {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|error| {
            tracing::warn!(%error, "ignoring an ssh.json that doesn't read");
            Vec::new()
        }),
        Err(_) => Vec::new(),
    }
}

fn write(dir: &Path, kept: &[Kept]) -> std::io::Result<()> {
    let staged: PathBuf = dir.join(format!("{FILE}.tmp"));
    let bytes = serde_json::to_vec_pretty(kept).map_err(std::io::Error::other)?;
    std::fs::write(&staged, bytes)?;
    std::fs::rename(&staged, dir.join(FILE))
}

impl Links {
    /// Whether `machine` is linked over SSH by this commander.
    pub fn has(&self, machine: &MachineId) -> bool {
        lock(&self.running).contains_key(machine)
    }

    /// Changes `ssh.json` with `change`, under the write lock, off the async workers.
    async fn keep(
        &self,
        dir: &Path,
        change: impl FnOnce(&mut Vec<Kept>) + Send + 'static,
    ) -> std::io::Result<()> {
        let _writing = self.writing.lock().await;
        let dir = dir.to_owned();
        tokio::task::spawn_blocking(move || {
            let mut kept = read(&dir);
            change(&mut kept);
            write(&dir, &kept)
        })
        .await
        .map_err(std::io::Error::other)?
    }

    /// Keeps `kept`, replacing what was kept for its machine.
    pub async fn remember(&self, dir: &Path, kept: Kept) -> std::io::Result<()> {
        self.keep(dir, move |all| {
            all.retain(|old| old.machine != kept.machine);
            all.push(kept);
        })
        .await
    }

    /// Stops linking `machine` over SSH: out of `ssh.json` first, then its session closes.
    /// Whether it was kept or linked.
    pub async fn forget(&self, dir: &Path, machine: &MachineId) -> std::io::Result<bool> {
        let (gone, was) = (
            machine.clone(),
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
        );
        let found = was.clone();
        self.keep(dir, move |all| {
            let before = all.len();
            all.retain(|old| old.machine != gone);
            found.store(all.len() != before, std::sync::atomic::Ordering::SeqCst);
        })
        .await?;
        let stopped = self.stop(machine);
        Ok(stopped || was.load(std::sync::atomic::Ordering::SeqCst))
    }

    /// Stops `machine`'s task, if one runs. Its session closes, and the machine goes offline
    /// once the satellite's link has ended.
    pub fn stop(&self, machine: &MachineId) -> bool {
        match lock(&self.running).remove(machine) {
            Some(running) => {
                running.stop.send_replace(true);
                true
            }
            None => false,
        }
    }

    /// Starts linking `kept` over SSH, replacing any task the machine had. The returned receiver
    /// says when the first session ends.
    pub fn start(&self, commander: &Arc<Commander>, kept: Kept) -> watch::Receiver<Ended> {
        let (stop, stopped) = watch::channel(false);
        let (ended, first) = watch::channel(Ended::No);
        let running = Running {
            kept: kept.clone(),
            stop,
        };
        if let Some(old) = lock(&self.running).insert(kept.machine.clone(), running) {
            old.stop.send_replace(true);
        }
        tokio::spawn(run(Arc::downgrade(commander), kept, stopped, ended));
        first
    }

    /// The machines linked now, as kept.
    pub fn kept(&self) -> Vec<Kept> {
        lock(&self.running)
            .values()
            .map(|running| running.kept.clone())
            .collect()
    }
}

/// Until `stop` says so, or its sender is gone.
async fn stopped(stop: &mut watch::Receiver<bool>) {
    while !*stop.borrow_and_update() {
        if stop.changed().await.is_err() {
            return;
        }
    }
}

/// Opens `kept`'s session again and again until stopped, waiting longer after each that failed
/// quickly. Tells `first` how the first one ended.
async fn run(
    commander: std::sync::Weak<Commander>,
    kept: Kept,
    mut stop: watch::Receiver<bool>,
    first: watch::Sender<Ended>,
) {
    let remote = kept.remote();
    let mut attempt = 0u32;
    let mut first = Some(first);
    loop {
        if *stop.borrow() {
            return;
        }
        let Some(strong) = commander.upgrade() else {
            return;
        };
        let said = Said::default();
        let dialer = CommandDialer::new(
            remote.program().clone(),
            remote.satellite_args(kept.machine.as_str()),
        )
        .peer(format!("{PEER}{}", kept.target))
        .keep_said(said.clone());
        let opened = Instant::now();
        let why = session(strong, &dialer, &kept.machine, &mut stop).await;
        if let Some(first) = first.take() {
            first.send_replace(Ended::Yes {
                said: said.text(),
                why: why.clone(),
            });
        }
        if *stop.borrow() {
            return;
        }
        if opened.elapsed() >= STABLE {
            attempt = 0;
        }
        let delay = FIRST.saturating_mul(1 << attempt.min(6)).min(MOST);
        attempt = attempt.saturating_add(1);
        tracing::info!(machine = %kept.machine, target = %kept.target, %why, ?delay, "the SSH link ended; opening it again");
        tokio::select! {
            () = stopped(&mut stop) => return,
            () = tokio::time::sleep(delay) => {}
        }
    }
}

/// What an SSH link's peer starts with, so the commander can tell its route.
pub const PEER: &str = "ssh:";

/// One session: opens it, serves the satellite's link until it ends or `stop` says so, and
/// returns why it ended.
async fn session(
    commander: Arc<Commander>,
    dialer: &CommandDialer,
    machine: &MachineId,
    stop: &mut watch::Receiver<bool>,
) -> String {
    let stream = match dialer.dial().await {
        Ok(stream) => stream,
        Err(error) => return format!("couldn't start ssh: {error}"),
    };
    let mut config = commander.link_config();
    config.handshake_timeout = HELLO;
    let trusted = Trusted::roles([Role::Satellite]);
    // Dropping the stream (on a stop) kills `ssh`, which ends the satellite on the other end.
    let (link, incoming, accepted) = tokio::select! {
        accepted = Link::accept(stream, config, &trusted) => match accepted {
            Ok(accepted) => accepted,
            Err(error) => return error.to_string(),
        },
        () = stopped(stop) => return "stopped".into(),
    };
    let serve = commander.serve_ssh(link.clone(), incoming, accepted.hello, machine.clone());
    tokio::pin!(serve);
    tokio::select! {
        served = &mut serve => match (served, link.error()) {
            (Err(error), _) | (Ok(()), Some(error)) => error.to_string(),
            (Ok(()), None) => "the link closed".into(),
        },
        () = stopped(stop) => {
            link.close("stopped linking over SSH");
            // Served to its end, which records the machine offline.
            let _ = serve.await;
            "stopped".into()
        }
    }
}
