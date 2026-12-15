//! Devices (F1, docs/FLEET.md §4): this machine's Simlock, as the commander's `device.*` commands
//! use it. Simlock's single-host daemon listens on loopback; FTLL talks to it over HTTP with an
//! operator token and never exposes it. The commander chooses lease ids (`ftll-<thread>-<n>`) and
//! Simlock keeps them, so asking for the same lease again after a crash answers the lease it is.
//!
//! - [`simlock`]: the HTTP client, its requests checked against the pinned OpenAPI document
//!   (`simlock/openapi-0.11.0.json`).

pub mod screen;
pub mod setup;
pub mod simlock;

/// Where FTLL keeps its Simlock operator token, in the satellite's data folder.
pub const TOKEN_FILE: &str = "simlock.token";
/// Where FTLL keeps Simlock's address when it isn't the default.
pub const URL_FILE: &str = "simlock.url";

use std::path::Path;
use std::sync::Arc;

use ftll_link::Link;
use ftll_protocol::Reply as Answer;
use ftll_protocol::fleet::{Device, Reply, Tool};
use ftll_protocol::link::Role;
use ftll_protocol::{ErrorCode, RpcError};

pub use simlock::Simlock;

/// How a satellite finds its Simlock: one a test gives it, or the one set up in its data folder,
/// read again on each command so setting Simlock up needs no restart.
#[derive(Clone)]
pub enum Source {
    Fixed(Arc<Simlock>),
    Data(std::path::PathBuf),
}

impl Source {
    pub fn get(&self) -> Option<Arc<Simlock>> {
        match self {
            Source::Fixed(simlock) => Some(simlock.clone()),
            Source::Data(dir) => configured(dir),
        }
    }
}

/// Where this machine's Simlock answers, when FTLL may use it: `FTLL_SIMLOCK_URL` and
/// `FTLL_SIMLOCK_TOKEN` (a test's stand-in), else Simlock's own loopback address with the token
/// FTLL keeps in `<data>/simlock.token` once it set Simlock up.
pub fn configured(data_dir: &Path) -> Option<Arc<Simlock>> {
    let token_file = data_dir.join(TOKEN_FILE);
    let (url, token) = match std::env::var("FTLL_SIMLOCK_URL") {
        Ok(url) if !url.trim().is_empty() => (url, std::env::var("FTLL_SIMLOCK_TOKEN").ok()),
        _ => (
            std::fs::read_to_string(data_dir.join(URL_FILE))
                .map(|url| url.trim().to_owned())
                .unwrap_or_else(|_| simlock::LOCAL_URL.to_owned()),
            Some(std::fs::read_to_string(&token_file).ok()?.trim().to_owned()),
        ),
    };
    match Simlock::new(&url, token) {
        Ok(simlock) => Some(Arc::new(simlock)),
        Err(error) => {
            tracing::warn!(%error, %url, "Simlock's address is not one FTLL can use");
            None
        }
    }
}

/// Answers one `device.*` command from the commander this satellite dialed.
pub async fn command(
    source: Option<&Source>,
    host: ftll_protocol::MachineId,
    link: &Link,
    device: Device,
) -> Result<Answer, RpcError> {
    if link.remote().role != Role::Commander {
        return Err(RpcError::new(
            ErrorCode::BadRequest,
            "only this machine's commander leases its devices",
        ));
    }
    if let Device::Setup { tool } = device {
        let Some(Source::Data(dir)) = source else {
            return Err(RpcError::new(
                ErrorCode::Unsupported,
                "this satellite's tools are given to it; it sets none up",
            ));
        };
        let steps = match tool {
            Tool::Simlock => setup::run(&setup::Tools::from_env(), dir).await?,
            // Baku (B1)
            Tool::Baku => crate::baku::setup::run(&crate::baku::setup::Tools::default(), dir).await?,
        };
        return Ok(Answer::Fleet(Reply::SetUp { steps }));
    }
    let Some(simlock) = source.and_then(Source::get) else {
        return Err(RpcError::new(
            ErrorCode::Unsupported,
            "this machine has no Simlock set up; turn on Devices for it and let FTLL install Simlock",
        ));
    };
    let reply = match device {
        Device::Catalog => simlock.catalog().await.map(|catalog| Reply::Catalog { catalog }),
        Device::Lease { lease, thread, ask } => simlock
            .lease(&lease, &thread, &ask, host)
            .await
            .map(|lease| Reply::Leased { lease }),
        Device::Renew { lease } => simlock
            .renew(&lease)
            .await
            .map(|expires| Reply::Renewed { expires }),
        Device::Release { lease } => simlock
            .release(&lease)
            .await
            .map(|()| Reply::Held { leases: Vec::new() }),
        Device::Run { lease, tool, args } => simlock
            .run(&lease, &tool, &args)
            .await
            .map(|ran| Reply::Ran { ran }),
        Device::Held => simlock.held().await.map(|leases| Reply::Held { leases }),
        Device::Setup { .. } => Err(RpcError::new(
            ErrorCode::Internal,
            "setup runs before Simlock is asked",
        )),
    };
    reply.map(Answer::Fleet)
}
