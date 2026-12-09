//! OpenCode as an FTLL backend.
//!
//! `ftlld` owns one `opencode serve` process per machine (per account profile, later) and talks to
//! its HTTP API with HTTP Basic auth (user `opencode`, a password generated per process and passed
//! as `OPENCODE_PASSWORD`). OpenCode does the agent work: sessions, tools, providers and
//! credentials. FTLL never runs its own agent loop.
//!
//! - [`server`]: starts `opencode serve` under the [`watchdog`] and waits until it answers.
//! - [`http`]: the API calls FTLL makes; [`api`] is the part session tasks use, as a trait so a
//!   simulation can stand in for the server.
//! - `pump`: reads the event stream and hands each event to its session.
//! - [`session`]: one task per session, which owns all of that session's state.
//! - [`sse`], [`mapper`], [`coalesce`]: decoding and mapping events into [`BackendEvent`]s.
//!
//! [`BackendEvent`]: ftll_backend::BackendEvent

pub mod api;
pub mod coalesce;
pub mod http;
pub mod mapper;
mod pump;
pub mod server;
pub mod session;
pub mod sse;
pub mod watchdog;

pub use server::{Server, ServerConfig};

use std::sync::Arc;
use std::time::Duration;

use api::Api;
use ftll_backend::{Backend, BackendError, Capabilities, EventSink, Result, SessionId, StartSession};
use ftll_protocol::{ApprovalDecision, ApprovalId, RunId};
use session::{Input, Options, Shared};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

const ID: &str = "opencode";
const FIRST_RESTART: Duration = Duration::from_secs(1);
const MAX_RESTART: Duration = Duration::from_secs(30);
/// A server that ran this long before exiting counts as having worked: the next restart is quick.
const STABLE: Duration = Duration::from_secs(60);

/// The OpenCode [`Backend`]. Dropping it stops the event stream and the server.
pub struct OpenCode {
    shared: Arc<Shared>,
    tasks: Vec<JoinHandle<()>>,
}

impl OpenCode {
    /// Starts `opencode serve` and streams its events into `events`. Returns once the event stream
    /// is live. If the server exits later, the runs it was executing fail with an error item and a
    /// new server starts with backoff.
    pub async fn start(config: &ServerConfig, events: EventSink) -> Result<Self> {
        let (server, client) = Server::start(config).await?;
        let mut backend = Self::attach(client, events).await?;
        let supervise = supervise(server, config.clone(), backend.shared.clone());
        backend.tasks.push(tokio::spawn(supervise));
        Ok(backend)
    }

    /// Drives an OpenCode server something else runs. Returns once the event stream is live.
    pub async fn attach(client: http::Client, events: EventSink) -> Result<Self> {
        let shared = Arc::new(Shared::new(client, events));
        let pump = tokio::spawn(pump::run(shared.clone()));
        let backend = Self {
            shared,
            tasks: vec![pump],
        };
        let limit = backend.shared.wait_limit();
        let mut connected = backend.shared.connected.subscribe();
        match tokio::time::timeout(limit, connected.wait_for(|live| *live)).await {
            Ok(Ok(_)) => Ok(backend),
            _ => Err(BackendError::Other(
                "the opencode event stream is not connected".into(),
            )),
        }
    }

    /// Session tasks over `api` with no stream reader or server of their own: the caller drives the
    /// stream and the server through the returned [`Shared`]. For simulations and tests.
    pub fn with_api(api: Arc<dyn Api>, events: EventSink, options: Options) -> (Self, Arc<Shared>) {
        let shared = Arc::new(Shared::with_api(api, events, options));
        let backend = Self {
            shared: shared.clone(),
            tasks: Vec::new(),
        };
        (backend, shared)
    }

    /// Sessions the daemon keeps (from earlier runs, say): kept up to date after a gap, though no
    /// event has come for them yet.
    pub fn know(&self, sessions: impl IntoIterator<Item = SessionId>) {
        self.shared.know(sessions);
    }

    /// Keeps `session`'s task (and what it knows) alive while the guard lives: for work outside
    /// it that still needs it, such as an unfinished child or an open card. See [`Shared::oblige`].
    pub fn oblige(&self, session: &SessionId) -> session::Obligation {
        self.shared.oblige(session)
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
}

impl Drop for OpenCode {
    fn drop(&mut self) {
        // The supervisor owns the server; aborting it drops the server, which stops it.
        for task in &self.tasks {
            task.abort();
        }
    }
}

/// Waits on the server for as long as the backend lives. When it is gone (and everything in its
/// process group with it), the runs it was executing fail and a new server starts, with backoff
/// that grows while servers keep dying soon after starting.
async fn supervise(mut server: Server, config: ServerConfig, shared: Arc<Shared>) {
    let mut backoff = FIRST_RESTART;
    let mut started = tokio::time::Instant::now();
    loop {
        let status = match server.wait().await {
            Ok(status) => status.to_string(),
            Err(error) => error.to_string(),
        };
        let message = format!("OpenCode stopped unexpectedly ({status}); FTLL is restarting it.");
        tracing::error!(%status, "opencode serve exited; restarting it");
        shared.server_down(&message).await;
        drop(server);
        if started.elapsed() >= STABLE {
            backoff = FIRST_RESTART;
        }
        server = loop {
            tokio::time::sleep(backoff).await;
            backoff = (backoff * 2).min(MAX_RESTART);
            match Server::start(&config).await {
                Ok((server, client)) => {
                    tracing::debug!(base = client.base(), "switching to the restarted server");
                    shared.server_up(Arc::new(client.clone()), Some(client)).await;
                    break server;
                }
                Err(error) => tracing::error!(%error, "could not restart opencode serve"),
            }
        };
        started = tokio::time::Instant::now();
        tracing::info!("opencode serve restarted");
    }
}

impl Backend for OpenCode {
    fn id(&self) -> &'static str {
        ID
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            interrupt: true,
            permissions: true,
            multiple_accounts: true,
            custom_mcp_tools: true,
        }
    }

    async fn start_session(&self, request: StartSession) -> Result<SessionId> {
        self.shared
            .api()
            .create_session(request.directory, request.model)
            .await
    }

    /// Sends `text` once the event stream is live. A Stop while it waits cancels it: the prompt
    /// never goes out and the run ends interrupted.
    async fn send(&self, session: &SessionId, run: &RunId, text: String) -> Result<()> {
        let run = run.clone();
        self.ask(session, |done| Input::Send { run, text, done }).await
    }

    /// Stops `run` if it is the one going; a Stop for an ended or other run does nothing.
    async fn interrupt(&self, session: &SessionId, run: &RunId) -> Result<()> {
        let run = run.clone();
        self.ask(session, |done| Input::Stop { run, done }).await
    }

    async fn answer_approval(
        &self,
        session: &SessionId,
        approval: &ApprovalId,
        decision: ApprovalDecision,
    ) -> Result<()> {
        self.shared
            .api()
            .reply_permission(session.clone(), approval.clone(), decision)
            .await
    }
}
