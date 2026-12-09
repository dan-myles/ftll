//! The interface between `ftlld` and the agent harnesses it drives.
//!
//! OpenCode is the first implementation (`ftll-opencode`). Claude Code and Codex can be added as
//! direct backends later without the daemon or UI changing: each backend turns its own events into
//! [`ftll_protocol::Event`]s and sends them to the [`EventSink`] it was given.
//!
//! Keep this trait small. A feature only some backends have goes in [`Capabilities`], so the UI can
//! hide what a backend can't do instead of the trait growing a method per agent.

use ftll_protocol::{Event, PermissionId, ThreadId};
use tokio::sync::mpsc;

/// Where a backend reports what its agents do.
pub type EventSink = mpsc::UnboundedSender<Event>;

#[derive(Debug, thiserror::Error)]
pub enum BackendError {
    #[error("{backend} does not support {feature}")]
    Unsupported {
        backend: &'static str,
        feature: &'static str,
    },
    #[error("{0} is not running")]
    NotRunning(&'static str),
    #[error("unknown thread {0:?}")]
    UnknownThread(ThreadId),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Other(String),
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
pub struct StartThread {
    /// Absolute path of the project folder on this machine.
    pub directory: String,
    /// `provider/model`, or `None` for the backend's default.
    pub model: Option<String>,
}

/// One agent harness, such as OpenCode.
pub trait Backend: Send + Sync {
    /// Short stable id used in events and settings, such as `"opencode"`.
    fn id(&self) -> &'static str;

    fn capabilities(&self) -> Capabilities;

    fn start_thread(&self, request: StartThread) -> impl Future<Output = Result<ThreadId>> + Send;

    fn send(&self, thread: &ThreadId, text: String) -> impl Future<Output = Result<()>> + Send;

    fn interrupt(&self, thread: &ThreadId) -> impl Future<Output = Result<()>> + Send;

    fn answer_permission(
        &self,
        thread: &ThreadId,
        permission: &PermissionId,
        allow: bool,
    ) -> impl Future<Output = Result<()>> + Send;
}
