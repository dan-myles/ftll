//! The interface between the satellite and the agent harnesses it drives.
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

/// A tool-free generation. A provider without a usage report leaves the cost unknown.
#[derive(Debug, Clone, PartialEq)]
pub struct Generated {
    pub text: String,
    pub usage: Option<ftll_protocol::TokenUsage>,
}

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

/// Fallback subagent card keys, suffixed with the child session ID. They
/// may fill a missing parent but never replace a known call. A shared
/// recovery card supersedes an unclaimed card for the same child.
pub const UNCLAIMED_CARD_PREFIX: &str = "unclaimed:";
pub const SHARED_CARD_PREFIX: &str = "reused:";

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
    /// A replay recovered the tool that asked this request. Move the existing
    /// card to the named run without asking again or changing its decision.
    RequestRecovered {
        key: String,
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
    /// A stored period ended with its server. Before any of its items, identify
    /// the prompts and output so the daemon can keep an interrupted owner.
    PeriodLost {
        messages: Vec<String>,
        keys: Vec<String>,
    },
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

/// How a backend isolates a session's login.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginMethod {
    /// The satellite publishes a private model for the selected Vault copy.
    Proxy,
    /// The backend can bind a credential to a session itself.
    Native,
}

/// What a backend can do beyond the basics every backend supports.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Capabilities {
    pub interrupt: bool,
    pub permissions: bool,
    pub multiple_accounts: bool,
    pub thread_login: Option<LoginMethod>,
    pub custom_mcp_tools: bool,
    // Sidebar & thread management
    /// [`Backend::generate_title`] works.
    pub generate_title: bool,
    /// [`Backend::fork_session`] works.
    pub fork: bool,
    // Git actions
    /// [`Backend::generate_text`] works.
    pub generate_text: bool,
    // Autopilot (AP1)
    /// The same session can move to a candidate with only local read and edit tools.
    pub candidate_turns: bool,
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
    /// The native `goal` command persists an objective across turns of a session.
    pub persistent_goals: bool,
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
    /// Read an installed login's allowance without activating it.
    Usage {
        local: String,
        integration: String,
        value: ftll_protocol::credential::Value,
        endpoint: Option<ftll_protocol::credential::Endpoint>,
    },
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
    Usage(Vec<ftll_protocol::credential::Meter>),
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

/// A model change or a temporary move of the same session. A backend must verify
/// the directory and tool policy before accepting a worktree change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionUpdate {
    Model(SessionConfig),
    /// Confirm the model before sending. Replay refuses an unexpected session model.
    Login {
        config: SessionConfig,
        pin: Option<ftll_protocol::credential::Pin>,
        replay: bool,
    },
    Worktree {
        directory: String,
        automated: bool,
    },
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
///
/// No method has a default: a backend writes every one, and one it can't do it names in
/// [`unsupported!`]. So a backend that wraps another (the satellite's `Deferred`) can't miss a
/// method added later and answer "unsupported" in its place: it doesn't build until it forwards
/// it or says it can't.
pub trait Backend: Send + Sync + 'static {
    /// Short stable id used in threads and settings, such as `"opencode"`.
    fn id(&self) -> &'static str;

    fn capabilities(&self) -> Capabilities;

    // Fleet UI
    /// The harness's version, asked of it now: whether it answers is the machine's backend
    /// health on the Machines screen. Fails when it doesn't answer.
    fn version(&self) -> impl Future<Output = Result<String>> + Send;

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
    fn new_message_ref(&self) -> MessageRef;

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
    fn models(&self, directory: &str) -> impl Future<Output = Result<Models>> + Send;

    /// Run the session's next messages with `config`.
    fn configure(
        &self,
        session: &SessionId,
        config: SessionUpdate,
    ) -> impl Future<Output = Result<()>> + Send;

    /// The backend's own slash commands in `directory`. See [`Capabilities::slash_commands`].
    fn commands(&self, directory: &str) -> impl Future<Output = Result<Vec<SlashCommand>>> + Send;

    // Usage limits (U6)
    /// The account's allowance for work in `directory`, `None` when there is none to report. See
    /// [`Capabilities::usage_limits`].
    fn usage_limits(
        &self,
        directory: &str,
    ) -> impl Future<Output = Result<Option<ftll_protocol::composer::UsageLimits>>> + Send;

    /// Run slash command `name` as the daemon's run `run`. See [`Capabilities::slash_commands`].
    fn run_command(
        &self,
        session: &SessionId,
        run: &RunId,
        name: &str,
        arguments: &str,
    ) -> impl Future<Output = Result<()>> + Send;

    /// Summarize the session's history to free its context window, as the daemon's run `run`. See
    /// [`Capabilities::compact`].
    fn compact(&self, session: &SessionId, run: &RunId) -> impl Future<Output = Result<()>> + Send;

    /// Take back `message` if the backend holds it and its agent hasn't taken it: the user stopped
    /// or gave up on a message that may still wait there, and nothing should run it behind their
    /// back. Answers once asked; what became of it shows in the session.
    fn withdraw(&self, session: &SessionId, message: &MessageRef) -> impl Future<Output = Result<()>> + Send;

    /// Drop `message` and everything after it from the session's history, leaving files alone.
    /// See [`Capabilities::rewind`].
    fn rewind(&self, session: &SessionId, message: &MessageRef) -> impl Future<Output = Result<()>> + Send;

    // Sidebar & thread management. Every harness has sessions it can title, copy and delete, so
    // these are methods; one that can't says so instead of pretending.

    /// Delete the session and everything the backend keeps for it.
    fn delete_session(&self, session: &SessionId) -> impl Future<Output = Result<()>> + Send;

    /// No thread runs on `session` any more (it was deleted, cleared or moved): stop keeping it up
    /// to date. It may still exist in the backend.
    fn forget_session(&self, _session: &SessionId) {}

    /// A new session with `session`'s history up to `at`. Fails rather than guess when the session
    /// holds messages `at` doesn't name.
    fn fork_session(&self, session: &SessionId, at: ForkPoint)
    -> impl Future<Output = Result<Forked>> + Send;

    /// Tell the backend the session's title, so its own titling doesn't replace the user's.
    fn set_title(&self, session: &SessionId, title: &str) -> impl Future<Output = Result<()>> + Send;

    /// A short title for the session, written by its model from the conversation so far.
    fn generate_title(&self, session: &SessionId) -> impl Future<Output = Result<String>> + Send;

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
    ) -> impl Future<Output = Result<Generated>> + Send;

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
    ) -> impl Future<Output = Result<()>> + Send;

    // Settings and providers. Every harness has model providers and logins, so these are
    // methods; one that can't list or change them says so.

    /// The providers the harness knows, whether each is signed in, and its models.
    fn providers(&self) -> impl Future<Output = Result<Providers>> + Send;

    /// One step of the harness's own sign-in flow. Credentials stay in the harness's store.
    fn sign_in(&self, step: SignInStep) -> impl Future<Output = Result<SignInOutcome>> + Send;

    /// Use or remove one of a provider's accounts. Only ever on the user's word.
    fn account(
        &self,
        provider: &str,
        account: &str,
        action: ftll_protocol::provider::AccountAction,
    ) -> impl Future<Output = Result<()>> + Send;

    // BYOK (K1)
    /// One operation on the harness's credential store ([`Capabilities::credentials`]). Values
    /// pass through and are never logged.
    fn credentials(&self, op: CredentialOp) -> impl Future<Output = Result<CredentialAnswer>> + Send;

    // Thread transfer (H9). Every harness keeps sessions a thread can take along, or at least
    // start afresh with a brief, so these are methods; one that can't says so.

    /// The session whole, in the harness's own format, for [`Backend::import_session`] on another
    /// machine ([`Capabilities::session_transfer`]).
    fn export_session(&self, session: &SessionId) -> impl Future<Output = Result<Vec<u8>>> + Send;

    /// A session from another machine: the exported one when it can be imported, else a fresh one
    /// whose agent gets the brief as standing instructions. Importing the same export again gives
    /// the same session.
    fn import_session(&self, request: ImportSession) -> impl Future<Output = Result<ImportedSession>> + Send;
}

/// For [`unsupported!`]: its signatures name protocol types from any crate.
#[doc(hidden)]
pub use ftll_protocol as __protocol;

/// The error a backend gives for a feature it lacks.
pub fn unsupported(backend: &'static str, feature: &'static str) -> BackendError {
    BackendError::Unsupported { backend, feature }
}

/// A message id for a backend with no format of its own: `msg_` and 32 hex digits.
pub fn message_ref() -> MessageRef {
    MessageRef(format!("msg_{}", uuid_like()))
}

/// [`Backend`] methods a backend can't do, named one by one inside its `impl Backend`: each
/// answers [`BackendError::Unsupported`] (`version` answers that it reports none). Naming them
/// is the point: a method added to the trait later breaks every backend's build until each says
/// what it does with it.
///
/// ```ignore
/// impl Backend for Mine {
///     // …the methods it does…
///     ftll_backend::unsupported!(compact, rewind, export_session, import_session);
/// }
/// ```
#[macro_export]
macro_rules! unsupported {
    ($($method:ident),+ $(,)?) => {
        $($crate::unsupported!(@one $method);)+
    };
    (@one version) => {
        async fn version(&self) -> $crate::Result<String> {
            Err($crate::BackendError::Other("this backend reports no version".into()))
        }
    };
    (@one models) => {
        async fn models(&self, _directory: &str) -> $crate::Result<$crate::Models> {
            Err($crate::unsupported(self.id(), "listing models"))
        }
    };
    (@one configure) => {
        async fn configure(&self, _session: &$crate::SessionId, _config: $crate::SessionUpdate) -> $crate::Result<()> {
            Err($crate::unsupported(self.id(), "changing a session's model"))
        }
    };
    (@one commands) => {
        async fn commands(&self, _directory: &str) -> $crate::Result<Vec<$crate::__protocol::SlashCommand>> {
            Err($crate::unsupported(self.id(), "slash commands"))
        }
    };
    (@one usage_limits) => {
        async fn usage_limits(
            &self,
            _directory: &str,
        ) -> $crate::Result<Option<$crate::__protocol::composer::UsageLimits>> {
            Err($crate::unsupported(self.id(), "usage limits"))
        }
    };
    (@one run_command) => {
        async fn run_command(
            &self,
            _session: &$crate::SessionId,
            _run: &$crate::__protocol::RunId,
            _name: &str,
            _arguments: &str,
        ) -> $crate::Result<()> {
            Err($crate::unsupported(self.id(), "slash commands"))
        }
    };
    (@one compact) => {
        async fn compact(&self, _session: &$crate::SessionId, _run: &$crate::__protocol::RunId) -> $crate::Result<()> {
            Err($crate::unsupported(self.id(), "compacting"))
        }
    };
    (@one withdraw) => {
        async fn withdraw(&self, _session: &$crate::SessionId, _message: &$crate::MessageRef) -> $crate::Result<()> {
            Err($crate::unsupported(self.id(), "withdrawing messages"))
        }
    };
    (@one rewind) => {
        async fn rewind(&self, _session: &$crate::SessionId, _message: &$crate::MessageRef) -> $crate::Result<()> {
            Err($crate::unsupported(self.id(), "rewinding"))
        }
    };
    (@one delete_session) => {
        async fn delete_session(&self, _session: &$crate::SessionId) -> $crate::Result<()> {
            Err($crate::unsupported(self.id(), "deleting sessions"))
        }
    };
    (@one fork_session) => {
        async fn fork_session(&self, _session: &$crate::SessionId, _at: $crate::ForkPoint) -> $crate::Result<$crate::Forked> {
            Err($crate::unsupported(self.id(), "forking sessions"))
        }
    };
    (@one set_title) => {
        async fn set_title(&self, _session: &$crate::SessionId, _title: &str) -> $crate::Result<()> {
            Err($crate::unsupported(self.id(), "session titles"))
        }
    };
    (@one generate_title) => {
        async fn generate_title(&self, _session: &$crate::SessionId) -> $crate::Result<String> {
            Err($crate::unsupported(self.id(), "generating titles"))
        }
    };
    (@one generate_text) => {
        async fn generate_text(
            &self,
            _session: &$crate::SessionId,
            _prompt: &str,
            _model: Option<&str>,
        ) -> $crate::Result<$crate::Generated> {
            Err($crate::unsupported(self.id(), "generating text"))
        }
    };
    (@one set_context) => {
        async fn set_context(
            &self,
            _session: &$crate::SessionId,
            _context: Option<&$crate::__protocol::hub::Context>,
        ) -> $crate::Result<()> {
            Err($crate::unsupported(self.id(), "session context"))
        }
    };
    (@one providers) => {
        async fn providers(&self) -> $crate::Result<$crate::Providers> {
            Err($crate::unsupported(self.id(), "listing providers"))
        }
    };
    (@one sign_in) => {
        async fn sign_in(&self, _step: $crate::SignInStep) -> $crate::Result<$crate::SignInOutcome> {
            Err($crate::unsupported(self.id(), "signing in to providers"))
        }
    };
    (@one account) => {
        async fn account(
            &self,
            _provider: &str,
            _account: &str,
            _action: $crate::__protocol::provider::AccountAction,
        ) -> $crate::Result<()> {
            Err($crate::unsupported(self.id(), "provider accounts"))
        }
    };
    (@one credentials) => {
        async fn credentials(&self, _op: $crate::CredentialOp) -> $crate::Result<$crate::CredentialAnswer> {
            Err($crate::unsupported(self.id(), "credentials"))
        }
    };
    (@one export_session) => {
        async fn export_session(&self, _session: &$crate::SessionId) -> $crate::Result<Vec<u8>> {
            Err($crate::unsupported(self.id(), "exporting sessions"))
        }
    };
    (@one import_session) => {
        async fn import_session(&self, _request: $crate::ImportSession) -> $crate::Result<$crate::ImportedSession> {
            Err($crate::unsupported(self.id(), "importing sessions"))
        }
    };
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A backend that can only start sessions: every other method is named as unsupported, which
    /// compiles only while [`unsupported!`] covers every method that may be left out.
    struct Bare;

    impl Backend for Bare {
        fn id(&self) -> &'static str {
            "bare"
        }

        fn capabilities(&self) -> Capabilities {
            Capabilities::default()
        }

        async fn start_session(&self, _request: StartSession) -> Result<SessionId> {
            Ok(SessionId("s".into()))
        }

        async fn send(&self, _: &SessionId, _: &RunId, _: &MessageRef, _: Prompt) -> Result<()> {
            Ok(())
        }

        fn new_message_ref(&self) -> MessageRef {
            message_ref()
        }

        async fn interrupt(&self, _: &SessionId, _: &RunId) -> Result<()> {
            Ok(())
        }

        async fn answer_approval(&self, _: &SessionId, _: &ApprovalId, _: ApprovalDecision) -> Result<()> {
            Ok(())
        }

        async fn answer_question(&self, _: &SessionId, _: &ApprovalId, _: Option<Answers>) -> Result<()> {
            Ok(())
        }

        async fn prepare_session(&self, _: &SessionId) -> Result<()> {
            Ok(())
        }

        crate::unsupported!(
            version,
            models,
            configure,
            commands,
            usage_limits,
            run_command,
            compact,
            withdraw,
            rewind,
            delete_session,
            fork_session,
            set_title,
            generate_title,
            generate_text,
            set_context,
            providers,
            sign_in,
            account,
            credentials,
            export_session,
            import_session,
        );
    }

    #[tokio::test]
    async fn a_method_named_unsupported_says_which_feature_and_backend() {
        let bare = Bare;
        let session = SessionId("s".into());
        assert!(matches!(
            bare.compact(&session, &RunId("r".into())).await,
            Err(BackendError::Unsupported {
                backend: "bare",
                feature: "compacting"
            })
        ));
        assert!(matches!(
            bare.usage_limits("/tmp").await,
            Err(BackendError::Unsupported {
                feature: "usage limits",
                ..
            })
        ));
        assert!(matches!(bare.version().await, Err(BackendError::Other(_))));
        assert!(bare.new_message_ref().0.starts_with("msg_"));
    }
}
