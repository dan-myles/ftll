//! The interface between `ftlld` and the agent harnesses it drives.
//!
//! OpenCode is the first implementation (`ftll-opencode`). Claude Code and Codex can be added as
//! direct backends later without the daemon or UI changing: each backend turns its own events into
//! [`BackendEvent`]s about its own sessions and sends them to the [`EventSink`] it was given. The
//! daemon maps sessions to FTLL threads and items to transcript entries.
//!
//! Keep this trait small. A feature only some backends have goes in [`Capabilities`], so the UI can
//! hide what a backend can't do instead of the trait growing a method per agent.

use ftll_protocol::{
    Answers, ApprovalDecision, ApprovalId, ItemStatus, ModelInfo, RunId, RunOutcome, SlashCommand,
    TurnItemBody,
};
use tokio::sync::mpsc;

/// Where a backend reports what its agents do.
pub type EventSink = mpsc::UnboundedSender<BackendEvent>;

/// A backend's own id for one conversation, such as an OpenCode session id.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionId(pub String);

impl std::fmt::Display for SessionId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BackendEvent {
    pub session: SessionId,
    /// The run this event belongs to, when the backend knows it: always for [`BackendEventKind::RunStarted`]
    /// and [`BackendEventKind::RunFinished`], and for items it read back for a particular run. The
    /// daemon applies a run's end only to that run.
    pub run: Option<RunId>,
    pub kind: BackendEventKind,
}

#[derive(Debug, Clone, PartialEq)]
pub enum BackendEventKind {
    /// Add or replace the item the backend calls `key`. `key` is stable for the item's life.
    Item {
        key: String,
        status: ItemStatus,
        body: TurnItemBody,
        /// The key of the subagent item this one belongs to, for work done in a child session.
        parent: Option<String>,
    },
    /// Streamed text for the message or reasoning item `key`, already reported with [`Self::Item`].
    TextDelta {
        key: String,
        text: String,
    },
    /// The backend started working in this session on its own, not on a message FTLL sent: a
    /// wake-up for finished background work, say. A run of its own, named by the event's `run`.
    RunStarted,
    /// The agent stopped working on the last message.
    RunFinished {
        outcome: RunOutcome,
    },
    // Composer
    /// Tokens in the context window after the last model call.
    Usage {
        context_tokens: u64,
    },
    Renamed {
        title: String,
    },
    /// A message [`Backend::send`] accepted never reached the agent after all: a Stop withdrew it
    /// (`withdrawn`), or it was lost with the backend's server. Nothing of it is in the session's
    /// history.
    NotTaken {
        message: MessageRef,
        error: String,
        withdrawn: bool,
    },
    // S4
    /// A run of the backend's own that is over already, told from the session's history (read
    /// after a gap or a restart): shown as [`Self::RunStarted`]'s is, but it is no work keeping the
    /// backend busy now. Named by the event's `run`.
    RunRecovered,
    /// How far the backend has told this session: everything it reported before this event. The
    /// daemon keeps it with the session, durably once what came before is, and hands it back when
    /// it starts the backend again, so work done while no daemon listened is told, not taken as
    /// history. Opaque to the daemon, but for an empty mark, which the daemon keeps for a session
    /// it just started: nothing in it is told yet.
    Checkpoint {
        mark: String,
    },
}

#[derive(Debug, thiserror::Error)]
pub enum BackendError {
    #[error("{backend} does not support {feature}")]
    Unsupported {
        backend: &'static str,
        feature: &'static str,
    },
    #[error("{0} is not running")]
    NotRunning(&'static str),
    #[error("unknown session {0}")]
    UnknownSession(SessionId),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// The agent is busy in this session, so it can't take a new message now.
    #[error("the agent is busy in this session")]
    Busy,
    /// A Stop cancelled the message before it was sent. The backend reports the run's end itself.
    #[error("stopped before the message was sent")]
    Cancelled,
    /// The backend's server died before it answered, so whether it took the message isn't known
    /// yet. The backend finds out from the next server and reports the run's end itself.
    #[error("the agent's server stopped before it answered")]
    InDoubt,
    #[error("{0}")]
    Other(String),
    // Approvals
    /// The agent no longer waits on this approval or question.
    #[error("the agent is no longer waiting on {0}")]
    RequestGone(ApprovalId),
    /// The backend answered and turned the request down, so it didn't act on it. Anything else
    /// (a dropped connection, a timeout) leaves that unknown.
    #[error("{0}")]
    Refused(String),
}

impl BackendError {
    /// Whether the backend reports the run's end itself after returning this from
    /// [`Backend::send`], so the daemon must not fail the run on its own.
    pub fn backend_ends_run(&self) -> bool {
        matches!(self, Self::Cancelled | Self::InDoubt)
    }
}

pub type Result<T, E = BackendError> = std::result::Result<T, E>;

/// What a backend can do beyond the basics every backend supports.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub interrupt: bool,
    pub permissions: bool,
    pub multiple_accounts: bool,
    pub custom_mcp_tools: bool,
    // Sidebar & thread management
    /// [`Backend::generate_title`] works.
    pub generate_title: bool,
    /// [`Backend::fork_session`] works.
    pub fork: bool,
    // Git actions
    /// [`Backend::generate_text`] works.
    pub generate_text: bool,
    // Hub core
    /// [`Backend::set_context`] works.
    pub session_context: bool,
    // Settings and providers
    /// [`Backend::providers`], [`Backend::sign_in`] and [`Backend::account`] work.
    pub providers: bool,
    // Composer
    /// [`Intent::Steer`]: a message reaches the agent mid-run.
    pub steer: bool,
    /// [`Backend::compact`].
    pub compact: bool,
    /// [`Backend::rewind`].
    pub rewind: bool,
    /// [`Backend::commands`] and [`Backend::run_command`].
    pub slash_commands: bool,
    // `$` skills (U6)
    /// [`Backend::commands`] lists the backend's skills too, and [`Prompt::skills`] loads them.
    pub skills: bool,
    // Usage limits (U6)
    /// [`Backend::usage_limits`].
    pub usage_limits: bool,
    // BYOK (K1)
    /// [`Backend::credentials`]: the harness's credential store can be read and written, so the
    /// commander's accounts can be given to it.
    pub credentials: bool,
    // Thread transfer (H9)
    /// [`Backend::export_session`] and [`Backend::import_session`]: a session can move to another
    /// machine's harness.
    pub session_transfer: bool,
}

// Thread transfer (H9)
/// A session arriving from another machine, for [`Backend::import_session`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportSession {
    /// Absolute path of the folder the session works in on this machine.
    pub directory: String,
    pub config: SessionConfig,
    /// As [`StartSession::project_config`].
    pub project_config: bool,
    /// What [`Backend::export_session`] gave on the other machine, when the same harness wrote
    /// it. `None` starts a fresh session.
    pub export: Option<Vec<u8>>,
    /// A brief of the conversation so far, for a fresh session's agent to go on from.
    pub brief: String,
}

/// What [`Backend::import_session`] made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedSession {
    pub session: SessionId,
    /// Whether the session is the exported one or a fresh one with the brief.
    pub carried: ftll_protocol::transfer::Carried,
    /// Why it is a fresh one, when it is.
    pub note: Option<String>,
    /// The imported session's messages kept the ids they had, so the thread's message ids still
    /// name them (rewind, forks).
    pub kept_ids: bool,
}

// Settings and providers

/// The providers a harness knows, as it says now.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Providers {
    /// `OpenCode 2.4.6`.
    pub harness: String,
    /// `provider/model` sessions use when they name none.
    pub default_model: Option<String>,
    pub providers: Vec<ftll_protocol::provider::Provider>,
}

/// One step of signing in to a provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignInStep {
    Start {
        provider: String,
        method: String,
        // BYOK (K1)
        /// Answers to the method's questions, by key.
        answers: std::collections::BTreeMap<String, String>,
        /// What to call the login it makes.
        label: Option<String>,
    },
    /// Wait up to `wait` for the attempt to move.
    Wait {
        provider: String,
        attempt: String,
        wait: std::time::Duration,
    },
    Code {
        provider: String,
        attempt: String,
        code: String,
    },
    Cancel {
        provider: String,
        attempt: String,
    },
}

/// What a sign-in step came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SignInOutcome {
    /// A started flow: where to go, and what to do there.
    Started {
        attempt: String,
        url: String,
        instructions: String,
        paste: bool,
        expires_at: ftll_protocol::Millis,
    },
    State(ftll_protocol::provider::SignInState),
}

// BYOK (K1)
/// One credential in the harness's store, with its value. Its `Debug` hides the value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredCredential {
    pub id: String,
    pub integration: String,
    pub label: String,
    pub active: bool,
    pub value: ftll_protocol::credential::Value,
}

/// One thing to do in the harness's credential store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CredentialOp {
    /// Every credential, with its value.
    List,
    /// Store a credential under `id`, which must be new.
    Create {
        id: String,
        integration: String,
        label: String,
        value: ftll_protocol::credential::Value,
        activate: bool,
    },
    /// Remove one; one already gone is fine.
    Delete { id: String },
    /// Make one the provider's active credential.
    Activate { id: String },
    /// Rename one.
    Relabel { id: String, label: String },
    /// Why the harness says logins are broken, by credential id, for these providers.
    Problems { integrations: Vec<String> },
    /// Whether the harness knows a provider `integration`.
    Known { integration: String },
    /// Ask the provider whether a value works.
    Check {
        integration: String,
        value: ftll_protocol::credential::Value,
        endpoint: Option<ftll_protocol::credential::Endpoint>,
    },
}

/// What a [`CredentialOp`] came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CredentialAnswer {
    List(Vec<StoredCredential>),
    Done,
    Problems(std::collections::BTreeMap<String, String>),
    Known(bool),
    Check(ftll_protocol::credential::Check),
}

/// Where a fork cuts a session, by the backend's ids for its user messages.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ForkPoint {
    /// Messages the fork keeps, oldest first. Ones the backend never received are skipped.
    pub keep: Vec<String>,
    /// Messages after the cut. The first one the backend has is where the fork stops.
    pub later: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Forked {
    pub session: SessionId,
    /// Each kept message's id in the source session, with its id in the fork.
    pub messages: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartSession {
    /// Absolute path of the project folder on this machine.
    pub directory: String,
    pub config: SessionConfig,
    /// Whether the agent reads the project's own config (its instructions, skills, commands,
    /// agents, MCP servers and plugins). Without it, the backend still gives the agent the
    /// project's instructions.
    pub project_config: bool,
}

/// What a session runs with.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionConfig {
    /// `provider/model`, or `None` for the backend's default.
    pub model: Option<String>,
    /// The model's variant (reasoning effort), or `None` for its default.
    pub variant: Option<String>,
}

/// A message for the agent, with its attachments resolved on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    pub text: String,
    pub files: Vec<PromptFile>,
    // `$` skills (U6)
    /// Skill ids the agent loads with the message. Empty unless [`Capabilities::skills`].
    pub skills: Vec<String>,
    pub intent: Intent,
    /// Sent before, perhaps received: after a restart or a failed attempt. The backend checks
    /// what became of it, so a reply it finished meanwhile still arrives.
    pub replay: bool,
}

/// Whether a prompt starts a run or joins the one going. Kept apart all the way to the dispatch,
/// so a message that was to wait for an idle session never slips into work the backend started
/// on its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    /// Starts a run. If the session is running something, nothing is sent: the send fails with
    /// [`BackendError::Busy`].
    Start,
    /// Joins the run going, before its next model call ([`Capabilities::steer`]); starts one
    /// when the session is idle.
    Steer,
}

/// Text alone, starting a run.
impl From<String> for Prompt {
    fn from(text: String) -> Self {
        Self {
            text,
            files: Vec::new(),
            skills: Vec::new(),
            intent: Intent::Start,
            replay: false,
        }
    }
}

impl From<&str> for Prompt {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptFile {
    Bytes {
        name: String,
        mime: String,
        data: bytes::Bytes,
    },
    /// An absolute path on this machine: a file or a folder.
    Path { path: String },
}

/// A backend's own id for a message it was sent: what [`Backend::rewind`] takes back and a fork
/// cuts at.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MessageRef(pub String);

/// What [`Backend::models`] reports.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Models {
    pub models: Vec<ModelInfo>,
    /// `provider/model` used when a session names none.
    pub default: Option<String>,
}

/// One agent harness, such as OpenCode.
pub trait Backend: Send + Sync + 'static {
    /// Short stable id used in threads and settings, such as `"opencode"`.
    fn id(&self) -> &'static str;

    fn capabilities(&self) -> Capabilities;

    // Fleet UI
    /// The harness's version, asked of it now: whether it answers is the machine's backend
    /// health on the Machines screen. Fails when it doesn't answer.
    fn version(&self) -> impl Future<Output = Result<String>> + Send {
        async { Err(BackendError::Other("this backend reports no version".into())) }
    }

    fn start_session(&self, request: StartSession) -> impl Future<Output = Result<SessionId>> + Send;

    /// Give the agent `prompt` as the daemon's run `run`: starting it, or joining it when the
    /// prompt steers ([`Intent::Steer`]). `message` is its id, from [`Backend::new_message_ref`]:
    /// the backend sends it under that id, so the daemon knows it before sending, and a send that
    /// arrives twice (a resend after a crash) adds it once. Returns once the backend accepted it;
    /// the work streams as events, tagged with `run`.
    fn send(
        &self,
        session: &SessionId,
        run: &RunId,
        message: &MessageRef,
        prompt: Prompt,
    ) -> impl Future<Output = Result<()>> + Send;

    /// A fresh id for a message about to be sent, in the backend's own format.
    fn new_message_ref(&self) -> MessageRef {
        MessageRef(format!("msg_{}", uuid_like()))
    }

    /// Stops `run`, if it is still the one going, and every subagent still working under the
    /// session; anything else (an ended run, a later one) is left alone.
    fn interrupt(&self, session: &SessionId, run: &RunId) -> impl Future<Output = Result<()>> + Send;

    /// `session` is the thread's own session; the request may come from a subagent under it, and
    /// the backend answers wherever it was asked. [`ApprovalDecision::Always`] arrives only after
    /// FTLL recorded its grant, so the backend lets this one request through and never saves a
    /// grant of its own.
    /// Fails with [`BackendError::RequestGone`] when nobody waits for the answer.
    fn answer_approval(
        &self,
        session: &SessionId,
        approval: &ApprovalId,
        decision: ApprovalDecision,
    ) -> impl Future<Output = Result<()>> + Send;

    // Approvals
    /// Answer a question, or dismiss it with `None`. Routed, and failing, as `answer_approval`.
    fn answer_question(
        &self,
        session: &SessionId,
        request: &ApprovalId,
        answers: Option<Answers>,
    ) -> impl Future<Output = Result<()>> + Send;

    /// Makes `session` ask FTLL before every action that needs permission, so FTLL decides each
    /// one under the thread's mode. Sessions the backend starts already do; this covers ones it
    /// started before. Called before each prompt a thread sends after the daemon starts.
    fn prepare_session(&self, session: &SessionId) -> impl Future<Output = Result<()>> + Send;

    // Composer

    /// The models a session in `directory` can run.
    fn models(&self, directory: &str) -> impl Future<Output = Result<Models>> + Send {
        let _ = directory;
        async { Err(unsupported(self.id(), "listing models")) }
    }

    /// Run the session's next messages with `config`.
    fn configure(
        &self,
        session: &SessionId,
        config: SessionConfig,
    ) -> impl Future<Output = Result<()>> + Send {
        let _ = (session, config);
        async { Err(unsupported(self.id(), "changing a session's model")) }
    }

    /// The backend's own slash commands in `directory`. See [`Capabilities::slash_commands`].
    fn commands(&self, directory: &str) -> impl Future<Output = Result<Vec<SlashCommand>>> + Send {
        let _ = directory;
        async { Err(unsupported(self.id(), "slash commands")) }
    }

    // Usage limits (U6)
    /// The account's allowance for work in `directory`, `None` when there is none to report. See
    /// [`Capabilities::usage_limits`].
    fn usage_limits(
        &self,
        directory: &str,
    ) -> impl Future<Output = Result<Option<ftll_protocol::composer::UsageLimits>>> + Send {
        let _ = directory;
        async { Err(unsupported(self.id(), "usage limits")) }
    }

    /// Run slash command `name` as the daemon's run `run`. See [`Capabilities::slash_commands`].
    fn run_command(
        &self,
        session: &SessionId,
        run: &RunId,
        name: &str,
        arguments: &str,
    ) -> impl Future<Output = Result<()>> + Send {
        let _ = (session, run, name, arguments);
        async { Err(unsupported(self.id(), "slash commands")) }
    }

    /// Summarize the session's history to free its context window, as the daemon's run `run`. See
    /// [`Capabilities::compact`].
    fn compact(&self, session: &SessionId, run: &RunId) -> impl Future<Output = Result<()>> + Send {
        let _ = (session, run);
        async { Err(unsupported(self.id(), "compacting")) }
    }

    /// Take back `message` if the backend holds it and its agent hasn't taken it: the user stopped
    /// or gave up on a message that may still wait there, and nothing should run it behind their
    /// back. Answers once asked; what became of it shows in the session.
    fn withdraw(&self, session: &SessionId, message: &MessageRef) -> impl Future<Output = Result<()>> + Send {
        let _ = (session, message);
        async { Err(unsupported(self.id(), "withdrawing messages")) }
    }

    /// Drop `message` and everything after it from the session's history, leaving files alone.
    /// See [`Capabilities::rewind`].
    fn rewind(&self, session: &SessionId, message: &MessageRef) -> impl Future<Output = Result<()>> + Send {
        let _ = (session, message);
        async { Err(unsupported(self.id(), "rewinding")) }
    }

    // Sidebar & thread management. Every harness has sessions it can title, copy and delete, so
    // these are methods; one that can't says so instead of pretending.

    /// Delete the session and everything the backend keeps for it.
    fn delete_session(&self, session: &SessionId) -> impl Future<Output = Result<()>> + Send {
        let _ = session;
        async { Err(unsupported(self.id(), "deleting sessions")) }
    }

    /// A new session with `session`'s history up to `at`. Fails rather than guess when the session
    /// holds messages `at` doesn't name.
    fn fork_session(
        &self,
        session: &SessionId,
        at: ForkPoint,
    ) -> impl Future<Output = Result<Forked>> + Send {
        let _ = (session, at);
        async { Err(unsupported(self.id(), "forking sessions")) }
    }

    /// Tell the backend the session's title, so its own titling doesn't replace the user's.
    fn set_title(&self, session: &SessionId, title: &str) -> impl Future<Output = Result<()>> + Send {
        let _ = (session, title);
        async { Err(unsupported(self.id(), "session titles")) }
    }

    /// A short title for the session, written by its model from the conversation so far.
    fn generate_title(&self, session: &SessionId) -> impl Future<Output = Result<String>> + Send {
        let _ = session;
        async { Err(unsupported(self.id(), "generating titles")) }
    }

    // Git actions

    /// Text for `prompt`, without adding to the session's history: commit messages and pull
    /// request descriptions. Written by `model` (`provider/model`, the text model, U6) from the
    /// prompt alone, or with none by the session's model with the conversation as context. Every
    /// harness can ask its model for text, so this is a method; one that can't says so.
    fn generate_text(
        &self,
        session: &SessionId,
        prompt: &str,
        model: Option<&str>,
    ) -> impl Future<Output = Result<String>> + Send {
        let _ = (session, prompt, model);
        async { Err(unsupported(self.id(), "generating text")) }
    }

    // Hub core

    /// Sets the standing context a project hub gives `session`, or takes it off (`None`), before
    /// the session's next turn: a block of instructions the agent reads beside its own (never in
    /// the transcript), and for a planner ([`Context::planner`]) a profile that can't edit files
    /// or run commands. Setting what the session already has is cheap. Every harness can give a
    /// session standing instructions, so this is a method; one that can't says so.
    ///
    /// [`Context::planner`]: ftll_protocol::hub::Context::planner
    fn set_context(
        &self,
        session: &SessionId,
        context: Option<&ftll_protocol::hub::Context>,
    ) -> impl Future<Output = Result<()>> + Send {
        let _ = (session, context);
        async { Err(unsupported(self.id(), "session context")) }
    }

    // Settings and providers. Every harness has model providers and logins, so these are
    // methods; one that can't list or change them says so.

    /// The providers the harness knows, whether each is signed in, and its models.
    fn providers(&self) -> impl Future<Output = Result<Providers>> + Send {
        async { Err(unsupported(self.id(), "listing providers")) }
    }

    /// One step of the harness's own sign-in flow. Credentials stay in the harness's store.
    fn sign_in(&self, step: SignInStep) -> impl Future<Output = Result<SignInOutcome>> + Send {
        let _ = step;
        async { Err(unsupported(self.id(), "signing in to providers")) }
    }

    /// Use or remove one of a provider's accounts. Only ever on the user's word.
    fn account(
        &self,
        provider: &str,
        account: &str,
        action: ftll_protocol::provider::AccountAction,
    ) -> impl Future<Output = Result<()>> + Send {
        let _ = (provider, account, action);
        async { Err(unsupported(self.id(), "provider accounts")) }
    }

    // BYOK (K1)
    /// One operation on the harness's credential store ([`Capabilities::credentials`]). Values
    /// pass through and are never logged.
    fn credentials(&self, op: CredentialOp) -> impl Future<Output = Result<CredentialAnswer>> + Send {
        let _ = op;
        async { Err(unsupported(self.id(), "credentials")) }
    }

    // Thread transfer (H9). Every harness keeps sessions a thread can take along, or at least
    // start afresh with a brief, so these are methods; one that can't says so.

    /// The session whole, in the harness's own format, for [`Backend::import_session`] on another
    /// machine ([`Capabilities::session_transfer`]).
    fn export_session(&self, session: &SessionId) -> impl Future<Output = Result<Vec<u8>>> + Send {
        let _ = session;
        async { Err(unsupported(self.id(), "exporting sessions")) }
    }

    /// A session from another machine: the exported one when it can be imported, else a fresh one
    /// whose agent gets the brief as standing instructions. Importing the same export again gives
    /// the same session.
    fn import_session(&self, request: ImportSession) -> impl Future<Output = Result<ImportedSession>> + Send {
        let _ = request;
        async { Err(unsupported(self.id(), "importing sessions")) }
    }
}

fn unsupported(backend: &'static str, feature: &'static str) -> BackendError {
    BackendError::Unsupported { backend, feature }
}

/// 32 hex digits from the clock and a counter: unique within a process, for backends with no id
/// format of their own.
fn uuid_like() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    #[allow(
        clippy::cast_possible_truncation,
        reason = "the low bits are the ones that change"
    )]
    let nanos = nanos as u64;
    format!("{nanos:016x}{:016x}", NEXT.fetch_add(1, Ordering::Relaxed))
}
