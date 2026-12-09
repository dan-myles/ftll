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
use ftll_link::pairing::Fingerprint;
use ftll_link::tls::{MaybeTls, Pin, TlsDialer};
use ftll_link::transport::tcp::TcpDialer;
use ftll_link::{Cursor, Dialer, Incoming, Link, LinkConfig, LinkError, Reconnect, Session, Stopped};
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
        // Agent tools: calls go up this link while it lasts, and only while this session does: a
        // session that is cancelled (shutdown, an aborted task) takes it out of the slot and
        // closes it, so no call keeps a link alive that nothing reads.
        let _uplinked = self.server.uplink.hold(link.clone());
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

// Trust
/// Where the commander is and how this satellite proves itself: see [`crate::trust`].
#[derive(Clone)]
pub struct Target {
    /// `host:port`.
    pub addr: String,
    /// The commander's certificate fingerprint: dial with TLS and accept only it.
    pub pin: Option<Fingerprint>,
    /// `Hello.auth`: a device token, or the local token on this machine.
    pub auth: Option<String>,
}

/// The credential is a secret: debug output leaves it out.
impl std::fmt::Debug for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Target")
            .field("addr", &self.addr)
            .field("pin", &self.pin)
            .finish_non_exhaustive()
    }
}

/// A plaintext address with no credential, as in tests whose commander trusts its own process.
impl From<String> for Target {
    fn from(addr: String) -> Self {
        Self {
            addr,
            pin: None,
            auth: None,
        }
    }
}

impl From<std::net::SocketAddr> for Target {
    fn from(addr: std::net::SocketAddr) -> Self {
        addr.to_string().into()
    }
}

impl Target {
    fn dialer(&self) -> MaybeTls<TcpDialer> {
        let tcp = TcpDialer::new(self.addr.clone());
        match self.pin {
            Some(fingerprint) => MaybeTls::Tls(TlsDialer::new(tcp, Pin::Exact(fingerprint))),
            None => MaybeTls::Plain(tcp),
        }
    }
}

/// Keeps a link to the commander at `target` up until `shutdown`, or until the commander refuses
/// this satellite for good (a version or role mismatch, a bad or revoked credential).
pub async fn run<B: Backend>(
    server: Arc<Server<B>>,
    target: impl Into<Target>,
    shutdown: impl Future<Output = ()>,
) -> Stopped {
    run_with(server, target, HEARTBEAT, shutdown).await
}

/// As [`run`], with a heartbeat of `heartbeat`.
pub async fn run_with<B: Backend>(
    server: Arc<Server<B>>,
    target: impl Into<Target>,
    heartbeat: Duration,
    shutdown: impl Future<Output = ()>,
) -> Stopped {
    let target = target.into();
    let auth = target.auth.clone();
    run_over(server, target.dialer(), auth, heartbeat, shutdown).await
}

/// As [`run_with`], reaching the commander through `dialer` and presenting `auth`: an
/// in-memory address and no credential when the commander runs in this process (`ftll up`).
pub async fn run_over<B: Backend, D: Dialer>(
    server: Arc<Server<B>>,
    dialer: D,
    auth: Option<String>,
    heartbeat: Duration,
    shutdown: impl Future<Output = ()>,
) -> Stopped {
    let mut config = link_config(&server);
    config.auth = auth;
    let mut session = Commander { server, heartbeat };
    let commander = dialer.describe();
    let stopped = Reconnect::new(dialer, config)
        .run(&mut session, &Cursor::new(), shutdown)
        .await;
    if let Stopped::Refused(refusal) = &stopped {
        tracing::error!(%commander, %refusal, "the commander refused this satellite");
    }
    stopped
}
