//! OpenCode as an FTLL backend.
//!
//! The satellite owns one `opencode serve` process per machine (per account profile, later) and talks to
//! its HTTP API with HTTP Basic auth (user `opencode`, a password generated per process and passed
//! as `OPENCODE_PASSWORD`). OpenCode does the agent work: sessions, tools, providers and
//! credentials. FTLL never runs its own agent loop.
//!
//! - [`server`]: starts `opencode serve` under the [`watchdog`] and waits until it answers.
//! - [`http`]: the API calls FTLL makes; [`api`] is the part session tasks use, as a trait so a
//!   simulation can stand in for the server.
//! - `pump`: reads the event stream and hands each event to its session.
//! - [`session`]: one task per session, which owns all of that session's state; [`routes`]: which
//!   task each event goes to.
//! - [`sse`], [`mapper`], [`coalesce`]: decoding and mapping events into [`BackendEvent`]s.
//! - `shell_output`: running shell calls' output, read while they run.
//! - [`mcp`]: naming an MCP server of FTLL's in `opencode serve`'s start-up config.
//! - [`approvals`], [`requests`], [`instructions`]: what OpenCode is told about permissions, its
//!   requests and questions as items, the isolated config FTLL runs it with, and the project's
//!   instructions on the server that reads no project config.
//! - [`context`]: a project hub's context on a session, and the planner profile (`ftll-captain`).
//! - [`session_transfer`]: a session exported for another machine and imported here, or a fresh
//!   one with a handoff brief.
//! - [`config`]: loadouts: the config file FTLL writes for `opencode serve`, and restarting it
//!   with new secret values ([`OpenCode::restart`]).
//!
//! [`BackendEvent`]: ftll_backend::BackendEvent

pub mod api;
pub mod approvals;
pub mod coalesce;
pub mod composer;
pub mod config;
pub mod context;
// BYOK (K1)
pub mod credentials;
pub mod held;
pub mod http;
pub mod ids;
// Thread extras (U4)
pub mod image_size;
pub mod instructions;
pub mod mapper;
pub mod mcp;
// Settings and providers
pub mod providers;
mod pump;
pub mod requests;
pub mod routes;
pub mod server;
pub mod session;
// Thread transfer (H9)
pub mod session_transfer;
mod shell_output;
pub mod sse;
pub mod watchdog;

pub use server::{Server, ServerConfig};

use std::sync::Arc;
use std::time::Duration;

use ftll_retry::Retry;

use api::Api;
use ftll_backend::{
    Backend, BackendError, Capabilities, EventSink, ForkPoint, Forked, MessageRef, Models, Prompt, Result,
    SessionConfig, SessionId, StartSession,
};
use ftll_protocol::{Answers, ApprovalDecision, ApprovalId, RunId, SlashCommand};
use session::{Input, Options, Shared, Work};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

const ID: &str = "opencode";
/// A server that ran this long before exiting counts as having worked: the next restart is quick.
const STABLE: Duration = Duration::from_secs(60);
/// How long a planned restart waits for the old server to be gone.
const PLANNED_STOP: Duration = Duration::from_secs(10);

// Loadouts
/// A change to the start-up config, and who waits for the restarted server.
type Restart = (
    Box<dyn FnOnce(&mut ServerConfig) + Send>,
    oneshot::Sender<Result<()>>,
);

/// The OpenCode [`Backend`]. Dropping it stops the event streams and the servers.
///
/// Approvals: projects run on one `opencode serve` that reads their own config. A project the user
/// chose to run without its config gets its sessions on a second server that reads none, started
/// when first needed; there FTLL gives sessions the project's instructions itself
/// ([`instructions`]). Its session ids carry [`RESTRICTED`] outside this crate.
pub struct OpenCode {
    native: Instance,
    restricted: Option<Restricted>,
}

/// Marks a session on the server that reads no project config.
pub const RESTRICTED: &str = "restricted:";

struct Restricted {
    /// Serialize startup with account changes. A failed or cancelled update
    /// must reconcile before the next request can use an old selection.
    keys_pending: tokio::sync::Mutex<bool>,
    /// Loadouts: changed by a restart, so a server started later takes the change too.
    config: std::sync::Mutex<ServerConfig>,
    events: EventSink,
    instance: tokio::sync::OnceCell<Instance>,
    /// Recovery: its sessions the satellite keeps, by their id on it, told to it once it starts.
    known: std::sync::Mutex<Vec<session::Known>>,
}

/// One `opencode serve` (or what stands in for it) and the tasks driving it.
struct Instance {
    shared: Arc<Shared>,
    tasks: Vec<JoinHandle<()>>,
    // Loadouts
    /// Planned restarts for its supervisor; `None` for a server something else runs.
    restarts: Option<tokio::sync::mpsc::UnboundedSender<Restart>>,
    // S4
    /// This process started its server, which dies with it: whatever ran on it before (under a
    /// daemon that died) died by the time this one started.
    own: bool,
}

impl Instance {
    async fn start(config: &ServerConfig, events: EventSink) -> Result<Self> {
        let (server, client) = Server::start(config).await?;
        let mut instance = Self::attach(client, events).await?;
        let (restarts, planned) = tokio::sync::mpsc::unbounded_channel();
        let supervise = supervise(server, config.clone(), instance.shared.clone(), planned);
        instance.tasks.push(tokio::spawn(supervise));
        instance.restarts = Some(restarts);
        instance.own = true;
        Ok(instance)
    }

    // Loadouts
    /// Restarts this server with its start-up config changed by `change`.
    async fn restart(&self, change: Box<dyn FnOnce(&mut ServerConfig) + Send>) -> Result<()> {
        let restarts = self.restarts.as_ref().ok_or_else(|| {
            BackendError::Other("FTLL doesn't run this OpenCode, so it can't restart it".into())
        })?;
        let (done, answer) = oneshot::channel();
        restarts
            .send((change, done))
            .map_err(|_| BackendError::NotRunning("opencode"))?;
        answer
            .await
            .unwrap_or_else(|_| Err(BackendError::Other("the OpenCode supervisor stopped".into())))
    }

    /// Composer: creates a session on this server with `config`: through OpenCode's own client
    /// (model, variant and mode at once), or the API when there is no server of its own.
    async fn create_session(&self, directory: &str, config: &SessionConfig) -> Result<SessionId> {
        match self.shared.client() {
            Some(client) => client.create_session(directory, config).await,
            None => {
                self.shared
                    .api()
                    .create_session(directory.to_owned(), config.model.clone())
                    .await
            }
        }
    }

    /// The API client for the server running now, or an error saying none is.
    fn running(&self) -> Result<http::Client> {
        self.shared.client().ok_or(BackendError::NotRunning("opencode"))
    }

    async fn attach(client: http::Client, events: EventSink) -> Result<Self> {
        let shared = Arc::new(Shared::new(client, events));
        let pump = tokio::spawn(pump::run(shared.clone()));
        let instance = Self {
            shared,
            tasks: vec![pump],
            restarts: None,
            own: false,
        };
        let limit = instance.shared.wait_limit();
        let mut connected = instance.shared.connected.subscribe();
        match tokio::time::timeout(limit, connected.wait_for(|live| *live)).await {
            Ok(Ok(_)) => Ok(instance),
            _ => Err(BackendError::Other(
                "the opencode event stream is not connected".into(),
            )),
        }
    }

    /// Asks `session`'s task and waits for its answer.
    async fn ask(
        &self,
        session: &SessionId,
        input: impl FnOnce(oneshot::Sender<Result<()>>) -> Input,
    ) -> Result<()> {
        let (done, answer) = oneshot::channel();
        // A full inbox makes the caller wait: backpressure, not loss.
        let _ = self.shared.session(session).send(input(done)).await;
        answer
            .await
            .unwrap_or_else(|_| Err(BackendError::Other("the session's task stopped".into())))
    }

    /// The session under thread session `root` that asked `request`: known to `root`'s task when
    /// the request showed live, else found by reading the tree.
    async fn asker(&self, root: &SessionId, request: &ApprovalId, kind: &'static str) -> Result<SessionId> {
        let (reply, known) = oneshot::channel();
        let input = Input::Asker {
            request: request.clone(),
            reply,
        };
        if self.shared.session(root).send(input).await.is_ok()
            && let Ok(Some(asker)) = known.await
        {
            return Ok(asker);
        }
        // A subagent's ask the stream reader saw, though the task no longer holds it.
        if let Some(asker) = self.shared.asked_in(request) {
            return Ok(asker);
        }
        self.shared
            .api()
            .find_asker(root.clone(), kind, request.clone())
            .await
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        // The supervisor owns the server; aborting it drops the server, which stops it.
        for task in &self.tasks {
            task.abort();
        }
    }
}

impl OpenCode {
    /// Starts `opencode serve` and streams its events into `events`. Returns once the event stream
    /// is live. If the server exits later, the runs it was executing fail with an error item and a
    /// new server starts with backoff.
    pub async fn start(config: &ServerConfig, events: EventSink) -> Result<Self> {
        Ok(Self {
            native: Instance::start(config, events).await?,
            restricted: None,
        })
    }

    /// As [`OpenCode::start`], and sessions started without project config run on a server
    /// started with `restricted` when first needed.
    pub async fn start_with_restricted(
        config: &ServerConfig,
        restricted: ServerConfig,
        events: EventSink,
    ) -> Result<Self> {
        let native = Instance::start(config, events.clone()).await?;
        Ok(Self {
            native,
            restricted: Some(Restricted {
                keys_pending: tokio::sync::Mutex::default(),
                config: std::sync::Mutex::new(restricted),
                events,
                instance: tokio::sync::OnceCell::new(),
                known: std::sync::Mutex::default(),
            }),
        })
    }

    /// Drives an OpenCode server something else runs. Returns once the event stream is live.
    pub async fn attach(client: http::Client, events: EventSink) -> Result<Self> {
        Ok(Self {
            native: Instance::attach(client, events).await?,
            restricted: None,
        })
    }

    /// Session tasks over `api` with no stream reader or server of their own: the caller drives the
    /// stream and the server through the returned [`Shared`]. For simulations and tests.
    pub fn with_api(api: Arc<dyn Api>, events: EventSink, options: Options) -> (Self, Arc<Shared>) {
        let shared = Arc::new(Shared::with_api(api, events, options));
        let backend = Self {
            native: Instance {
                shared: shared.clone(),
                tasks: Vec::new(),
                restarts: None,
                // As `ftll up`'s: the server dies with the daemon.
                own: true,
            },
            restricted: None,
        };
        (backend, shared)
    }

    /// Sessions the daemon keeps (from earlier runs, say): kept up to date after a gap, though no
    /// event has come for them yet.
    ///
    /// Recovery: each is kept by the server it lives on. One run without its project's config
    /// (`restricted:`) is known, by its id there, to that server, once it runs.
    ///
    /// S4: each with the mark its last [`BackendEventKind::Checkpoint`] gave, if the daemon kept
    /// one: where its read-back picks up, so work done while no daemon listened is told.
    ///
    /// [`BackendEventKind::Checkpoint`]: ftll_backend::BackendEventKind::Checkpoint
    pub fn know(&self, sessions: impl IntoIterator<Item = session::Known>) {
        let (restricted, native): (Vec<session::Known>, Vec<session::Known>) = sessions
            .into_iter()
            .partition(|(session, _)| session.0.starts_with(RESTRICTED));
        self.native.shared.know(native, self.native.own);
        let Some(owner) = &self.restricted else {
            if !restricted.is_empty() {
                tracing::warn!(
                    count = restricted.len(),
                    "sessions run without project config, but no server for them"
                );
            }
            return;
        };
        let ids = restricted.into_iter().filter_map(|(session, mark)| {
            session
                .0
                .strip_prefix(RESTRICTED)
                .map(|id| (SessionId(id.to_owned()), mark))
        });
        match owner.instance.get() {
            Some(instance) => instance.shared.know(ids, instance.own),
            None => owner
                .known
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .extend(ids),
        }
    }

    /// Keeps `session`'s task (and what it knows) alive while the guard lives: for work outside
    /// it that still needs it, such as an unfinished child or an open card. See [`Shared::oblige`].
    pub fn oblige(&self, session: &SessionId) -> session::Obligation {
        if let Some(id) = session.0.strip_prefix(RESTRICTED)
            && let Some(instance) = self.restricted.as_ref().and_then(|r| r.instance.get())
        {
            return instance.shared.oblige(&SessionId(id.to_owned()));
        }
        self.native.shared.oblige(session)
    }

    /// The API client for the native server running now, for checks against OpenCode's own state;
    /// none for a backend made [`OpenCode::with_api`].
    // Settings and providers
    /// The native server owns account selection and sign-in.
    fn provider_client(&self) -> Result<http::Client> {
        self.client()
            .ok_or_else(|| BackendError::Other("no opencode serve to ask".into()))
    }

    pub fn client(&self) -> Option<http::Client> {
        self.native.shared.client()
    }

    /// The client for the server `session` lives on, and its id there: for checks against it.
    pub async fn client_for(&self, session: &SessionId) -> Result<(http::Client, SessionId)> {
        let (instance, session) = self.route(session).await?;
        let client = instance
            .shared
            .client()
            .ok_or_else(|| BackendError::Other("no server of its own".into()))?;
        Ok((client, session))
    }

    /// The server that reads no project config, started now if it isn't running.
    async fn restricted(&self) -> Result<&Instance> {
        let restricted = self.restricted.as_ref().ok_or(BackendError::Unsupported {
            backend: ID,
            feature: "running a project without its own config",
        })?;
        let mut pending = restricted.keys_pending.lock().await;
        if *pending && restricted.instance.get().is_some() {
            self.sync_restricted(restricted, false).await?;
        }
        let instance = self.start_restricted(restricted).await?;
        *pending = false;
        Ok(instance)
    }

    async fn start_restricted<'a>(&self, restricted: &'a Restricted) -> Result<&'a Instance> {
        restricted
            .instance
            .get_or_try_init(|| async {
                let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<ftll_backend::BackendEvent>();
                let config = restricted
                    .config
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone();
                let mut instance = Instance::start(&config, tx).await?;
                credentials::sync_keys(&self.provider_client()?, &instance.running()?).await?;
                instance.shared.instructions.enable();
                // Recovery: the satellite's sessions on it, known before it started.
                let own = instance.own;
                instance.shared.know(
                    std::mem::take(
                        &mut *restricted
                            .known
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner),
                    ),
                    own,
                );
                let events = restricted.events.clone();
                instance.tasks.push(tokio::spawn(async move {
                    while let Some(mut event) = rx.recv().await {
                        event.session = SessionId(format!("{RESTRICTED}{}", event.session));
                        if events.send(event).is_err() {
                            return;
                        }
                    }
                }));
                Ok(instance)
            })
            .await
    }

    /// A previous process may have used the restricted database. Reconcile
    /// it on removal even if this process hasn't opened a restricted thread.
    async fn sync_restricted(&self, restricted: &Restricted, removal: bool) -> Result<()> {
        if let Some(instance) = restricted.instance.get() {
            credentials::sync_keys(&self.provider_client()?, &instance.running()?).await?;
        } else if removal {
            let db = restricted
                .config
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .env
                .iter()
                .rev()
                .find(|(k, _)| k == "OPENCODE_DB")
                .map(|(_, v)| std::path::PathBuf::from(v));
            if let Some(db) = db
                && tokio::fs::try_exists(db)
                    .await
                    .map_err(|e| BackendError::Other(e.to_string()))?
            {
                self.start_restricted(restricted).await?;
            }
        }
        Ok(())
    }

    // Loadouts
    /// Restarts `opencode serve` with its start-up config changed by `change` (new secret
    /// values), and returns once the new server answers and its events flow: the native server,
    /// and the one for projects run without their config if it is running (else it starts with
    /// the change when first needed). The caller makes sure no run is going: runs a server was
    /// executing fail as after a crash.
    pub async fn restart(
        &self,
        change: impl Fn(&mut ServerConfig) + Send + Sync + Clone + 'static,
    ) -> Result<()> {
        // A start of the restricted server under way has taken its config already: wait for it,
        // then restart what it started, or change what the next start takes.
        let _starting = match &self.restricted {
            Some(restricted) => Some(restricted.keys_pending.lock().await),
            None => None,
        };
        if let Some(restricted) = &self.restricted {
            change(
                &mut restricted
                    .config
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner),
            );
        }
        let native = change.clone();
        self.native
            .restart(Box::new(move |config| native(config)))
            .await?;
        if let Some(instance) = self.restricted.as_ref().and_then(|r| r.instance.get()) {
            instance.restart(Box::new(move |config| change(config))).await?;
        }
        Ok(())
    }

    /// The server `session` lives on, and its id there.
    async fn route(&self, session: &SessionId) -> Result<(&Instance, SessionId)> {
        match session.0.strip_prefix(RESTRICTED) {
            Some(id) => Ok((self.restricted().await?, SessionId(id.to_owned()))),
            None => Ok((&self.native, session.clone())),
        }
    }
}

/// Waits on the server for as long as the backend lives. When it is gone (and everything in its
/// process group with it), the runs it was executing fail and a new server starts, with backoff
/// that grows while servers keep dying soon after starting.
async fn supervise(
    mut server: Server,
    mut config: ServerConfig,
    shared: Arc<Shared>,
    mut planned: tokio::sync::mpsc::UnboundedReceiver<Restart>,
) {
    let mut restarts = Retry::new(config.restart);
    let mut started = tokio::time::Instant::now();
    let mut open = true;
    loop {
        // Loadouts: a planned restart, with new start-up config, while idle.
        let exited = tokio::select! {
            exited = server.wait() => exited,
            // Recovery: an interrupt's answer was lost on this server, and nothing else runs on
            // it: replacing it settles the interrupt, so the session's prompts can go out.
            () = shared.retirement_due() => {
                tracing::warn!("restarting opencode serve to settle a Stop it never answered");
                shared.server_down("OpenCode restarted to settle a Stop it never answered.").await;
                server.stop(PLANNED_STOP).await;
                server = start_until_up(&config, &shared, &mut restarts, Wait::AfterFailure).await;
                started = tokio::time::Instant::now();
                continue;
            }
            restart = planned.recv(), if open => {
                let Some((change, done)) = restart else {
                    open = false;
                    continue;
                };
                change(&mut config);
                tracing::info!("restarting opencode serve to take new config");
                shared.server_down("OpenCode restarted to take new config.").await;
                server.stop(PLANNED_STOP).await;
                let outcome = Server::start(&config).await;
                server = match outcome {
                    Ok((next, client)) => {
                        shared.server_up(Arc::new(client.clone()), Some(client)).await;
                        let _ = done.send(Ok(()));
                        tracing::info!("opencode serve restarted with new config");
                        next
                    }
                    Err(error) => {
                        tracing::error!(%error, "opencode serve didn't start with the new config; retrying");
                        let _ = done.send(Err(error));
                        start_until_up(&config, &shared, &mut restarts, Wait::First).await
                    }
                };
                started = tokio::time::Instant::now();
                continue;
            }
        };
        let status = match exited {
            Ok(status) => status.to_string(),
            Err(error) => error.to_string(),
        };
        let message = format!("OpenCode stopped unexpectedly ({status}); FTLL is restarting it.");
        tracing::error!(%status, "opencode serve exited; restarting it");
        shared.server_down(&message).await;
        drop(server);
        if started.elapsed() >= STABLE {
            restarts.reset();
        }
        server = start_until_up(&config, &shared, &mut restarts, Wait::First).await;
        started = tokio::time::Instant::now();
        tracing::info!("opencode serve restarted");
    }
}

/// Whether [`start_until_up`] waits before its first try or only after a failed one.
#[derive(Clone, Copy)]
enum Wait {
    First,
    AfterFailure,
}

/// Starts a server with `config` until one comes up and tells the sessions it is up. The waits
/// carry over to the next outage until a server stays up.
async fn start_until_up(
    config: &ServerConfig,
    shared: &Arc<Shared>,
    restarts: &mut Retry,
    wait: Wait,
) -> Server {
    let mut waits = matches!(wait, Wait::First);
    loop {
        if waits {
            tokio::time::sleep(restarts.next_wait()).await;
        }
        waits = true;
        match Server::start(config).await {
            Ok((server, client)) => {
                tracing::debug!(base = client.base(), "switching to the restarted server");
                shared.server_up(Arc::new(client.clone()), Some(client)).await;
                return server;
            }
            Err(error) => tracing::error!(%error, "could not restart opencode serve"),
        }
    }
}

/// What OpenCode can do, whether or not its server runs yet.
pub const CAPABILITIES: Capabilities = Capabilities {
    interrupt: true,
    permissions: true,
    multiple_accounts: true,
    custom_mcp_tools: true,
    generate_title: true,
    fork: true,
    generate_text: true,
    candidate_turns: true,
    session_context: true,
    // Settings and providers
    providers: true,
    // Composer
    steer: true,
    compact: true,
    rewind: true,
    slash_commands: true,
    persistent_goals: true,
    // `$` skills (U6)
    skills: true,
    // Usage limits (U6)
    usage_limits: true,
    // BYOK (K1)
    credentials: true,
    thread_login: Some(ftll_backend::LoginMethod::Proxy),
    // Thread transfer (H9)
    session_transfer: true,
};

impl Backend for OpenCode {
    fn id(&self) -> &'static str {
        ID
    }

    // Fleet UI
    async fn version(&self) -> Result<String> {
        let client = self
            .client()
            .ok_or_else(|| BackendError::Other("no opencode serve to ask".into()))?;
        client.version().await
    }

    fn capabilities(&self) -> Capabilities {
        CAPABILITIES
    }

    // Settings and providers
    async fn providers(&self) -> Result<ftll_backend::Providers> {
        providers::list(&self.provider_client()?).await
    }

    async fn sign_in(&self, step: ftll_backend::SignInStep) -> Result<ftll_backend::SignInOutcome> {
        providers::sign_in(&self.provider_client()?, step).await
    }

    async fn account(
        &self,
        provider: &str,
        account: &str,
        action: ftll_protocol::provider::AccountAction,
    ) -> Result<()> {
        let Some(r) = &self.restricted else {
            return providers::account(&self.provider_client()?, provider, account, action).await;
        };
        let mut pending = r.keys_pending.lock().await;
        *pending = true;
        let removal = action == ftll_protocol::provider::AccountAction::SignOut;
        providers::account(&self.provider_client()?, provider, account, action).await?;
        self.sync_restricted(r, removal).await?;
        *pending = false;
        Ok(())
    }

    // BYOK (K1)
    async fn credentials(&self, op: ftll_backend::CredentialOp) -> Result<ftll_backend::CredentialAnswer> {
        use ftll_backend::CredentialOp;
        let Some(r) = &self.restricted else {
            return credentials::run(&self.provider_client()?, op).await;
        };
        let removal = matches!(op, CredentialOp::Delete { .. });
        if !removal && !matches!(op, CredentialOp::Activate { .. } | CredentialOp::Create { .. }) {
            return credentials::run(&self.provider_client()?, op).await;
        }
        let mut pending = r.keys_pending.lock().await;
        *pending = true;
        let result = credentials::run(&self.provider_client()?, op).await?;
        self.sync_restricted(r, removal).await?;
        *pending = false;
        Ok(result)
    }

    async fn start_session(&self, request: StartSession) -> Result<SessionId> {
        if request.project_config {
            return self
                .native
                .create_session(&request.directory, &request.config)
                .await;
        }
        let instance = self.restricted().await?;
        let directory = request.directory.clone();
        let session = instance
            .create_session(&request.directory, &request.config)
            .await?;
        // Approvals: the project's own instructions, which this server doesn't read. A failure here
        // is tried again before the first prompt, which fails if it still can't be done.
        if let Err(error) = instructions::attach(&instance.shared, &session, &directory).await {
            tracing::warn!(%session, %error, "could not attach the project's instructions yet");
        }
        Ok(SessionId(format!("{RESTRICTED}{session}")))
    }

    /// Sends `prompt` once the event stream is live, as run `run`: starting it, or into it when
    /// the prompt steers. A Stop while it waits cancels it: it never goes out and the run ends
    /// interrupted.
    async fn send(
        &self,
        session: &SessionId,
        run: &RunId,
        message: &MessageRef,
        prompt: Prompt,
    ) -> Result<()> {
        let (instance, session) = self.route(session).await?;
        let work = Work::Prompt {
            id: message.0.clone(),
            prompt,
        };
        let run = run.clone();
        instance
            .ask(&session, |done| Input::Send { run, work, done })
            .await
    }

    fn new_message_ref(&self) -> MessageRef {
        MessageRef(ids::ascending_id("msg"))
    }

    /// Stops `run` if it is the one going; a Stop for an ended or other run does nothing.
    /// Approvals: one that reaches the thread's work stops its subagents too, and fails naming how
    /// many it couldn't (see [`session::Input::Stop`]).
    async fn interrupt(&self, session: &SessionId, run: &RunId) -> Result<()> {
        let (instance, session) = self.route(session).await?;
        let run = run.clone();
        instance.ask(&session, |done| Input::Stop { run, done }).await
    }

    async fn answer_approval(
        &self,
        session: &SessionId,
        approval: &ApprovalId,
        decision: ApprovalDecision,
    ) -> Result<()> {
        let (instance, session) = self.route(session).await?;
        let asker = instance.asker(&session, approval, "permission").await?;
        // "Always allow" is a grant FTLL keeps: OpenCode lets this one request through, and never
        // saves a rule of its own.
        let decision = match decision {
            ApprovalDecision::Always => ApprovalDecision::Once,
            decision => decision,
        };
        instance
            .shared
            .api()
            .reply_permission_at(asker, approval.clone(), decision)
            .await
    }

    async fn answer_question(
        &self,
        session: &SessionId,
        request: &ApprovalId,
        answers: Option<Answers>,
    ) -> Result<()> {
        let (instance, session) = self.route(session).await?;
        let asker = instance.asker(&session, request, "form").await?;
        instance
            .shared
            .api()
            .answer_form_at(asker, request.clone(), answers)
            .await
    }

    async fn prepare_session(&self, session: &SessionId) -> Result<()> {
        let (instance, session) = self.route(session).await?;
        let api = instance.shared.api();
        api.prepare_session(session.clone()).await?;
        // Approvals: on the server without project config, the session's instructions follow its
        // folder; they are attached before each prompt goes out.
        if instance.shared.instructions.enabled()
            && let Some(directory) = api.session_directory(session.clone()).await?
        {
            instance.shared.instructions.track(&session, &directory);
        }
        Ok(())
    }

    // Composer

    async fn models(&self, directory: &str) -> Result<Models> {
        self.native.running()?.models(directory).await
    }

    async fn configure(&self, session: &SessionId, config: ftll_backend::SessionUpdate) -> Result<()> {
        let (instance, session) = self.route(session).await?;
        let client = instance.running()?;
        match config {
            ftll_backend::SessionUpdate::Model(model) => client.configure(&session, &model).await,
            ftll_backend::SessionUpdate::Login { config, pin, replay } => {
                client
                    .verify_login(&session, &config, pin.is_some(), replay)
                    .await
            }
            ftll_backend::SessionUpdate::Worktree { directory, automated } => {
                client.move_session(&session, &directory, automated).await?;
                if instance.shared.instructions.enabled() {
                    instance.shared.instructions.track(&session, &directory);
                }
                Ok(())
            }
        }
    }

    async fn commands(&self, directory: &str) -> Result<Vec<SlashCommand>> {
        self.native.running()?.commands(directory).await
    }

    // Usage limits (U6)
    async fn usage_limits(&self, directory: &str) -> Result<Option<ftll_protocol::composer::UsageLimits>> {
        self.native.running()?.usage_limits(directory).await
    }

    async fn run_command(&self, session: &SessionId, run: &RunId, name: &str, arguments: &str) -> Result<()> {
        let (instance, session) = self.route(session).await?;
        // N2: status and controls have no agent turn or stream completion of their own.
        if name == "goal"
            && let Some(action) = composer::goal_control(arguments)
        {
            let message = instance.running()?.goal_control(&session, action).await?;
            return instance.shared.finish_goal_control(session, run.clone(), message);
        }
        let work = Work::Command {
            name: name.to_owned(),
            arguments: arguments.to_owned(),
        };
        let run = run.clone();
        instance
            .ask(&session, |done| Input::Send { run, work, done })
            .await
    }

    async fn compact(&self, session: &SessionId, run: &RunId) -> Result<()> {
        let (instance, session) = self.route(session).await?;
        let run = run.clone();
        instance
            .ask(&session, |done| Input::Send {
                run,
                work: Work::Compact,
                done,
            })
            .await
    }

    async fn withdraw(&self, session: &SessionId, message: &MessageRef) -> Result<()> {
        let (instance, session) = self.route(session).await?;
        let id = message.0.clone();
        instance.ask(&session, |done| Input::Withdraw { id, done }).await
    }

    async fn rewind(&self, session: &SessionId, message: &MessageRef) -> Result<()> {
        let (instance, session) = self.route(session).await?;
        instance.running()?.rewind(&session, message).await
    }

    // Sidebar & thread management

    async fn delete_session(&self, session: &SessionId) -> Result<()> {
        let (instance, session) = self.route(session).await?;
        instance.running()?.delete_session(&session).await
    }

    fn forget_session(&self, session: &SessionId) {
        match session.0.strip_prefix(RESTRICTED) {
            Some(id) => {
                let Some(restricted) = &self.restricted else {
                    return;
                };
                let id = SessionId(id.to_owned());
                restricted
                    .known
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .retain(|(known, _)| *known != id);
                if let Some(instance) = restricted.instance.get() {
                    instance.shared.forget(&id);
                }
            }
            None => self.native.shared.forget(session),
        }
    }

    async fn fork_session(&self, session: &SessionId, at: ForkPoint) -> Result<Forked> {
        let restricted = session.0.starts_with(RESTRICTED);
        let (instance, session) = self.route(session).await?;
        let client = instance.running()?;
        let source = client.user_messages(&session).await?;
        let cut = fork_cut(&source, &at)?;
        let forked = client.fork_session(&session, cut.before.as_deref()).await?;
        // Approvals: a fork of a session on the server without project config lives there too.
        let forked = if restricted {
            SessionId(format!("{RESTRICTED}{forked}"))
        } else {
            forked
        };
        let copies = client
            .user_messages(&SessionId(forked.0.trim_start_matches(RESTRICTED).to_owned()))
            .await?;
        if copies.len() != cut.kept.len() {
            return Err(BackendError::Other(format!(
                "opencode's fork kept {} user messages, expected {}",
                copies.len(),
                cut.kept.len()
            )));
        }
        Ok(Forked {
            session: forked,
            messages: cut.kept.into_iter().zip(copies).collect(),
        })
    }

    async fn set_title(&self, session: &SessionId, title: &str) -> Result<()> {
        let (instance, session) = self.route(session).await?;
        instance.shared.api().set_title(session, title.to_owned()).await
    }

    async fn generate_title(&self, session: &SessionId) -> Result<String> {
        let (instance, session) = self.route(session).await?;
        let text = instance.running()?.generate(&session, TITLE_PROMPT).await?;
        title_from(&text.text)
            .ok_or_else(|| ftll_backend::BackendError::Other("the model gave no title".into()))
    }

    // Git actions
    async fn generate_text(
        &self,
        session: &SessionId,
        prompt: &str,
        model: Option<&str>,
    ) -> Result<ftll_backend::Generated> {
        let (instance, session) = self.route(session).await?;
        match model {
            // Text model (U6)
            Some(model) => Ok(ftll_backend::Generated {
                text: instance.running()?.generate_with(model, prompt).await?,
                usage: None,
            }),
            None => instance.running()?.generate(&session, prompt).await,
        }
    }

    // Hub core
    async fn set_context(
        &self,
        session: &SessionId,
        context: Option<&ftll_protocol::hub::Context>,
    ) -> Result<()> {
        let (instance, session) = self.route(session).await?;
        let shared = &instance.shared;
        context::apply(&shared.context, shared.api(), &session, context).await
    }

    // Thread transfer (H9)
    async fn export_session(&self, session: &SessionId) -> Result<Vec<u8>> {
        let (instance, session) = self.route(session).await?;
        instance.running()?.export_session(&session).await
    }

    async fn import_session(
        &self,
        request: ftll_backend::ImportSession,
    ) -> Result<ftll_backend::ImportedSession> {
        self.import(request).await
    }
}

const TITLE_PROMPT: &str = "Write a title for this conversation so far: at most six words, sentence \
case, no quotes, no trailing punctuation. Reply with the title only.";

#[derive(Debug, PartialEq, Eq)]
struct Cut {
    /// The first message the fork leaves out, or `None` to keep the whole session.
    before: Option<String>,
    kept: Vec<String>,
}

/// Where in `source` (the session's user messages, oldest first) a fork at `at` cuts. Refuses when
/// a message it would keep isn't one `at` keeps, since the fork would carry context FTLL doesn't
/// show.
fn fork_cut(source: &[String], at: &ForkPoint) -> Result<Cut> {
    let boundary = source.iter().position(|id| at.later.contains(id));
    let (kept, dropped) = source.split_at(boundary.unwrap_or(source.len()));
    let unknown = kept.iter().find(|id| !at.keep.contains(id));
    let misplaced = dropped.iter().find(|id| at.keep.contains(id));
    if let Some(id) = unknown.or(misplaced) {
        return Err(BackendError::Other(format!(
            "opencode's history doesn't line up with the thread's at message {id}, so it can't be forked there"
        )));
    }
    Ok(Cut {
        before: boundary.map(|at| source[at].clone()),
        kept: kept.to_vec(),
    })
}

/// The first non-empty line of a model's answer, without the quotes and markup models add anyway.
fn title_from(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    let line = line
        .trim_start_matches(['#', '*', ' '])
        .trim_start_matches("Title:");
    let title: String = line
        .trim()
        .trim_matches(['"', '\'', '`', '*', '.', ' '])
        .chars()
        .take(80)
        .collect();
    (!title.is_empty()).then_some(title)
}

#[cfg(test)]
mod tests {
    use super::{ForkPoint, fork_cut, title_from};

    fn ids(list: &[&str]) -> Vec<String> {
        list.iter().map(|id| (*id).to_owned()).collect()
    }

    #[test]
    fn a_fork_cuts_at_the_first_later_message_opencode_has() {
        let at = ForkPoint {
            keep: ids(&["msg_a", "msg_failed", "msg_b"]),
            later: ids(&["msg_lost", "msg_c", "msg_d"]),
        };
        // A send that failed before reaching OpenCode is missing from its history.
        let cut = fork_cut(&ids(&["msg_a", "msg_b", "msg_c", "msg_d"]), &at).unwrap();
        assert_eq!(cut.before.as_deref(), Some("msg_c"));
        assert_eq!(cut.kept, ids(&["msg_a", "msg_b"]));
        let whole = fork_cut(&ids(&["msg_a", "msg_b"]), &at).unwrap();
        assert_eq!((whole.before, whole.kept.len()), (None, 2));
    }

    #[test]
    fn a_fork_refuses_history_it_would_carry_unseen() {
        let at = ForkPoint {
            keep: ids(&["msg_a"]),
            later: ids(&["msg_c"]),
        };
        assert!(
            fork_cut(&ids(&["msg_a", "msg_x", "msg_c"]), &at).is_err(),
            "an unknown kept message"
        );
        assert!(
            fork_cut(&ids(&["msg_c", "msg_a"]), &at).is_err(),
            "a kept message after the cut"
        );
    }

    /// S2-2 (approvals review): on restart, the satellite's sessions run without project config
    /// are kept by the server they live on, by their id there, never by the native server.
    #[tokio::test]
    async fn restricted_sessions_are_known_to_their_own_server() {
        use ftll_backend::SessionId;
        let (sink, _events) = tokio::sync::mpsc::unbounded_channel();
        let api = std::sync::Arc::new(crate::http::Client::new("http://127.0.0.1:1".into(), "x"));
        let options = crate::session::Options {
            wait_limit: std::time::Duration::from_secs(1),
            evict_after: std::time::Duration::from_secs(1),
            inbox: 8,
        };
        let (mut backend, native) = super::OpenCode::with_api(api, sink.clone(), options);
        backend.restricted = Some(super::Restricted {
            keys_pending: tokio::sync::Mutex::default(),
            config: std::sync::Mutex::new(super::ServerConfig::default()),
            events: sink,
            instance: tokio::sync::OnceCell::new(),
            known: std::sync::Mutex::default(),
        });
        let theirs = SessionId(format!("{}ses_b", super::RESTRICTED));
        backend.know([(SessionId("ses_a".into()), None), (theirs.clone(), None)]);
        assert!(native.knows(&SessionId("ses_a".into())));
        assert!(!native.knows(&theirs) && !native.knows(&SessionId("ses_b".into())));
        let waiting = backend.restricted.as_ref().unwrap().known.lock().unwrap().clone();
        assert_eq!(
            waiting,
            [(SessionId("ses_b".into()), None)],
            "told to its server once it starts"
        );
    }

    #[tokio::test]
    async fn a_restart_during_the_restricted_servers_start_waits_and_reaches_it() {
        let (sink, _events) = tokio::sync::mpsc::unbounded_channel();
        let api = std::sync::Arc::new(crate::http::Client::new("http://127.0.0.1:1".into(), "x"));
        let options = crate::session::Options {
            wait_limit: std::time::Duration::from_secs(1),
            evict_after: std::time::Duration::from_secs(1),
            inbox: 8,
        };
        let (mut backend, _native) = super::OpenCode::with_api(api, sink.clone(), options);
        backend.restricted = Some(super::Restricted {
            keys_pending: tokio::sync::Mutex::default(),
            config: std::sync::Mutex::new(super::ServerConfig::default()),
            events: sink,
            instance: tokio::sync::OnceCell::new(),
            known: std::sync::Mutex::default(),
        });
        let backend = std::sync::Arc::new(backend);
        let starting = backend.restricted.as_ref().unwrap().keys_pending.lock().await;
        let restart = tokio::spawn({
            let backend = backend.clone();
            async move {
                backend
                    .restart(|config| config.env.push(("FTLL_SECRET_TOKEN".into(), "new".into())))
                    .await
            }
        });
        for _ in 0..16 {
            tokio::task::yield_now().await;
        }
        assert!(!restart.is_finished(), "a restart waits for the start under way");
        drop(starting);
        let _ = restart.await.expect("restart task");
        let config = backend
            .restricted
            .as_ref()
            .unwrap()
            .config
            .lock()
            .unwrap()
            .clone();
        assert!(
            config
                .env
                .iter()
                .any(|(k, v)| k == "FTLL_SECRET_TOKEN" && v == "new"),
            "the next start takes the new secret"
        );
    }

    #[tokio::test]
    async fn a_session_no_thread_runs_on_is_no_longer_kept() {
        use ftll_backend::{Backend, SessionId};
        let (sink, _events) = tokio::sync::mpsc::unbounded_channel();
        let api = std::sync::Arc::new(crate::http::Client::new("http://127.0.0.1:1".into(), "x"));
        let options = crate::session::Options {
            wait_limit: std::time::Duration::from_secs(1),
            evict_after: std::time::Duration::from_secs(1),
            inbox: 8,
        };
        let (mut backend, native) = super::OpenCode::with_api(api, sink.clone(), options);
        backend.restricted = Some(super::Restricted {
            keys_pending: tokio::sync::Mutex::default(),
            config: std::sync::Mutex::new(super::ServerConfig::default()),
            events: sink,
            instance: tokio::sync::OnceCell::new(),
            known: std::sync::Mutex::default(),
        });
        let theirs = SessionId(format!("{}ses_c", super::RESTRICTED));
        let (cleared, kept) = (SessionId("ses_a".into()), SessionId("ses_b".into()));
        backend.know([
            (cleared.clone(), None),
            (kept.clone(), None),
            (theirs.clone(), None),
        ]);
        backend.forget_session(&cleared);
        backend.forget_session(&theirs);
        assert!(
            !native.knows(&cleared),
            "a forgotten session leaves the known set"
        );
        assert!(native.knows(&kept), "the others stay");
        assert!(
            backend
                .restricted
                .as_ref()
                .unwrap()
                .known
                .lock()
                .unwrap()
                .is_empty(),
            "a forgotten restricted session isn't told to its server when it starts"
        );
    }

    #[test]
    fn a_generated_title_loses_quotes_markup_and_trailing_punctuation() {
        assert_eq!(
            title_from("\n\"Fix the event log.\"\n").as_deref(),
            Some("Fix the event log")
        );
        assert_eq!(
            title_from("**Title:** Sidebar search").as_deref(),
            Some("Sidebar search")
        );
        assert_eq!(title_from("  \n "), None);
    }
}
