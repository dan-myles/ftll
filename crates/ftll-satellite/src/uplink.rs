//! The uplink: this satellite dials its commander and keeps that link up.
//!
//! On every new link the satellite registers ([`Uplink::Register`]: its machine, log, platform,
//! build and load), then serves the commander's requests exactly as a client's, plus
//! `subscribe_log`, the replication feed the commander mirrors this log from. A load heartbeat
//! goes up every [`HEARTBEAT`]. Runs never wait on the uplink: with the commander unreachable the
//! satellite keeps running and appending to its log, which is the buffer the commander catches up
//! from when the link returns.

use std::sync::Arc;
use std::time::Duration;

use ftll_backend::Backend;
use ftll_link::transport::tcp::TcpDialer;
use ftll_link::{Cursor, Incoming, Link, LinkConfig, LinkError, Reconnect, Session, Stopped};
use ftll_protocol::link::{Role, Welcome};
use ftll_protocol::machine::{Load, Registration, Uplink, UplinkNotice};
use ftll_protocol::{Reply, RunStatus};

use crate::server::{SOFTWARE, Server};

/// How often load goes up while linked.
pub const HEARTBEAT: Duration = Duration::from_secs(10);

/// The session the reconnect loop runs on each link to the commander.
struct Commander<B> {
    server: Arc<Server<B>>,
    heartbeat: Duration,
}

impl<B: Backend> Commander<B> {
    async fn load(&self) -> Load {
        let running = self
            .server
            .orchestrator
            .read(|store| store.running_runs())
            .await
            .map(|runs| runs.iter().filter(|run| run.status == RunStatus::Running).count())
            .unwrap_or_default();
        Load {
            running_runs: u32::try_from(running).unwrap_or(u32::MAX),
        }
    }
}

impl<B: Backend> Session for Commander<B> {
    type Cursor = ();

    async fn resume(&mut self, link: &Link, welcome: &Welcome, _from: Option<()>) -> Result<(), LinkError> {
        if welcome.role != Role::Commander {
            return Err(LinkError::closed(format!(
                "{} is a {:?}, not a commander",
                welcome.name, welcome.role
            )));
        }
        let registration = Registration {
            machine: self.server.machine.clone(),
            log: self.server.orchestrator.log().clone(),
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
            software: SOFTWARE.into(),
            load: self.load().await,
        };
        match link.request::<_, Reply>(&Uplink::Register(registration)).await? {
            Reply::Accepted => {
                tracing::info!(commander = %welcome.name, peer = %link.remote().peer, "registered with the commander");
                Ok(())
            }
            other => Err(LinkError::closed(format!(
                "the commander answered registration with {other:?}"
            ))),
        }
    }

    async fn serve(&mut self, link: Link, incoming: Incoming) {
        let heartbeat = async {
            let mut tick = tokio::time::interval(self.heartbeat);
            tick.tick().await;
            loop {
                tick.tick().await;
                if link.notify(&UplinkNotice::Load(self.load().await)).is_err() {
                    return;
                }
            }
        };
        tokio::select! {
            served = self.server.serve_link(link.clone(), incoming) => {
                if let Err(error) = served {
                    tracing::debug!(%error, "the commander link ended");
                }
            }
            () = heartbeat => {}
        }
    }
}

/// This side of the uplink.
pub fn link_config<B: Backend>(server: &Server<B>) -> LinkConfig {
    let mut config = LinkConfig::new(Role::Satellite, server.machine.as_str());
    config.software = Some(SOFTWARE.into());
    // The commander's snapshots never come this way, but its requests may be large.
    config.max_frame = ftll_protocol::link::MAX_FRAME;
    config
}

/// Keeps a link to the commander at `addr` (`host:port`) up until `shutdown`, or until the
/// commander refuses this satellite for good (a version or role mismatch, a bad credential).
pub async fn run<B: Backend>(
    server: Arc<Server<B>>,
    addr: String,
    shutdown: impl Future<Output = ()>,
) -> Stopped {
    run_with(server, addr, HEARTBEAT, shutdown).await
}

/// As [`run`], with a heartbeat of `heartbeat`.
pub async fn run_with<B: Backend>(
    server: Arc<Server<B>>,
    addr: String,
    heartbeat: Duration,
    shutdown: impl Future<Output = ()>,
) -> Stopped {
    let config = link_config(&server);
    let mut session = Commander { server, heartbeat };
    let stopped = Reconnect::new(TcpDialer::new(addr.clone()), config)
        .run(&mut session, &Cursor::new(), shutdown)
        .await;
    if let Stopped::Refused(refusal) = &stopped {
        tracing::error!(commander = %addr, %refusal, "the commander refused this satellite");
    }
    stopped
}
