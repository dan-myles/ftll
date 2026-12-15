//! Executor on the commander: the one MCP server FTLL recommends. See `docs/COMMANDER.md` §2.7
//! and `ftll_protocol::executor`.
//!
//! - [`supervise`]: a managed Executor, the pinned release in the commander's own folder.
//! - [`proxy`]: the satellites' tunnel: each MCP request an agent harness sends its satellite's
//!   `executor` endpoint arrives here (`executor.mcp`) and goes to Executor with the commander's
//!   credential; a streamed answer goes back on a lane.
//! - [`apps`]: registering a catalog entry as an Executor app.
//! - [`store`]: the mode the user chose.
//!
//! The mode is `managed` unless the user chose otherwise: the commander runs Executor once it is
//! installed (`ftll mcp executor install`), and says how to install it until then. `attach` uses
//! an Executor already running; `cloud` is Executor Cloud, only ever by the user's choice. The
//! credential is held here only: the API key a managed Executor wrote in its own folder, or a
//! commander secret for the others.
//!
//! The built-in loadout [`BUILTIN`] holds the one `executor` MCP item every machine gets.

pub mod apps;
pub mod proxy;
pub mod store;
pub mod supervise;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ftll_protocol::config::{self, Item, Loadout, McpServer, Transport};
use ftll_protocol::executor::{self as protocol, CLOUD_URL, Command, Mode, PINNED, Reply, State, Status};
use ftll_protocol::{ErrorCode, Event, RequestId, RpcError};
use tokio::sync::watch;

use crate::Commander;
pub use store::EXECUTOR;

/// Under the commander's data folder.
pub const FOLDER: &str = "executor";
/// The built-in loadout holding the `executor` item.
pub const BUILTIN: &str = "executor";
/// How long a request waits for a managed Executor that is starting.
const STARTING_WAIT: Duration = Duration::from_secs(30);

fn internal(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

/// The built-in loadout: the one `executor` MCP server, reached through each satellite's tunnel.
pub fn builtin() -> Loadout {
    Loadout {
        description: "Executor, the one MCP server: the commander's Executor, reached through FTLL. \
                      Credentials stay on the commander and agents load tools on demand."
            .into(),
        items: vec![Item::Mcp(McpServer {
            name: protocol::SERVER.into(),
            transport: Transport::Executor,
            disabled: false,
            broker: Vec::new(),
        })],
        ..Loadout::new(BUILTIN)
    }
}

/// The credential that opens an Executor. Its debug output hides it.
#[derive(Clone, PartialEq, Eq)]
pub struct Credential(pub String);

impl std::fmt::Debug for Credential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Credential(…)")
    }
}

/// Where requests go: Executor's MCP endpoint and what opens it.
#[derive(Debug, Clone)]
pub struct Target {
    pub url: String,
    pub credential: Option<Credential>,
}

/// What the supervisor says.
pub enum Update {
    Starting(String),
    Running {
        url: String,
        credential: Credential,
        version: String,
    },
    Failed(String),
}

struct Live {
    mode: Mode,
    state: State,
    target: Option<Target>,
    version: Option<String>,
    detail: Option<String>,
    next: Option<String>,
    /// Bumped by every apply, so a stopped supervisor's late news is ignored.
    generation: u64,
    supervisor: Option<supervise::Handle>,
}

/// The commander's Executor.
pub struct Executor {
    dir: PathBuf,
    http: reqwest::Client,
    live: Mutex<Live>,
    changes: watch::Sender<u64>,
    /// One configure, install or start at a time.
    applying: tokio::sync::Mutex<()>,
}

/// Asks Executor's `whoami` whether `credential` opens the MCP endpoint `url`. Returns the
/// release it reports.
pub async fn whoami(
    http: &reqwest::Client,
    url: &str,
    credential: Option<&Credential>,
) -> Result<String, String> {
    let mut request = http
        .get(format!("{}/whoami", url.trim_end_matches('/')))
        .timeout(Duration::from_secs(5));
    if let Some(credential) = credential {
        request = request.bearer_auth(&credential.0);
    }
    let response = request
        .send()
        .await
        .map_err(|error| crate::catalog::client::describe(&error))?;
    let version = response
        .headers()
        .get("executor-build")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("unknown")
        .to_owned();
    match response.status().as_u16() {
        200 => Ok(version),
        401 | 403 => Err("Executor refused the credential".into()),
        status => Err(format!("Executor answered HTTP {status}")),
    }
}

impl Executor {
    /// For the commander whose data is in `commander_dir`.
    pub fn new(commander_dir: &Path) -> Self {
        Self {
            dir: commander_dir.join(FOLDER),
            http: reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(5))
                .build()
                .unwrap_or_default(),
            live: Mutex::new(Live {
                mode: Mode::Off,
                state: State::Off,
                target: None,
                version: None,
                detail: None,
                next: None,
                generation: 0,
                supervisor: None,
            }),
            changes: watch::channel(0).0,
            applying: tokio::sync::Mutex::new(()),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    fn live(&self) -> std::sync::MutexGuard<'_, Live> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn changed(&self) {
        self.changes.send_modify(|n| *n = n.wrapping_add(1));
    }

    pub fn status(&self) -> Status {
        let live = self.live();
        Status {
            mode: live.mode.clone(),
            state: live.state,
            url: live.target.as_ref().map(|target| target.url.clone()),
            version: live.version.clone(),
            pinned: PINNED.into(),
            detail: live.detail.clone(),
            next: live.next.clone(),
        }
    }

    /// The supervisor's news, for the apply that started it.
    pub(crate) fn supervised(&self, generation: u64, update: Update) {
        {
            let mut live = self.live();
            if live.generation != generation {
                return;
            }
            match update {
                Update::Starting(detail) => {
                    live.state = State::Starting;
                    live.detail = Some(detail);
                    live.target = None;
                }
                Update::Running {
                    url,
                    credential,
                    version,
                } => {
                    live.state = State::Running;
                    live.detail = None;
                    live.next = None;
                    if version != PINNED && version != "unknown" {
                        live.detail = Some(format!(
                            "Executor {version} is running; FTLL is tested with {PINNED}"
                        ));
                    }
                    live.version = Some(version);
                    live.target = Some(Target {
                        url,
                        credential: Some(credential),
                    });
                }
                Update::Failed(detail) => {
                    live.state = State::Unreachable;
                    live.detail = Some(detail);
                    live.target = None;
                }
            }
        }
        self.changed();
    }

    /// Where to send a request now. A managed Executor that is starting is waited for, briefly.
    pub async fn target(&self) -> Result<Target, String> {
        let mut changes = self.changes.subscribe();
        let deadline = tokio::time::Instant::now() + STARTING_WAIT;
        loop {
            {
                let live = self.live();
                if let Some(target) = &live.target
                    && !matches!(live.mode, Mode::Managed if live.state != State::Running)
                {
                    return Ok(target.clone());
                }
                if live.state != State::Starting {
                    return Err(not_ready(&live));
                }
            }
            if tokio::time::timeout_at(deadline, changes.changed())
                .await
                .is_err()
            {
                return Err("FTLL's commander is still starting Executor; try again in a moment.".into());
            }
        }
    }

    /// Takes the stored mode (`managed` when none was ever chosen) and starts on it.
    pub async fn start(commander: &Arc<Commander>) {
        let stored = commander
            .read(|core| store::settings(core.conn()))
            .await
            .map(|(mode, _)| mode);
        let mode = match stored {
            Ok(mode) => mode.unwrap_or(Mode::Managed),
            Err(error) => {
                tracing::warn!(%error, "couldn't read Executor's settings; leaving it off");
                Mode::Off
            }
        };
        let _applying = commander.executor().applying.lock().await;
        apply(commander, mode).await;
    }

    /// Stops a managed Executor, for a commander shutting down.
    pub async fn shutdown(&self) {
        let supervisor = self.live().supervisor.take();
        if let Some(supervisor) = supervisor {
            supervisor.stop().await;
        }
    }
}

fn not_ready(live: &Live) -> String {
    let mut message = match (&live.mode, live.state) {
        (Mode::Off, _) => "Executor isn't set up on FTLL's commander.".to_owned(),
        (_, State::NotInstalled) => "Executor isn't installed on FTLL's commander.".to_owned(),
        _ => "FTLL's commander can't reach Executor right now.".to_owned(),
    };
    if let Some(detail) = &live.detail {
        message.push(' ');
        message.push_str(detail);
        if !detail.ends_with('.') {
            message.push('.');
        }
    }
    if let Some(next) = &live.next {
        message.push_str(&format!(" To fix it, run `{next}`."));
    }
    message
}

/// Switches to `mode`: stops what ran before, then starts what this mode needs. The caller holds
/// `applying`.
async fn apply(commander: &Arc<Commander>, mode: Mode) {
    let executor = commander.executor();
    let previous = executor.live().supervisor.take();
    if let Some(previous) = previous {
        previous.stop().await;
    }
    let generation = {
        let mut live = executor.live();
        live.generation += 1;
        live.mode = mode.clone();
        live.target = None;
        live.version = None;
        live.detail = None;
        live.next = None;
        live.state = State::Starting;
        live.generation
    };
    let set = |state: State, detail: Option<String>, next: Option<&str>, target: Option<Target>| {
        let mut live = executor.live();
        if live.generation == generation {
            live.state = state;
            live.detail = detail;
            live.next = next.map(str::to_owned);
            live.target = target;
        }
        drop(live);
        executor.changed();
    };
    match mode {
        Mode::Off => set(State::Off, None, Some("ftll mcp executor use managed"), None),
        Mode::Managed => {
            let dir = executor.dir.clone();
            let Some(binary) = supervise::binary(&dir) else {
                set(
                    State::NotInstalled,
                    Some(format!("Executor {PINNED} isn't installed on this commander")),
                    Some("ftll mcp executor install"),
                    None,
                );
                return;
            };
            let port = match managed_port(commander).await {
                Ok(port) => port,
                Err(error) => {
                    set(State::Unreachable, Some(error), None, None);
                    return;
                }
            };
            let handle = supervise::spawn(
                Arc::downgrade(commander.executor_arc()),
                generation,
                binary,
                dir,
                port,
            );
            let stale = {
                let mut live = executor.live();
                if live.generation == generation {
                    live.supervisor = Some(handle);
                    None
                } else {
                    Some(handle)
                }
            };
            if let Some(handle) = stale {
                handle.stop().await;
            }
        }
        Mode::Attach { url, key } => {
            let credential = match key {
                Some(key) => match crate::catalog::secrets::reveal(commander, &key).await {
                    Ok(value) => Some(Credential(value)),
                    Err(error) => {
                        set(State::Unreachable, Some(error.message), None, None);
                        return;
                    }
                },
                None => None,
            };
            probe(commander, generation, url, credential).await;
        }
        Mode::Cloud { key } => match crate::catalog::secrets::reveal(commander, &key).await {
            Ok(value) => probe(commander, generation, CLOUD_URL.into(), Some(Credential(value))).await,
            Err(error) => set(State::Unreachable, Some(error.message), None, None),
        },
    }
}

/// Checks an Executor the commander doesn't run, and keeps it as the target either way: a
/// request that fails says why.
async fn probe(commander: &Arc<Commander>, generation: u64, url: String, credential: Option<Credential>) {
    let executor = commander.executor();
    let answered = whoami(&executor.http, &url, credential.as_ref()).await;
    {
        let mut live = executor.live();
        if live.generation != generation {
            return;
        }
        live.target = Some(Target { url, credential });
        match answered {
            Ok(version) => {
                live.state = State::Running;
                live.version = Some(version);
            }
            Err(error) => {
                live.state = State::Unreachable;
                live.detail = Some(error);
            }
        }
    }
    executor.changed();
}

/// The port a managed Executor keeps: chosen once, then stored.
async fn managed_port(commander: &Arc<Commander>) -> Result<u16, String> {
    commander
        .with(|inner| {
            let conn = inner.core.conn();
            if let (_, Some(port)) = store::settings(conn).map_err(|error| error.to_string())? {
                return Ok(port);
            }
            let port = supervise::free_port().map_err(|error| error.to_string())?;
            store::save_port(conn, port, ftll_store::now()).map_err(|error| error.to_string())?;
            Ok(port)
        })
        .await
}

/// Answers one `executor.*` command from a client.
pub async fn command(
    commander: &Arc<Commander>,
    _id: RequestId,
    command: Command,
) -> Result<ftll_protocol::Reply, RpcError> {
    let executor = commander.executor();
    match command {
        Command::Status => {}
        Command::Configure { mode } => {
            mode.validate()
                .map_err(|error| RpcError::new(ErrorCode::BadRequest, error))?;
            if let Mode::Attach { key: Some(key), .. } | Mode::Cloud { key } = &mode {
                // A typo fails now, not at the first agent's call.
                crate::catalog::secrets::reveal(commander, key).await?;
            }
            let _applying = executor.applying.lock().await;
            let saved = mode.clone();
            commander
                .with(move |inner| {
                    let stored = store::settings(inner.core.conn())?.0;
                    if stored.as_ref() == Some(&saved) {
                        return Ok(());
                    }
                    let event = Event::Executor(protocol::Event::Configured { mode: saved.clone() });
                    inner
                        .core
                        .write(vec![event], |tx| store::save_mode(tx, &saved, ftll_store::now()))
                        .map(|_| ())
                })
                .await
                .map_err(internal)?;
            apply(commander, mode).await;
        }
        Command::Install => {
            let _applying = executor.applying.lock().await;
            let version = supervise::install(&executor.dir)
                .await
                .map_err(|error| RpcError::new(ErrorCode::Internal, error))?;
            let event = Event::Executor(protocol::Event::Installed { version });
            commander
                .with(move |inner| inner.core.write(vec![event], |_| Ok(())).map(|_| ()))
                .await
                .map_err(internal)?;
            let mode = executor.live().mode.clone();
            apply(commander, mode).await;
        }
    }
    // A managed start gets a moment, so the answer says how it went.
    if matches!(executor.live().state, State::Starting) {
        let _ = executor.target().await;
    }
    Ok(ftll_protocol::Reply::Executor(Reply::Status {
        status: executor.status(),
    }))
}

/// Whether a loadout item is the built-in `executor` server.
pub fn is_executor(item: &Item) -> bool {
    matches!(item, Item::Mcp(server) if server.transport == Transport::Executor)
}

/// For `ftll doctor` and the CLI: the config reference of the built-in item.
pub fn reference() -> String {
    format!("{}:{}", config::Kind::Mcp, protocol::SERVER)
}
