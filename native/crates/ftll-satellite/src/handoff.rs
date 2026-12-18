//! D3: what a satellite leaves the next one when an update restarts it. Its OpenCode server stays
//! up, held by its watchdog (`ftll_opencode::server::handoff`), and the two loopback endpoints that
//! server was started with are written down, readable by this user only, so the next satellite
//! binds them again, starts OpenCode the same way and adopts the server instead.

use std::path::{Path, PathBuf};
use std::time::Duration;

use ftll_mcp::Endpoint;

use crate::loadout::RestarterSlot;

/// Under the data folder: the endpoints, until the next satellite takes them.
pub const FILE: &str = "endpoints.handoff";
/// How long a hold may delay the exit it comes before.
const WAIT: Duration = Duration::from_secs(5);

/// The loopback endpoints OpenCode was started with.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Endpoints {
    pub tools: Endpoint,
    pub executor: Endpoint,
}

/// The endpoints the previous satellite left, if it held its server for this one. The file goes
/// once read.
pub async fn take(data_dir: &Path) -> Option<Endpoints> {
    let path = data_dir.join(FILE);
    let read = tokio::fs::read(&path).await.ok()?;
    let _ = tokio::fs::remove_file(&path).await;
    serde_json::from_slice(&read).ok()
}

/// What this satellite hands on before a planned exit.
pub struct Handoff {
    pub data_dir: PathBuf,
    pub endpoints: Endpoints,
    pub restarter: RestarterSlot,
}

impl std::fmt::Debug for Handoff {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Handoff")
            .field("data_dir", &self.data_dir)
            .finish_non_exhaustive()
    }
}

impl Handoff {
    /// Holds the agent backend's server for the next satellite and leaves the endpoints it needs.
    /// Call just before a planned exit, while nothing runs. Failing only means the next satellite
    /// starts a server of its own, as without a hold.
    pub async fn hold(&self) {
        let held = tokio::time::timeout(WAIT, async {
            let restarter = self
                .restarter
                .get()
                .ok_or_else(|| "OpenCode isn't running".to_owned())?;
            restarter.hold().await?;
            let bytes = serde_json::to_vec(&self.endpoints).map_err(|error| error.to_string())?;
            let path = self.data_dir.join(FILE);
            tokio::task::spawn_blocking(move || ftll_opencode::server::handoff::write_private(&path, &bytes))
                .await
                .map_err(|error| error.to_string())?
                .map_err(|error| error.to_string())
        })
        .await;
        match held {
            Ok(Ok(())) => tracing::info!("opencode serve held for the next satellite"),
            Ok(Err(why)) => {
                tracing::info!(%why, "opencode serve not held; the next satellite starts its own")
            }
            Err(_) => {
                tracing::warn!("holding opencode serve took too long; the next satellite starts its own")
            }
        }
    }
}
