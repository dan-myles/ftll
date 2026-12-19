//! Runs `opencode serve` on loopback with a password only this process knows, and makes sure it
//! never outlives the daemon.
//!
//! The server runs under a [`watchdog`](crate::watchdog) whose stdin is a pipe from this process.
//! Every way this process ends closes that pipe, SIGKILL included, and the watchdog then stops the
//! server's whole process group. A pidfile records the server as a second line of defence: a daemon
//! that starts and finds that very process still running stops its group first.
//!
//! D3: before a planned restart (an update) the daemon can [`Server::hold`] its server instead.
//! The watchdog keeps it for the next daemon, and a handoff file beside the pidfile (0600) says
//! how to reach it and what it was started with. The next daemon adopts it only if its own config
//! is the same; anything else stops it as before ([`handoff`]).

use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::time::Duration;

use ftll_backend::{BackendError, Result};
use ftll_retry::Backoff;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::Child;

use crate::http::{Client, Deadlines};
use crate::watchdog::{self, Launch, Spec};

/// How long `opencode serve` gets, from spawn, to answer `/api/info` as an OpenCode 2 server.
pub const READY_TIMEOUT: Duration = Duration::from_secs(30);
/// How long one readiness probe may take before the next one goes out.
const PROBE_TIMEOUT: Duration = Duration::from_secs(1);
/// How long a held server this daemon won't take gets to be gone, its grace included.
const PLANNED_GONE: Duration = Duration::from_secs(10);

/// How to start `opencode serve`.
#[derive(Clone)]
pub struct ServerConfig {
    /// The `opencode` binary. FTLL will pin and bundle its own build; `PATH` is the dev fallback.
    pub binary: PathBuf,
    /// Port to listen on, or `None` to pick a free one.
    pub port: Option<u16>,
    /// Where to record the running server's pid, so the next daemon can stop a survivor.
    pub pidfile: Option<PathBuf>,
    pub ready_timeout: Duration,
    pub deadlines: Deadlines,
    /// How to start the watchdog; `ftll --watchdog` unless a test says otherwise.
    pub watchdog: Launch,
    /// Extra environment for `opencode serve`, such as where it keeps its config and data.
    pub env: Vec<(std::ffi::OsString, std::ffi::OsString)>,
    /// Extra arguments, between `serve` and `--hostname 127.0.0.1 --port N`.
    pub extra_args: Vec<String>,
    /// The waits before restarting a server that died, growing while restarts keep failing or
    /// servers keep dying soon after starting.
    pub restart: Backoff,
}

// Loadouts: the environment may carry secrets, so debug output names its variables only.
impl std::fmt::Debug for ServerConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let env: Vec<_> = self.env.iter().map(|(key, _)| key).collect();
        f.debug_struct("ServerConfig")
            .field("binary", &self.binary)
            .field("port", &self.port)
            .field("pidfile", &self.pidfile)
            .field("ready_timeout", &self.ready_timeout)
            .field("deadlines", &self.deadlines)
            .field("watchdog", &self.watchdog)
            .field("env", &env)
            .field("extra_args", &self.extra_args)
            .finish()
    }
}

const RESTART: Backoff = Backoff {
    first: Duration::from_secs(1),
    max: Duration::from_secs(30),
};

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            binary: PathBuf::from("opencode"),
            port: None,
            pidfile: None,
            ready_timeout: READY_TIMEOUT,
            deadlines: Deadlines::default(),
            watchdog: Launch::default(),
            env: Vec::new(),
            extra_args: Vec::new(),
            restart: RESTART,
        }
    }
}

/// A running `opencode serve`, bound to loopback. Stopped when dropped.
pub struct Server {
    /// The watchdog, when this process started it. `None` once handed to a task that reaps it,
    /// and for a server adopted from an earlier daemon.
    child: Option<Child>,
    /// Held open for the watchdog; dropping it (or this process dying) stops the server. The
    /// watchdog's stdin, or for an adopted server the loopback connection to its watchdog.
    lifeline: Option<Box<dyn AsyncWrite + Send + Unpin>>,
    // D3
    /// The watchdog's answers: its stdout, or the read side of that connection, which ends when
    /// the watchdog does.
    answers: Option<Box<dyn AsyncBufRead + Send + Unpin>>,
    pid: Option<u32>,
    addr: SocketAddr,
    password: String,
    pidfile: Option<PathBuf>,
}

impl std::fmt::Debug for Server {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Server")
            .field("pid", &self.pid)
            .field("addr", &self.addr)
            .field("adopted", &self.child.is_none())
            .finish_non_exhaustive()
    }
}

/// 32 random bytes as hex. OpenCode 2 requires a password; FTLL makes one per process and keeps
/// it in memory only.
fn generate_password() -> std::io::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|error| std::io::Error::other(error.to_string()))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn free_port() -> std::io::Result<u16> {
    Ok(TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?.local_addr()?.port())
}

/// When a process started, as `ps` reports it. Fixed for the process's life (an exec doesn't change
/// it), so with the pid it names one process even after the pid is reused.
fn started(pid: &str) -> Option<String> {
    let listed = std::process::Command::new("ps")
        .args(["-p", pid, "-o", "lstart="])
        .output()
        .ok()?;
    let started = String::from_utf8_lossy(&listed.stdout).trim().to_owned();
    (!started.is_empty()).then_some(started)
}

fn command_line(pid: &str) -> Option<String> {
    let listed = std::process::Command::new("ps")
        .args(["-p", pid, "-o", "args="])
        .output()
        .ok()?;
    Some(String::from_utf8_lossy(&listed.stdout).trim().to_owned())
}

/// The server a daemon records in its pidfile.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Record {
    pid: u32,
    port: u16,
    started: String,
}

impl Record {
    fn of(pid: u32, port: u16) -> Option<Self> {
        Some(Self {
            pid,
            port,
            started: started(&pid.to_string())?,
        })
    }

    /// Whether `pid` is still that same process, still serving on that port.
    fn still_ours(&self) -> bool {
        let pid = self.pid.to_string();
        let same = started(&pid).is_some_and(|started| started == self.started);
        let serving = command_line(&pid)
            .is_some_and(|args| args.contains(" serve ") && args.ends_with(&format!("--port {}", self.port)));
        same && serving
    }
}

/// Stops a server a previous daemon recorded in `pidfile` and left running, with its process group.
/// It must still be that very process: same pid, same start time, still serving on the recorded
/// port. A record that is unreadable, from an older FTLL, or names anything else
/// (a reused pid) is left alone.
pub fn reap(pidfile: &Path) {
    let Ok(text) = std::fs::read_to_string(pidfile) else {
        return;
    };
    let _ = std::fs::remove_file(pidfile);
    let Ok(record) = serde_json::from_str::<Record>(&text) else {
        return;
    };
    if !record.still_ours() {
        return;
    }
    tracing::warn!(
        pid = record.pid,
        "stopping an opencode serve a previous satellite left running"
    );
    // The group id can't name another group while this one still has members, so a group that
    // stays non-empty from the TERM on is still the one verified above.
    watchdog::stop_group(record.pid, watchdog::GRACE);
}

/// A custom provider can name even a proxy or locale variable as its login.
/// Exclude these names from the inherited environment on every launch.
async fn server_command(
    config: &ServerConfig,
    spec: &Spec,
    password: &str,
) -> Result<tokio::process::Command> {
    let mut command = config.watchdog.command(spec)?;
    for (name, value) in &config.env {
        let document: serde_json::Value = if name == crate::config::CONFIG_FILE {
            serde_json::from_slice(&tokio::fs::read(value).await?)
        } else if name == crate::mcp::CONFIG_CONTENT {
            serde_json::from_slice(value.as_encoded_bytes())
        } else {
            continue;
        }
        .map_err(|_| BackendError::Other("can't read the managed OpenCode config".into()))?;
        let Some(providers) = document["providers"].as_object() else {
            continue;
        };
        let names = providers
            .values()
            .filter_map(|provider| provider["env"].as_array())
            .flatten()
            .filter_map(serde_json::Value::as_str);
        for key in names {
            if matches!(key, watchdog::SPEC_ENV | "OPENCODE_PASSWORD")
                || config.env.iter().any(|(name, _)| name == key)
            {
                return Err(BackendError::Other(
                    "a provider login conflicts with OpenCode's managed environment".into(),
                ));
            }
            command.env_remove(key);
        }
    }
    command
        .envs(config.env.iter().map(|(key, value)| (key, value)))
        .env("OPENCODE_PASSWORD", password);
    Ok(command)
}

impl Server {
    /// Starts the process and waits, at most [`ServerConfig::ready_timeout`] in all, until it
    /// answers as an OpenCode 2 server.
    pub async fn start(config: &ServerConfig) -> Result<(Self, Client)> {
        if let Some(pidfile) = &config.pidfile {
            reap(pidfile);
        }
        let port = match config.port {
            Some(port) => port,
            None => free_port()?,
        };
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let password = generate_password()?;
        // The port goes last: the pidfile check recognizes a survivor by `… serve … --port N`.
        let mut args = vec!["serve".to_owned()];
        args.extend(config.extra_args.iter().cloned());
        args.extend([
            "--hostname".to_owned(),
            "127.0.0.1".to_owned(),
            "--port".to_owned(),
            port.to_string(),
        ]);
        let spec = Spec {
            program: config.binary.clone(),
            args,
            grace_ms: u64::try_from(watchdog::GRACE.as_millis()).unwrap_or(u64::MAX),
        };
        let mut child = server_command(config, &spec, &password)
            .await?
            .spawn()
            .map_err(|error| {
                BackendError::Other(format!("could not start the opencode watchdog: {error}"))
            })?;
        let lifeline = child
            .stdin
            .take()
            .map(|stdin| Box::new(stdin) as Box<dyn AsyncWrite + Send + Unpin>);
        let mut answers = child
            .stdout
            .take()
            .map(|stdout| Box::new(BufReader::new(stdout)) as Box<dyn AsyncBufRead + Send + Unpin>);
        let mut pid = None;
        if let Some(answers) = answers.as_mut() {
            let mut line = String::new();
            while answers.read_line(&mut line).await? > 0 {
                if let Some((_, found)) = line.split_once(watchdog::PID_LINE) {
                    pid = found.trim().parse().ok();
                    break;
                }
                line.clear();
            }
        }
        let Some(pid) = pid else {
            return Err(BackendError::Other(format!(
                "the watchdog could not start {}",
                config.binary.display()
            )));
        };
        let pid = Some(pid);
        let mut server = Self {
            child: Some(child),
            lifeline,
            answers,
            pid,
            addr,
            password,
            pidfile: config.pidfile.clone(),
        };
        if let Some(pidfile) = &server.pidfile {
            match server.pid.and_then(|pid| Record::of(pid, port)) {
                Some(record) => std::fs::write(
                    pidfile,
                    serde_json::to_string(&record).map_err(std::io::Error::other)?,
                )?,
                None => {
                    tracing::warn!("could not record opencode serve's identity; a crash may leave it running")
                }
            }
        }
        tracing::debug!(pid = server.pid, %addr, "started opencode serve; waiting for it to answer");
        let client = Client::with_deadlines(server.base_url(), &server.password, config.deadlines);
        let ready = tokio::time::timeout(config.ready_timeout, server.wait_ready(&client)).await;
        let version = ready.map_err(|_| {
            BackendError::Other(format!(
                "opencode serve did not answer within {:.1}s",
                config.ready_timeout.as_secs_f32()
            ))
        })??;
        tracing::info!(%addr, %version, binary = %config.binary.display(), "opencode serve is ready");
        Ok((server, client))
    }

    /// Probes `/api/info` until the server answers. Each probe gets [`PROBE_TIMEOUT`], so one
    /// request a starting server accepted but never answered can't use up the whole wait.
    async fn wait_ready(&mut self, client: &Client) -> Result<String> {
        let mut probes = 0u32;
        loop {
            let child = self
                .child
                .as_mut()
                .ok_or_else(|| BackendError::Other("the watchdog is gone".into()))?;
            if let Some(status) = child.try_wait()? {
                return Err(BackendError::Other(format!(
                    "opencode serve exited early: {status}"
                )));
            }
            probes += 1;
            match tokio::time::timeout(PROBE_TIMEOUT, client.version()).await {
                Ok(Ok(version)) => return Ok(version),
                Ok(Err(error)) => tracing::debug!(probes, %error, "opencode serve isn't answering yet"),
                Err(_) => tracing::debug!(probes, "an opencode serve probe timed out"),
            }
            let delay_ms = if probes <= 3 { 33 } else { 100 };
            tokio::time::sleep(Duration::from_millis(delay_ms)).await;
        }
    }

    pub fn base_url(&self) -> String {
        format!("http://{}", self.addr)
    }

    /// Waits until the server has exited and everything it left in its process group is gone,
    /// however it ended, and says how it ended. Reaps the watchdog, so nothing lingers as a
    /// zombie. An adopted server's watchdog isn't this process's child: its connection ends.
    pub async fn wait(&mut self) -> std::io::Result<String> {
        if let Some(child) = self.child.as_mut() {
            return child.wait().await.map(|status| status.to_string());
        }
        let answers = self
            .answers
            .as_mut()
            .ok_or_else(|| std::io::Error::other("the watchdog is gone"))?;
        let mut rest = [0u8; 256];
        while answers.read(&mut rest).await? > 0 {}
        Ok("its watchdog ended".to_owned())
    }

    /// The `opencode serve` process itself (not its watchdog).
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    // Loadouts
    /// Stops the server and waits, up to `limit`, until it and its process group are gone.
    pub async fn stop(mut self, limit: Duration) {
        // D3: a hold taken earlier no longer stands.
        if let Some(lifeline) = self.lifeline.as_mut() {
            let _ = lifeline
                .write_all(format!("{}\n", watchdog::UNHOLD).as_bytes())
                .await;
            let _ = lifeline.flush().await;
        }
        if let Some(pidfile) = &self.pidfile {
            let _ = std::fs::remove_file(handoff::path(pidfile));
        }
        self.lifeline.take();
        let _ = tokio::time::timeout(limit, self.wait()).await;
    }

    // D3
    /// Asks the watchdog to keep this server for the next daemon, for up to `wait` after this
    /// process ends, and writes the handoff file saying how to reach it: `base` and `full` are
    /// the [`handoff::digest`]s of the config it runs, without and with its secrets.
    pub async fn hold(&mut self, wait: Duration, base: String, full: String) -> Result<()> {
        let pidfile = self
            .pidfile
            .clone()
            .ok_or_else(|| BackendError::Other("a server with no pidfile can't be handed on".into()))?;
        let port = self.addr.port();
        let record = match self.pid {
            Some(pid) => tokio::task::spawn_blocking(move || Record::of(pid, port))
                .await
                .ok()
                .flatten(),
            None => None,
        }
        .ok_or_else(|| BackendError::Other("can't tell which process opencode serve is".into()))?;
        let token = generate_password()?;
        let (lifeline, answers) = match (self.lifeline.as_mut(), self.answers.as_mut()) {
            (Some(lifeline), Some(answers)) => (lifeline, answers),
            _ => return Err(BackendError::Other("the watchdog is gone".into())),
        };
        let asked = format!("{} {} {token}\n", watchdog::HOLD, wait.as_secs());
        lifeline.write_all(asked.as_bytes()).await?;
        lifeline.flush().await?;
        let mut said = String::new();
        tokio::time::timeout(handoff::ANSWER_WAIT, answers.read_line(&mut said))
            .await
            .map_err(|_| BackendError::Other("the watchdog didn't answer the hold".into()))??;
        let watchdog = said
            .trim()
            .strip_prefix(watchdog::HELD)
            .and_then(|port| port.parse().ok())
            .ok_or_else(|| BackendError::Other(format!("the watchdog refused the hold: {said:?}")))?;
        let handoff = handoff::Handoff {
            version: handoff::VERSION,
            server: record,
            password: self.password.clone(),
            watchdog,
            token,
            base,
            full,
        };
        tokio::task::spawn_blocking(move || handoff.write(&handoff::path(&pidfile)))
            .await
            .map_err(std::io::Error::other)??;
        Ok(())
    }

    /// The server the handoff file beside `config`'s pidfile names, if an earlier daemon held it
    /// for this one and it runs `config` but for its secrets. Returns it, its client and the
    /// digest of the config it runs with its secrets. The file goes either way; a server it named
    /// and this one can't take stops when its watchdog's wait ends, or at the next start's reap.
    pub async fn adopt(config: &ServerConfig) -> Option<(Self, Client, String)> {
        let pidfile = config.pidfile.as_ref()?;
        let path = handoff::path(pidfile);
        let read = tokio::fs::read(&path).await.ok()?;
        let _ = tokio::fs::remove_file(&path).await;
        match Self::take(config, pidfile, &read).await {
            Ok(adopted) => {
                tracing::info!(
                    pid = adopted.0.pid,
                    "adopted the opencode serve the previous satellite held"
                );
                Some(adopted)
            }
            Err(why) => {
                tracing::info!(%why, "not adopting the held opencode serve; starting a new one");
                None
            }
        }
    }

    async fn take(config: &ServerConfig, pidfile: &Path, read: &[u8]) -> Result<(Self, Client, String)> {
        let handoff: handoff::Handoff =
            serde_json::from_slice(read).map_err(|_| BackendError::Other("unreadable handoff".into()))?;
        if handoff.version != handoff::VERSION {
            return Err(BackendError::Other("a handoff from another FTLL".into()));
        }
        if handoff::digest(config, false).await != handoff.base {
            return Err(BackendError::Other("its config changed".into()));
        }
        let record = handoff.server.clone();
        if !tokio::task::spawn_blocking(move || record.still_ours())
            .await
            .unwrap_or(false)
        {
            return Err(BackendError::Other("it is no longer running".into()));
        }
        let mut stream = tokio::time::timeout(
            handoff::ANSWER_WAIT,
            tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, handoff.watchdog)),
        )
        .await
        .map_err(|_| BackendError::Other("its watchdog didn't answer".into()))??;
        stream
            .write_all(format!("{}\n", handoff.token).as_bytes())
            .await?;
        let (read, write) = stream.into_split();
        let mut answers = BufReader::new(read);
        let mut said = String::new();
        tokio::time::timeout(handoff::ANSWER_WAIT, answers.read_line(&mut said))
            .await
            .map_err(|_| BackendError::Other("its watchdog didn't take the token".into()))??;
        if said.trim() != watchdog::ADOPTED {
            return Err(BackendError::Other("its watchdog didn't take the token".into()));
        }
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, handoff.server.port));
        let server = Self {
            child: None,
            lifeline: Some(Box::new(write)),
            answers: Some(Box::new(answers)),
            pid: Some(handoff.server.pid),
            addr,
            password: handoff.password,
            pidfile: Some(pidfile.to_owned()),
        };
        let client = Client::with_deadlines(server.base_url(), &server.password, config.deadlines);
        match tokio::time::timeout(handoff::ANSWER_WAIT, client.version()).await {
            Ok(Ok(_)) => Ok((server, client, handoff.full)),
            _ => {
                // Ending the connection makes its watchdog stop it; wait until it has.
                server.stop(PLANNED_GONE).await;
                Err(BackendError::Other("it didn't answer".into()))
            }
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        // Closing the lifeline makes the watchdog stop the server's group, then exit; reap it then.
        self.lifeline.take();
        if let (Some(mut child), Ok(runtime)) = (self.child.take(), tokio::runtime::Handle::try_current()) {
            runtime.spawn(async move {
                let _ = child.wait().await;
            });
        }
        if let Some(pidfile) = &self.pidfile {
            let _ = std::fs::remove_file(pidfile);
            // D3: a hold this process took no longer stands once it lets the server go.
            let _ = std::fs::remove_file(handoff::path(pidfile));
        }
    }
}

pub mod handoff;
