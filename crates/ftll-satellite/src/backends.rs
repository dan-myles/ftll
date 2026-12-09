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

/// Starts `opencode serve` when configured, with the config for projects run without their own
/// config (started when first needed); `None` runs the daemon without an agent backend, and
/// commands that need one fail saying so.
pub async fn start(
    opencode: Option<(ServerConfig, ServerConfig)>,
    sink: mpsc::UnboundedSender<BackendEvent>,
) -> Result<Option<Arc<OpenCode>>> {
    match opencode {
        Some((native, restricted)) => Ok(Some(Arc::new(
            OpenCode::start_with_restricted(&native, restricted, sink).await?,
        ))),
        None => Ok(None),
    }
}
