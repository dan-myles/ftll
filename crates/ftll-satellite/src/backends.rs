//! The agent backends this daemon runs. OpenCode is the only one so far.

use std::sync::Arc;

use ftll_backend::{BackendEvent, Result};
use ftll_opencode::{OpenCode, ServerConfig};
use tokio::sync::mpsc;

pub type Events = (
    mpsc::UnboundedSender<BackendEvent>,
    mpsc::UnboundedReceiver<BackendEvent>,
);

/// Where a backend sends its events.
pub type Sink = mpsc::UnboundedSender<BackendEvent>;

pub fn channel() -> Events {
    mpsc::unbounded_channel()
}

/// Starts `opencode serve` when configured; `None` runs the daemon without an agent backend, and
/// commands that need one fail saying so.
pub async fn start(
    opencode: Option<&ServerConfig>,
    sink: mpsc::UnboundedSender<BackendEvent>,
) -> Result<Option<Arc<OpenCode>>> {
    match opencode {
        Some(config) => Ok(Some(Arc::new(OpenCode::start(config, sink).await?))),
        None => Ok(None),
    }
}
