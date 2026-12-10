//! The interface between `ftlld` and the agent harnesses it drives.
//!
//! OpenCode is the first implementation (`ftll-opencode`). Claude Code and Codex can be added as
//! direct backends later without the daemon or UI changing: each backend turns its own events into
//! [`BackendEvent`]s about its own sessions and sends them to the [`EventSink`] it was given. The
//! daemon maps sessions to FTLL threads and items to transcript entries.
//!
//! Keep this trait small. A feature only some backends have goes in [`Capabilities`], so the UI can
//! hide what a backend can't do instead of the trait growing a method per agent.

use ftll_protocol::{Answers, ApprovalDecision, ApprovalId, ItemStatus, RunId, RunOutcome, TurnItemBody};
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
    Renamed {
        title: String,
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

/// A backend's own id for a message it was sent, which a fork cuts at.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MessageRef(pub String);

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
    /// `provider/model`, or `None` for the backend's default.
    pub model: Option<String>,
    /// Whether the agent reads the project's own config (its instructions, skills, commands,
    /// agents, MCP servers and plugins). Without it, the backend still gives the agent the
    /// project's instructions.
    pub project_config: bool,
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

    /// Start the agent on `text`, as the daemon's run `run`. Returns once the backend accepted it;
    /// the work streams as events, tagged with `run`. `message` is the user message's id, from
    /// [`Backend::new_message_ref`]: the backend sends it under that id, so the daemon knows it
    /// before sending, and a send that arrives twice adds it once.
    fn send(
        &self,
        session: &SessionId,
        run: &RunId,
        message: &MessageRef,
        text: String,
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

    /// Text for `prompt`, written by the session's model with the conversation as context, without
    /// adding to the session's history: commit messages and pull request descriptions. Every
    /// harness can ask its model for text, so this is a method; one that can't says so.
    fn generate_text(
        &self,
        session: &SessionId,
        prompt: &str,
    ) -> impl Future<Output = Result<String>> + Send {
        let _ = (session, prompt);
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
