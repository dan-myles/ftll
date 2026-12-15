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
use ftll_link::iroh::{Endpoint, IrohDialer, SecretKey};
use ftll_link::pairing::{IrohTarget, Join, Joined, RelayHint};
use ftll_link::tls::Pinned;
use ftll_link::transport::tcp::TcpDialer;
use ftll_link::{Cursor, Dialer, Incoming, Link, LinkConfig, LinkError, Reconnect, Session, Stopped, Stream};
use ftll_protocol::link::{Role, Welcome};
use ftll_protocol::machine::{BackendHealth, Load, Registration, Uplink, UplinkNotice};
use ftll_protocol::{Reply, RunStatus};

use crate::server::Server;

/// How often load goes up while linked.
pub const HEARTBEAT: Duration = Duration::from_secs(10);

/// The session the reconnect loop runs on each link to the commander.
struct Commander<B> {
    server: Arc<Server<B>>,
    heartbeat: Duration,
    /// Over iroh: where to dial, refreshed by each link.
    iroh: Option<Arc<IrohUplink>>,
    // Build hosts and device mirrors (F1)
    /// The labels the last registration carried.
    labels: Vec<ftll_protocol::fleet::Label>,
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

    // Fleet UI
    /// The agent backend's version and whether it answers now; `None` with no backend.
    async fn backend(&self) -> Option<BackendHealth> {
        let backend = self.server.orchestrator.backend().ok()?.clone();
        let health = match tokio::time::timeout(BACKEND_PROBE, backend.version()).await {
            Ok(Ok(version)) => BackendHealth {
                id: backend.id().into(),
                version: Some(version),
                healthy: true,
                error: None,
                supported: Vec::new(),
            },
            Ok(Err(error)) => BackendHealth {
                id: backend.id().into(),
                version: None,
                healthy: false,
                error: Some(error.to_string()),
                supported: Vec::new(),
            },
            Err(_) => BackendHealth {
                id: backend.id().into(),
                version: None,
                healthy: false,
                error: Some(format!("it didn't answer within {}s", BACKEND_PROBE.as_secs())),
                supported: Vec::new(),
            },
        };
        // Self-update (U6): the versions this machine may install, for the app to offer.
        let mut health = health;
        if health.id == "opencode" {
            health.supported = ftll_opencode::http::supported_versions()
                .into_iter()
                .map(str::to_owned)
                .collect();
        }
        Some(health)
    }
}

// Fleet UI
/// How long the heartbeat waits for the backend to say its version.
const BACKEND_PROBE: Duration = Duration::from_secs(3);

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
            // Self-update (U6): the build, so the commander can tell it from its own.
            software: ftll_link::build::software().into(),
            load: self.load().await,
            // Fleet UI
            backend: self.backend().await,
            // Build hosts and device mirrors (F1): what is known now; a notice follows a change.
            labels: {
                self.labels = crate::fleet::cached();
                self.labels.clone()
            },
            // Fleet roles (F1)
            fleet: self.server.fleet.clone(),
        };
        match link.request::<_, Reply>(&Uplink::Register(registration)).await? {
            Reply::Accepted => {
                tracing::info!(commander = %welcome.name, peer = %link.remote().peer, "registered with the commander");
                // Self-update (U6): a watchdog waiting on this build knows it came back.
                if let Some(update) = &self.server.update {
                    update.registered();
                }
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
        // Where the commander is now, for the next dial: asked beside serving, since the
        // commander answers uplink requests only once it is reading this link's feed.
        if let Some(iroh) = self.iroh.clone() {
            let link = link.clone();
            tokio::spawn(async move { iroh.refresh(&link).await });
        }
        let heartbeat = async {
            let mut tick = tokio::time::interval(self.heartbeat);
            tick.tick().await;
            loop {
                tick.tick().await;
                if link.notify(&UplinkNotice::Load(self.load().await)).is_err() {
                    return;
                }
                // Fleet UI
                if let Some(health) = self.backend().await
                    && link.notify(&UplinkNotice::Backend(health)).is_err()
                {
                    return;
                }
            }
        };
        // Build hosts and device mirrors (F1): labels again every so often, sent when they change.
        let labels = async {
            let mut sent = self.labels.clone();
            loop {
                let now = crate::fleet::fresh(crate::fleet::REDETECT).await;
                if now != sent {
                    if link
                        .notify(&UplinkNotice::Labels { labels: now.clone() })
                        .is_err()
                    {
                        return;
                    }
                    sent = now;
                }
                // Baku (B1): an install that ends is looked for at once.
                let mut tools = crate::baku::auto::states();
                tokio::select! {
                    () = tokio::time::sleep(crate::fleet::REDETECT) => {}
                    _ = tools.changed() => {}
                }
            }
        };
        // Baku (B1): where the tools this machine installs itself stand, sent as that changes.
        let tools = async {
            let mut states = crate::baku::auto::states();
            loop {
                let now = states.borrow_and_update().clone();
                if !now.is_empty() && link.notify(&UplinkNotice::Tools { tools: now }).is_err() {
                    return;
                }
                if states.changed().await.is_err() {
                    std::future::pending::<()>().await;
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
            () = labels => {}
            () = tools => {}
        }
    }
}

// SSH bootstrap (P2)
/// Registers with the commander on the other end of `stream` (this process's stdin and stdout,
/// when a commander started `ftll satellite --stdio` over SSH) and serves it until the link ends.
/// The commander trusts the link as the SSH user that started this process, so it carries no
/// credential, and there is nothing to dial again: the commander opens a new session instead.
pub async fn run_stream<B: Backend>(server: Arc<Server<B>>, stream: Stream) -> Result<(), LinkError> {
    let (link, incoming, welcome) = Link::dial(stream, link_config(&server)).await?;
    let mut session = Commander {
        server,
        heartbeat: HEARTBEAT,
        iroh: None,
        labels: Vec::new(),
    };
    session.resume(&link, &welcome, None).await?;
    session.serve(link.clone(), incoming).await;
    match link.error() {
        Some(LinkError::Closed(reason))
            if reason.starts_with("the other side said goodbye")
                || reason.starts_with("the other side hung up") =>
        {
            Ok(())
        }
        Some(error) => Err(error),
        None => Ok(()),
    }
}

/// This side of the uplink.
pub fn link_config<B: Backend>(server: &Server<B>) -> LinkConfig {
    let mut config = LinkConfig::new(Role::Satellite, server.machine.as_str());
    config.software = Some(ftll_link::build::software().into());
    // The commander's snapshots never come this way, but its requests may be large: a message's
    // attachments travel inline in its command (composer).
    config.max_frame = u32::try_from(ftll_protocol::composer::MAX_FRAME_BYTES)
        .unwrap_or(u32::MAX)
        .max(ftll_protocol::link::MAX_FRAME);
    config
}

// Trust
/// Where the commander is and how this satellite proves itself: see [`crate::trust`].
#[derive(Clone)]
pub struct Target {
    /// `host:port`, or the commander's key over iroh.
    pub addr: String,
    /// The commander's address pinned to its certificate, for TLS pairings.
    pub pin: Option<Pinned>,
    /// `Hello.auth`: a device token, or the local token on this machine.
    pub auth: Option<String>,
    /// Dial the commander by its iroh key instead.
    pub iroh: Option<Iroh>,
}

/// How this satellite reaches its commander over iroh.
#[derive(Clone)]
pub struct Iroh {
    pub target: IrohTarget,
    /// This device's key, which the commander bound it to when it paired.
    pub secret: SecretKey,
    /// The data folder whose `commander.json` keeps the commander's latest relay and addresses.
    pub dir: std::path::PathBuf,
}

/// Dials the commander by key over one iroh endpoint, which follows this machine across network
/// changes. Each link refreshes where the commander is ([`IrohUplink::refresh`]); a new relay
/// rebinds the endpoint on the next dial.
pub struct IrohUplink {
    secret: SecretKey,
    target: std::sync::Mutex<IrohTarget>,
    endpoint: tokio::sync::Mutex<Option<(RelayHint, Endpoint)>>,
    dir: std::path::PathBuf,
}

impl IrohUplink {
    pub fn new(iroh: Iroh) -> Self {
        Self {
            secret: iroh.secret,
            target: std::sync::Mutex::new(iroh.target),
            endpoint: tokio::sync::Mutex::new(None),
            dir: iroh.dir,
        }
    }

    fn target(&self) -> IrohTarget {
        self.target.lock().expect("target lock").clone()
    }

    /// Asks the commander how to reach it now, and keeps the answer for the next dial and in
    /// `commander.json`.
    async fn refresh(&self, link: &Link) {
        let Ok(Reply::Reach { target: Some(text) }) = link.request::<_, Reply>(&Uplink::Reach).await else {
            return;
        };
        let Ok(Join::IrohAsk(fresh)) = text.parse::<Join>() else {
            return;
        };
        let current = self.target();
        if fresh.id != current.id || (fresh.relay == current.relay && fresh.addrs == current.addrs) {
            return;
        }
        tracing::info!(relay = %fresh.relay, addrs = ?fresh.addrs, "the commander moved; keeping its new address");
        *self.target.lock().expect("target lock") = fresh.clone();
        let dir = self.dir.clone();
        let saved = tokio::task::spawn_blocking(move || {
            let Some(mut joined) = Joined::load(&dir)? else {
                return Ok(());
            };
            joined.relay = Some(fresh.relay.to_string());
            joined.addrs = fresh.addrs.iter().map(ToString::to_string).collect();
            joined.save(&dir)
        })
        .await;
        if let Ok(Err(error)) = saved {
            tracing::warn!(%error, "could not save the commander's new address");
        }
    }
}

/// [`IrohUplink`] shared between the reconnect loop and the session.
#[derive(Clone)]
struct Shared(Arc<IrohUplink>);

impl Dialer for Shared {
    async fn dial(&self) -> std::io::Result<Stream> {
        let uplink = &self.0;
        let target = uplink.target();
        let endpoint = {
            let mut slot = uplink.endpoint.lock().await;
            match slot.as_ref() {
                Some((relay, endpoint)) if *relay == target.relay && !endpoint.is_closed() => {
                    endpoint.clone()
                }
                _ => {
                    if let Some((_, old)) = slot.take() {
                        old.close().await;
                    }
                    let endpoint = ftll_link::iroh::bind(target.options(uplink.secret.clone())).await?;
                    *slot = Some((target.relay.clone(), endpoint.clone()));
                    endpoint
                }
            }
        };
        IrohDialer::new(endpoint, target.addr()).dial().await
    }

    fn describe(&self) -> String {
        format!("iroh:{}", self.0.target().id.fmt_short())
    }
}

/// The credential and key are secrets: debug output leaves them out.
impl std::fmt::Debug for Target {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Target")
            .field("addr", &self.addr)
            .field("pin", &self.pin)
            .field("iroh", &self.iroh.as_ref().map(|iroh| iroh.target.clone()))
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
            iroh: None,
        }
    }
}

impl From<std::net::SocketAddr> for Target {
    fn from(addr: std::net::SocketAddr) -> Self {
        addr.to_string().into()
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
    if let Some(iroh) = target.iroh.clone() {
        let uplink = Arc::new(IrohUplink::new(iroh));
        return run_session(
            server,
            Shared(uplink.clone()),
            auth,
            heartbeat,
            Some(uplink),
            shutdown,
        )
        .await;
    }
    match target.pin {
        Some(routes) => run_over(server, routes, auth, heartbeat, shutdown).await,
        None => run_over(server, TcpDialer::new(target.addr), auth, heartbeat, shutdown).await,
    }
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
    run_session(server, dialer, auth, heartbeat, None, shutdown).await
}

async fn run_session<B: Backend, D: Dialer>(
    server: Arc<Server<B>>,
    dialer: D,
    auth: Option<String>,
    heartbeat: Duration,
    iroh: Option<Arc<IrohUplink>>,
    shutdown: impl Future<Output = ()>,
) -> Stopped {
    let mut config = link_config(&server);
    config.auth = auth;
    let mut session = Commander {
        server,
        heartbeat,
        iroh,
        labels: Vec::new(),
    };
    let commander = dialer.describe();
    let stopped = Reconnect::new(dialer, config)
        .run(&mut session, &Cursor::new(), shutdown)
        .await;
    if let Stopped::Refused(refusal) = &stopped {
        tracing::error!(%commander, %refusal, "the commander refused this satellite");
        // Auto-updates (U7): the commander moved to a newer protocol. Take its release, which
        // speaks it, and start again on it.
        if refusal.code == ftll_protocol::link::RefusalCode::Version
            && let Some(updater) = session.server.update.clone()
            && let Some(theirs) = refusal.software.as_deref().and_then(ftll_release::version_of)
            && ftll_release::Version::parse(ftll_link::build::version()).is_ok_and(|ours| theirs > ours)
        {
            let tag = ftll_release::tag_of(&theirs);
            tracing::info!(%tag, "taking the commander's release to speak its protocol");
            let taken = match updater.begin() {
                Ok(busy) => match updater.take_release(&busy, None, &tag).await {
                    // A watchdog that doesn't start is logged by `restart`; the old build is back.
                    Ok(()) => updater.restart(&busy),
                    Err(error) => Err(error),
                },
                Err(error) => Err(error),
            };
            match taken {
                Ok(()) => std::process::exit(0),
                Err(error) => tracing::error!(%error, %tag, "couldn't take the commander's release"),
            }
        }
        // BYOK (K1): a credential the commander no longer takes (a revoked device): this machine
        // is no longer its, so it keeps none of its accounts.
        if refusal.code == ftll_protocol::link::RefusalCode::Auth
            && let Some(credentials) = &session.server.credentials
            && let Err(error) = credentials.forget_all().await
        {
            tracing::error!(%error, "could not forget the commander's accounts");
        }
    }
    stopped
}
