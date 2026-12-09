//! The interface between `ftlld` and the agent harnesses it drives.
//!
//! OpenCode is the first implementation (`ftll-opencode`). Claude Code and Codex can be added as
//! direct backends later without the daemon or UI changing: each backend turns its own events into
//! [`BackendEvent`]s about its own sessions and sends them to the [`EventSink`] it was given. The
//! daemon maps sessions to FTLL threads and items to transcript entries.
//!
//! Keep this trait small. A feature only some backends have goes in [`Capabilities`], so the UI can
//! hide what a backend can't do instead of the trait growing a method per agent.

use ftll_protocol::{ApprovalDecision, ApprovalId, ItemStatus, RunId, RunOutcome, TurnItemBody};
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
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartSession {
    /// Absolute path of the project folder on this machine.
    pub directory: String,
    /// `provider/model`, or `None` for the backend's default.
    pub model: Option<String>,
}

/// One agent harness, such as OpenCode.
pub trait Backend: Send + Sync + 'static {
    /// Short stable id used in threads and settings, such as `"opencode"`.
    fn id(&self) -> &'static str;

    fn capabilities(&self) -> Capabilities;

    fn start_session(&self, request: StartSession) -> impl Future<Output = Result<SessionId>> + Send;

    /// Start the agent on `text`, as the daemon's run `run`. Returns once the backend accepted it;
    /// the work streams as events, tagged with `run`.
    fn send(&self, session: &SessionId, run: &RunId, text: String)
    -> impl Future<Output = Result<()>> + Send;

    /// Stop `run`, if it is still the one going; anything else (an ended run, a later one) is left
    /// alone.
    fn interrupt(&self, session: &SessionId, run: &RunId) -> impl Future<Output = Result<()>> + Send;

    fn answer_approval(
        &self,
        session: &SessionId,
        approval: &ApprovalId,
        decision: ApprovalDecision,
    ) -> impl Future<Output = Result<()>> + Send;
}
