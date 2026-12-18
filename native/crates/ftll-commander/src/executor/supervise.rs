//! A managed Executor: the pinned release, installed into and run from the commander's own folder
//! (`<commander>/executor/`), apart from any Executor of the user's.
//!
//! - `npm/`: the `executor` npm package, installed only by `executor.install` (`ftll mcp executor
//!   install`), never silently.
//! - `home/`: the process's `HOME`, where Executor's launcher keeps the native runtime it
//!   downloads, so nothing lands in the user's `~/.executor`.
//! - `data/`: `EXECUTOR_DATA_DIR`, with its keys in a file (`keys.json`, mode 0600): the API key
//!   the commander opens it with never leaves this machine.
//! - `executor.log`: its output.
//!
//! The supervisor starts `executor serve` in a process group of its own on the port the commander
//! chose once, waits for `/mcp/whoami` to accept the key, and starts it again (backing off) if it
//! exits. An Executor a crashed commander left running in the same folder is adopted, not doubled.
//! Stopping sends `SIGTERM`, which Executor answers by shutting down its own children.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Weak;
use std::time::Duration;

use ftll_protocol::executor::{PACKAGE, PINNED};
use ftll_retry::{Backoff, Retry};
use tokio::process::Command;
use tokio::sync::watch;

use super::{Credential, Executor, Update};

/// How long Executor has to answer after it starts.
const READY: Duration = Duration::from_secs(120);
/// How long it has to exit after `SIGTERM`.
const GRACE: Duration = Duration::from_secs(10);
/// How often an adopted Executor is checked.
const CHECK: Duration = Duration::from_secs(10);
/// The waits before starting again after a failed start or a stop.
const RESTART: Backoff = Backoff {
    first: Duration::from_secs(1),
    max: Duration::from_secs(60),
};
/// An Executor that ran this long before it stopped starts the waits over.
const STABLE: Duration = Duration::from_secs(60);
/// How long `npm install` and the first download may take.
const INSTALL: Duration = Duration::from_secs(15 * 60);

/// Variables of the user's that would point Executor elsewhere or replace its keys.
const CLEARED: [&str; 9] = [
    "EXECUTOR_API_KEY",
    "EXECUTOR_ENCRYPTION_KEY",
    "EXECUTOR_HOST",
    "EXECUTOR_ACCESS_TOKEN",
    "EXECUTOR_BROWSER_ORIGIN",
    "EXECUTOR_WEBHOOK_ORIGIN",
    "EXECUTOR_PORT",
    "EXECUTOR_DATA_DIR",
    "EXECUTOR_KEY_STORAGE",
];

/// The npm launcher, once installed.
pub fn launcher(dir: &Path) -> PathBuf {
    dir.join("npm").join("node_modules").join(".bin").join("executor")
}

/// The native runtime the launcher downloaded for the pinned release.
fn runtime(dir: &Path) -> PathBuf {
    dir.join("home")
        .join(".executor")
        .join("v2")
        .join("launcher")
        .join(PINNED)
        .join(if cfg!(windows) { "executor.exe" } else { "executor" })
}

/// The program a managed Executor runs: `FTLL_EXECUTOR_BIN` when set (tests, and anyone who
/// keeps the runtime elsewhere), else the pinned runtime installed here.
pub fn binary(dir: &Path) -> Option<PathBuf> {
    if let Some(given) = std::env::var_os("FTLL_EXECUTOR_BIN") {
        let given = PathBuf::from(given);
        return given.is_file().then_some(given);
    }
    let runtime = runtime(dir);
    runtime.is_file().then_some(runtime)
}

/// Installs the pinned release into `dir`: the npm package, then the native runtime its launcher
/// downloads on first run. Returns the version it reports.
pub async fn install(dir: &Path) -> Result<String, String> {
    tokio::fs::create_dir_all(dir.join("npm"))
        .await
        .map_err(|error| error.to_string())?;
    let npm = if cfg!(windows) { "npm.cmd" } else { "npm" };
    let installed = Command::new(npm)
        .args(["install", "--no-fund", "--no-audit", "--prefix"])
        .arg(dir.join("npm"))
        .arg(format!("{PACKAGE}@{PINNED}"))
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(INSTALL, installed)
        .await
        .map_err(|_| "npm took too long to install Executor".to_owned())?
        .map_err(|error| {
            format!("npm didn't run ({error}); FTLL installs Executor with npm, so install Node.js first")
        })?;
    if !output.status.success() {
        return Err(format!(
            "npm couldn't install {PACKAGE}@{PINNED}: {}",
            tail(&output.stderr)
        ));
    }
    // The launcher fetches the native runtime on its first run, into this HOME.
    let version = environment(Command::new(launcher(dir)).arg("--version"), dir)
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(INSTALL, version)
        .await
        .map_err(|_| "Executor's first download took too long".to_owned())?
        .map_err(|error| format!("Executor's launcher didn't run: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "Executor's launcher couldn't fetch its runtime: {}",
            tail(&output.stderr)
        ));
    }
    let printed = String::from_utf8_lossy(&output.stdout);
    let version = printed
        .lines()
        .rev()
        .find_map(|line| line.trim().strip_prefix("executor v"))
        .unwrap_or(PINNED)
        .to_owned();
    if binary(dir).is_none() && std::env::var_os("FTLL_EXECUTOR_BIN").is_none() {
        return Err(format!(
            "Executor installed, but its runtime isn't at {}",
            runtime(dir).display()
        ));
    }
    Ok(version)
}

fn tail(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let lines: Vec<&str> = text.lines().rev().take(4).collect();
    lines.into_iter().rev().collect::<Vec<_>>().join(" / ")
}

/// `command` set up to touch only `dir`: its own `HOME`, no update checks or analytics, and none
/// of the user's Executor variables.
fn environment<'a>(command: &'a mut Command, dir: &Path) -> &'a mut Command {
    for variable in CLEARED {
        command.env_remove(variable);
    }
    command
        .env("HOME", dir.join("home"))
        .env("EXECUTOR_NO_UPDATE_CHECK", "1")
        .env("DO_NOT_TRACK", "1")
        .env("EXECUTOR_DISABLE_ANALYTICS", "1")
}

/// The API key a managed Executor in `dir` was given, from its key file.
pub fn read_key(dir: &Path) -> Result<Credential, String> {
    let path = dir.join("data").join("keys.json");
    let text = std::fs::read_to_string(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    let keys: serde_json::Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    keys.get("apiKey")
        .and_then(|key| key.as_str())
        .filter(|key| !key.is_empty())
        .map(|key| Credential(key.to_owned()))
        .ok_or_else(|| format!("{} holds no API key", path.display()))
}

/// The server a previous run left, if its file names one: its URL and process.
fn left_running(dir: &Path) -> Option<(String, u32)> {
    let text = std::fs::read_to_string(dir.join("data").join("server.json")).ok()?;
    let server: serde_json::Value = serde_json::from_str(&text).ok()?;
    Some((
        server.get("url")?.as_str()?.to_owned(),
        u32::try_from(server.get("pid")?.as_u64()?).ok()?,
    ))
}

/// A running supervisor. [`Handle::stop`] stops Executor and waits for it.
pub struct Handle {
    stop: watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
}

impl Handle {
    pub async fn stop(self) {
        let _ = self.stop.send(true);
        let _ = self.task.await;
    }
}

/// Supervises a managed Executor from `binary` in `dir` on `port`, telling `executor` (under
/// `generation`) how it goes.
pub fn spawn(executor: Weak<Executor>, generation: u64, binary: PathBuf, dir: PathBuf, port: u16) -> Handle {
    let (stop, stopping) = watch::channel(false);
    let task = tokio::spawn(supervise(executor, generation, binary, dir, port, stopping));
    Handle { stop, task }
}

/// Sends `signal` to process `pid` (and, with `group`, to its process group).
fn signal(pid: u32, signal: &str, group: bool) {
    #[cfg(unix)]
    {
        let target = if group { format!("-{pid}") } else { pid.to_string() };
        let _ = std::process::Command::new("kill")
            .args([format!("-{signal}"), "--".into(), target])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(unix))]
    {
        let _ = (pid, signal, group);
    }
}

/// Stops the Executor in process `pid` when dropped, however the supervisor ends (a stop, or the
/// runtime shutting down with the commander).
struct Running {
    pid: Option<u32>,
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(pid) = self.pid.take() {
            signal(pid, "TERM", false);
        }
    }
}

fn tell(executor: &Weak<Executor>, generation: u64, update: Update) -> bool {
    match executor.upgrade() {
        Some(executor) => {
            executor.supervised(generation, update);
            true
        }
        None => false,
    }
}

async fn supervise(
    executor: Weak<Executor>,
    generation: u64,
    binary: PathBuf,
    dir: PathBuf,
    port: u16,
    mut stopping: watch::Receiver<bool>,
) {
    let http = reqwest::Client::new();
    let mut restarts = Retry::new(RESTART);
    loop {
        if *stopping.borrow() {
            return;
        }
        // One a crashed commander left running: adopt it while it answers.
        let key_dir = dir.clone();
        let key = tokio::task::spawn_blocking(move || read_key(&key_dir))
            .await
            .ok()
            .and_then(Result::ok);
        let left_dir = dir.clone();
        let left = tokio::task::spawn_blocking(move || left_running(&left_dir))
            .await
            .ok()
            .flatten();
        if let (Some(key), Some((url, pid))) = (&key, left)
            && let Some(version) = super::whoami(&http, &format!("{url}/mcp"), Some(key)).await.ok()
        {
            tracing::info!(%url, pid, "adopted the Executor a previous run left");
            let running = Running { pid: Some(pid) };
            if !tell(
                &executor,
                generation,
                Update::Running {
                    url: format!("{url}/mcp"),
                    credential: key.clone(),
                    version,
                },
            ) {
                return;
            }
            loop {
                tokio::select! {
                    _ = stopping.changed() => return,
                    () = tokio::time::sleep(CHECK) => {}
                }
                if super::whoami(&http, &format!("{url}/mcp"), Some(key))
                    .await
                    .is_err()
                {
                    break;
                }
            }
            // It stopped answering: stop what is left of it before starting a new one.
            drop(running);
            if !tell(
                &executor,
                generation,
                Update::Starting("the Executor that was running stopped answering".into()),
            ) {
                return;
            }
            continue;
        }

        let prepared = dir.clone();
        let started = match tokio::task::spawn_blocking(move || prepare(&prepared)).await {
            Ok(Ok(log)) => start(&binary, &dir, port, log),
            Ok(Err(error)) => Err(error),
            Err(error) => Err(error.to_string()),
        };
        let mut child = match started {
            Ok(child) => child,
            Err(error) => {
                if !tell(&executor, generation, Update::Failed(error)) {
                    return;
                }
                tokio::select! {
                    _ = stopping.changed() => return,
                    () = tokio::time::sleep(wait_after(&mut restarts, None)) => {}
                }
                continue;
            }
        };
        let mut running = Running { pid: child.id() };
        let url = format!("http://127.0.0.1:{port}/mcp");
        let ready = async {
            let deadline = tokio::time::Instant::now() + READY;
            while tokio::time::Instant::now() < deadline {
                tokio::time::sleep(Duration::from_millis(250)).await;
                let key_dir = dir.clone();
                let Ok(Ok(key)) = tokio::task::spawn_blocking(move || read_key(&key_dir)).await else {
                    continue;
                };
                if let Ok(version) = super::whoami(&http, &url, Some(&key)).await {
                    return Some((key, version));
                }
            }
            None
        };
        let outcome = tokio::select! {
            _ = stopping.changed() => None,
            exited = child.wait() => Some(Err(exited)),
            ready = ready => Some(Ok(ready)),
        };
        let mut ran = None;
        match outcome {
            None => {
                stop(&mut child, &mut running).await;
                return;
            }
            Some(Err(exited)) => {
                running.pid = None;
                let detail = match exited {
                    Ok(status) => format!(
                        "Executor exited as it started ({status}); see {}",
                        dir.join("executor.log").display()
                    ),
                    Err(error) => error.to_string(),
                };
                if !tell(&executor, generation, Update::Failed(detail)) {
                    return;
                }
            }
            Some(Ok(None)) => {
                stop(&mut child, &mut running).await;
                let detail = format!(
                    "Executor didn't answer within {} seconds; see {}",
                    READY.as_secs(),
                    dir.join("executor.log").display()
                );
                if !tell(&executor, generation, Update::Failed(detail)) {
                    return;
                }
            }
            Some(Ok(Some((credential, version)))) => {
                let up = tokio::time::Instant::now();
                tracing::info!(%url, %version, "Executor is running");
                if !tell(
                    &executor,
                    generation,
                    Update::Running {
                        url: url.clone(),
                        credential,
                        version,
                    },
                ) {
                    stop(&mut child, &mut running).await;
                    return;
                }
                tokio::select! {
                    _ = stopping.changed() => {
                        stop(&mut child, &mut running).await;
                        return;
                    }
                    exited = child.wait() => {
                        running.pid = None;
                        let detail = format!("Executor stopped ({}); starting it again", match exited {
                            Ok(status) => status.to_string(),
                            Err(error) => error.to_string(),
                        });
                        tracing::warn!("{detail}");
                        if !tell(&executor, generation, Update::Starting(detail)) {
                            return;
                        }
                        ran = Some(up.elapsed());
                    }
                }
            }
        }
        tokio::select! {
            _ = stopping.changed() => return,
            () = tokio::time::sleep(wait_after(&mut restarts, ran)) => {}
        }
    }
}

/// The wait before starting Executor again, after a start that failed (`ran` is `None`) or one
/// that ran for `ran` and stopped. Only one that stayed up [`STABLE`] starts the waits over, so an
/// Executor that dies as soon as it is up is started less and less often, never in a loop.
fn wait_after(restarts: &mut Retry, ran: Option<Duration>) -> Duration {
    if ran.is_some_and(|ran| ran >= STABLE) {
        restarts.reset();
    }
    restarts.next_wait()
}

/// Makes Executor's folders and opens its log, on the blocking pool.
fn prepare(dir: &Path) -> Result<std::fs::File, String> {
    for folder in ["home", "data"] {
        std::fs::create_dir_all(dir.join(folder)).map_err(|error| error.to_string())?;
    }
    let log_path = dir.join("executor.log");
    if std::fs::metadata(&log_path).is_ok_and(|metadata| metadata.len() > 16 * 1024 * 1024) {
        let _ = std::fs::remove_file(&log_path);
    }
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    // It prints one-use dashboard links: only this user reads it.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
        .open(&log_path)
        .map_err(|error| format!("{}: {error}", log_path.display()))
}

fn start(binary: &Path, dir: &Path, port: u16, log: std::fs::File) -> Result<tokio::process::Child, String> {
    let log_err = log.try_clone().map_err(|error| error.to_string())?;
    let mut command = Command::new(binary);
    environment(&mut command, dir)
        .arg("serve")
        .env("EXECUTOR_DATA_DIR", dir.join("data"))
        .env("EXECUTOR_PORT", port.to_string())
        .env("EXECUTOR_KEY_STORAGE", "file")
        .stdin(Stdio::null())
        .stdout(log)
        .stderr(log_err);
    // Its own group: a Ctrl-C meant for `ftll up` doesn't reach it, and the commander stops it.
    #[cfg(unix)]
    command.process_group(0);
    command
        .spawn()
        .map_err(|error| format!("{} didn't start: {error}", binary.display()))
}

async fn stop(child: &mut tokio::process::Child, running: &mut Running) {
    let Some(pid) = running.pid.take() else {
        return;
    };
    signal(pid, "TERM", false);
    if tokio::time::timeout(GRACE, child.wait()).await.is_err() {
        signal(pid, "KILL", true);
        let _ = child.wait().await;
    }
}

/// A free loopback port for a managed Executor, chosen once.
pub fn free_port() -> std::io::Result<u16> {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0))?;
    Ok(listener.local_addr()?.port())
}

#[cfg(test)]
mod restart_tests {
    use super::*;

    #[test]
    fn an_executor_that_dies_once_up_is_started_less_and_less_often() {
        let mut restarts = Retry::new(RESTART);
        let quick = Some(Duration::from_secs(2));
        let waits: Vec<u64> = (0..8)
            .map(|_| wait_after(&mut restarts, quick).as_secs())
            .collect();
        assert_eq!(
            waits,
            [1, 2, 4, 8, 16, 32, 60, 60],
            "a quick death after a good start waits, and longer each time"
        );
        assert_eq!(
            wait_after(&mut restarts, None),
            Duration::from_secs(60),
            "so does a failed start"
        );
        assert_eq!(
            wait_after(&mut restarts, Some(STABLE)),
            Duration::from_secs(1),
            "one that stayed up starts the waits over"
        );
    }
}
