//! The commander's listener: one port for clients and satellites, told apart by `Hello.role`.
//!
//! - [`clients`]: apps. Shell and thread subscriptions are served from the mirrors; commands go
//!   through the [`router`].
//! - [`router`]: carries a client's command to the satellite that runs it, or queues it in the
//!   outbox, and delivers queued commands when their machine is back.
//! - [`satellites`]: a satellite's link: registration, the replication feed into its mirror,
//!   heartbeats, live items relayed to clients, and going offline.
//! - [`subscriptions`]: following the commander's log and the mirrors for clients.
//!
//! All durable state lives in [`Core`], behind one lock, on the blocking pool. The satellites'
//! links live beside it in a map of their own, so routing a command never waits on the core. A
//! satellite's link holds a [`Generation`]; only the newest link of a machine feeds its mirror,
//! carries its commands or takes it offline, so two links of one machine (a reconnect before the
//! old link is noticed dead) never interleave.

mod clients;
// Files panel
// MCP for everything: streams read once for agents' tools.
pub(crate) mod agents;
mod files;
// Fleet UI
mod fleet;
pub mod router;
mod satellites;
mod subscriptions;
// Hub core: hub subscribers send on the same path.
pub(crate) use subscriptions::{BACKED_UP, send as send_stream};
// terminal
mod terminals;
// Build hosts and device mirrors (F1)
mod screens;

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ftll_link::transport::tcp::TcpListener;
use ftll_link::{Link, LinkConfig, LinkError, Stream};
use ftll_protocol::link::Role;
use ftll_protocol::{LogId, MachineId, RequestId, StreamItem};
use tokio::sync::{mpsc, watch};

use crate::auth::Trust;
use crate::core::{Core, Generation};

/// This build, as the handshake names it.
pub const SOFTWARE: &str = concat!("ftll ", env!("CARGO_PKG_VERSION"));

/// How often queued commands whose time ran out are expired.
const SWEEP: Duration = Duration::from_secs(10);

/// Everything behind the commander's lock.
pub(crate) struct Inner {
    pub core: Core,
}

/// Live items a satellite sends on its link for relays to clients, by the satellite-side
/// subscription id. Emptied when the link ends, which ends every relay's channel.
pub(crate) type Relays = Arc<Mutex<HashMap<RequestId, mpsc::UnboundedSender<StreamItem>>>>;

/// An online machine's newest link.
#[derive(Clone)]
pub(crate) struct Linked {
    pub generation: Generation,
    pub link: Link,
    pub relays: Relays,
}

pub struct Commander {
    inner: Arc<Mutex<Inner>>,
    /// Each online machine's newest link.
    links: Mutex<HashMap<MachineId, Linked>>,
    /// Bumped whenever a machine's link comes or goes.
    links_changed: watch::Sender<u64>,
    /// Bumped after every batch mirrored, for commands waiting to read their own writes.
    ingested: watch::Sender<u64>,
    /// One delivery of queued commands at a time per machine, so they go in order.
    deliveries: Mutex<HashMap<MachineId, Arc<tokio::sync::Mutex<()>>>>,
    /// A test seam (feature `test-seams`, never in a build people run): while set, a delivery the
    /// machine answered waits for a permit before it is recorded.
    #[cfg(feature = "test-seams")]
    record_gate: Mutex<Option<Arc<tokio::sync::Semaphore>>>,
    /// `ftll up`'s own satellite, and whether it has linked since this commander started: until
    /// it has, a command for it waits for it to start instead of failing.
    home: Option<MachineId>,
    home_seen: AtomicBool,
    log: LogId,
    name: String,
    // Trust
    trust: Arc<Trust>,
    /// The iroh endpoint and relay, once `listen_and_serve` starts them.
    network: std::sync::OnceLock<Arc<crate::network::Network>>,
    // Dogfood follow-ups (F3)
    /// Where it listens, and changes to it, once `listen_and_serve` binds.
    reach: std::sync::OnceLock<Arc<crate::reach::Reach>>,
    // Agent tools
    tools: crate::tools::Tools,
    // Loadouts
    loadouts: crate::loadout::Loadouts,
    // Executor
    executor: Arc<crate::executor::Executor>,
    catalog: crate::catalog::Catalog,
    // Fleet UI
    fleet: crate::fleet::Live,
    // Hub core
    hub: crate::hub::Signal,
    /// The hubs' last snapshot, shared by every client watching them (Q2).
    hub_shared: crate::hub::Shared,
    // Outbox and the decision queue
    queue: crate::hub::Signal,
    // BYOK (K1)
    credentials: crate::credentials::Live,
    // Thread extras (U4)
    searches: crate::search::Searches,
    // Agents' visuals (V1)
    visuals: crate::visual::Visuals,
    pub(crate) shares: crate::hub::artifact::share::Shares,
    // SSH bootstrap (P2)
    ssh: crate::ssh::Ssh,
    // Export, import, backup (P3)
    backups: crate::backup::Live,
    // Thread transfer (H9)
    transfers: crate::transfer::Runs,
    // Builds (F2)
    builds: crate::build::Live,
    // Portable secrets (K2)
    secrets: crate::secrets::Secrets,
    // Boat machines (V1)
    provision: crate::provision::Provision,
    // Auto-updates (U7)
    releases: crate::release::Live,
    // Repos, not folders (G1)
    repos: crate::repos::Repos,
}

fn lock<T>(inner: &Mutex<T>) -> MutexGuard<'_, T> {
    inner.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Commander {
    // Portable secrets (K2)
    /// The secret store secrets kept by reference resolve in. Every call on it blocks.
    pub fn secrets(&self) -> Arc<dyn ftll_secrets::SecretStore> {
        self.secrets.store()
    }

    /// Makes `store` the commander's secret store, for tests. Not saved: the operator's choice
    /// goes through `secret.use_store`.
    pub fn set_secrets(&self, store: Arc<dyn ftll_secrets::SecretStore>) {
        self.secrets.set(ftll_protocol::secret::Store::Keychain, store);
    }

    /// The store's state: the overview, switching stores, setting and removing.
    pub fn secrets_state(&self) -> &crate::secrets::Secrets {
        &self.secrets
    }

    // Repos, not folders (G1)
    /// The commander's mirrors and its GitHub client.
    pub fn repos(&self) -> &crate::repos::Repos {
        &self.repos
    }

    // Boat machines (V1)
    /// Machines rented from Boat.
    pub fn provision(&self) -> &crate::provision::Provision {
        &self.provision
    }

    // Export, import, backup (P3)
    pub fn backups(&self) -> &crate::backup::Live {
        &self.backups
    }

    // Auto-updates (U7)
    pub fn releases(&self) -> &crate::release::Live {
        &self.releases
    }

    // Thread extras (U4)
    /// The newest search on each client's channel.
    pub fn searches(&self) -> &crate::search::Searches {
        &self.searches
    }

    /// Opens the commander's data in `dir` (finishing anything a crash left) as `name`.
    pub async fn open(dir: &Path, name: impl Into<String>) -> std::io::Result<Arc<Self>> {
        Self::open_with(dir, name, None).await
    }

    /// As [`Commander::open`], with `home`, the satellite running beside it (`ftll up`), as the
    /// machine new projects and threads go to by default.
    pub async fn open_with(
        dir: &Path,
        name: impl Into<String>,
        home: Option<MachineId>,
    ) -> std::io::Result<Arc<Self>> {
        let dir = dir.to_owned();
        let data = dir.clone();
        let at_home = home.clone();
        let (core, trust, provision, secrets) = tokio::task::spawn_blocking(move || {
            let mut core = Core::open(&dir).map_err(std::io::Error::other)?;
            crate::chief::decide::recover(&mut core)
                .inspect_err(|error| tracing::error!(%error, "could not recover interrupted decisions"))
                .map_err(std::io::Error::other)?;
            core.set_home(at_home);
            let trust = Trust::open(&dir, &dir.join(crate::core::DATABASE))?;
            // Boat machines (V1): its ledger, on the database the core just brought up to date.
            let provision = crate::provision::Provision::open(&dir)?;
            // A crash mid-upload leaves a staged file behind; one commander per folder, so none is
            // in use now.
            crate::blobs::Blobs::new(dir.join(crate::blobs::FOLDER)).sweep_staged()?;
            // Portable secrets (K2): the store the operator chose.
            let secrets = crate::secrets::chosen(core.conn()).map_err(std::io::Error::other)?;
            Ok::<_, std::io::Error>((core, trust, provision, secrets))
        })
        .await
        .map_err(std::io::Error::other)??;
        let core_log = &core.log().clone();
        let hub = core.hub_signal().clone();
        let queue = core.queue_signal().clone();
        let log = core.log().clone();
        let inner = Arc::new(Mutex::new(Inner { core }));
        let name = name.into();
        let commander = Arc::new(Self {
            trust,
            log,
            // Portable secrets (K2)
            secrets: crate::secrets::Secrets::new(&data, secrets, inner.clone(), &name),
            inner,
            links: Mutex::new(HashMap::new()),
            links_changed: watch::channel(0).0,
            ingested: watch::channel(0).0,
            deliveries: Mutex::new(HashMap::new()),
            #[cfg(feature = "test-seams")]
            record_gate: Mutex::new(None),
            home,
            home_seen: AtomicBool::new(false),
            name,
            network: std::sync::OnceLock::new(),
            reach: std::sync::OnceLock::new(),
            tools: crate::tools::Tools::default(),
            loadouts: crate::loadout::Loadouts::new(&data, core_log),
            executor: Arc::new(crate::executor::Executor::new(&data)),
            catalog: crate::catalog::Catalog::default(),
            // Thread extras (U4)
            searches: crate::search::Searches::default(),
            fleet: crate::fleet::Live::default(),
            hub,
            hub_shared: crate::hub::Shared::default(),
            queue,
            credentials: crate::credentials::Live::default(),
            // Agents' visuals (V1): renders go to the commander's blobs, beside skill files.
            shares: Default::default(),
            visuals: crate::visual::Visuals::new(crate::blobs::Blobs::new(data.join(crate::blobs::FOLDER))),
            // SSH bootstrap (P2)
            ssh: crate::ssh::Ssh::new(&data),
            // Export, import, backup (P3)
            backups: crate::backup::Live::new(&data),
            // Thread transfer (H9)
            transfers: crate::transfer::Runs::new(&data),
            // Builds (F2)
            builds: crate::build::Live::new(&data),
            // Boat machines (V1)
            provision,
            // Auto-updates (U7)
            releases: crate::release::Live::default(),
            // Repos, not folders (G1)
            repos: crate::repos::Repos::new(&data),
        });
        // The FTLL Vault (K3): keychain secrets copied in, off the async workers.
        #[cfg(unix)]
        {
            let migrating = commander.clone();
            joined(tokio::task::spawn_blocking(move || {
                let (copied, left) = migrating.secrets_state().migrate();
                if copied > 0 || !left.is_empty() {
                    tracing::info!(copied, left = left.len(), "secrets copied into the FTLL Vault");
                }
            }))
            .await;
        }
        // A migration marker can precede its alias. Don't serve requests until both migrations
        // have finished, or the first request could see the wrong store on a restart.
        crate::secrets::delivery::migrate(&commander).await;
        // Repos, not folders (G1): the GitHub client's token, read through the commander.
        commander
            .repos
            .github
            .set_token(crate::repos::token(Arc::downgrade(&commander)));
        // The disposable desktop test runs a separate ftll up process. Its
        // loopback fixture must never see a real credential.
        #[cfg(feature = "test-seams")]
        if let Ok(port) = std::env::var("FTLL_TEST_GITHUB_PORT") {
            let port = port.parse::<u16>().expect("local GitHub fixture port");
            commander.repos.github.point_at(
                &format!("http://127.0.0.1:{port}"),
                Arc::new(|| Some("fixture".into())),
            );
        }
        tokio::spawn(router::sweep(Arc::downgrade(&commander), SWEEP));
        // Hub core: the wake loop.
        tokio::spawn(crate::hub::run(Arc::downgrade(&commander)));
        // Named swarms (H7): the captains' wake loop.
        tokio::spawn(crate::captain::run(Arc::downgrade(&commander)));
        // Autopilot (AP1)
        tokio::spawn(crate::autopilot::delivery::drive(Arc::downgrade(&commander)));
        tokio::spawn(crate::autopilot::run_work(Arc::downgrade(&commander)));
        tokio::spawn(crate::autopilot::drive(Arc::downgrade(&commander)));
        // The Chief of Staff (C1): approved decisions run, once each, as they are answered (and
        // after a restart).
        tokio::spawn(crate::chief::decide::drive(Arc::downgrade(&commander)));
        // Batches (H10): their placement, retries and settling.
        tokio::spawn(crate::swarm::run(Arc::downgrade(&commander)));
        // Automations: the scheduler.
        tokio::spawn(crate::scheduler::run(Arc::downgrade(&commander)));
        // Outbox and the decision queue: answers on their way to their machines.
        tokio::spawn(crate::queue::run(Arc::downgrade(&commander)));
        // Slack (N3): idle until enabled in Notifications.
        tokio::spawn(crate::slack::run(Arc::downgrade(&commander)));
        // Board: lease expiry and mention notices.
        tokio::spawn(crate::hub::board::run(Arc::downgrade(&commander)));
        // Export, import, backup (P3): the nightly backup.
        tokio::spawn(crate::backup::run(Arc::downgrade(&commander)));
        tokio::spawn(crate::repos::refresh_recent(Arc::downgrade(&commander)));
        // S5: renders no one has asked for in a week.
        tokio::spawn(crate::visual::collect_every(
            Arc::downgrade(&commander),
            crate::visual::COLLECT_EVERY,
        ));
        // Executor: its gateway first, so entries registered with it answer once it runs.
        crate::catalog::start(&commander).await;
        let starting = commander.clone();
        tokio::spawn(async move { crate::executor::Executor::start(&starting).await });
        // SSH bootstrap (P2): machines linked over SSH sessions, opened again.
        crate::ssh::start(&commander);
        // Thread transfer (H9): moves a restart cut short go on.
        tokio::spawn(crate::transfer::resume(commander.clone()));
        // Builds (F2): placement, and builds a restart left placed.
        tokio::spawn(crate::build::run(Arc::downgrade(&commander)));
        // Build hosts and device mirrors (F1): leases settle and renew, and a crash's are finished.
        tokio::spawn(crate::devices::run(Arc::downgrade(&commander)));
        // Boat machines (V1): the driver, then reconcile and refresh.
        crate::provision::start(&commander);
        // Auto-updates (U7): the channel's releases, and the fleet following the commander.
        crate::release::restore(&commander).await;
        tokio::spawn(crate::release::run(Arc::downgrade(&commander)));
        Ok(commander)
    }

    pub fn log(&self) -> &LogId {
        &self.log
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Who may link: the certificate, the local token and the devices.
    pub fn trust(&self) -> &Arc<Trust> {
        &self.trust
    }

    /// The iroh endpoint and relay, while they run.
    pub fn network(&self) -> Option<Arc<crate::network::Network>> {
        self.network.get().cloned()
    }

    pub(crate) fn set_network(&self, network: Arc<crate::network::Network>) {
        let _ = self.network.set(network);
    }

    // Dogfood follow-ups (F3)
    /// Where it listens and who can reach it, once it listens.
    pub fn reach(&self) -> Option<Arc<crate::reach::Reach>> {
        self.reach.get().cloned()
    }

    pub(crate) fn set_reach(&self, reach: Arc<crate::reach::Reach>) {
        let _ = self.reach.set(reach);
    }

    /// Every live link: satellites', and paired apps'.
    pub fn live_links(&self) -> Vec<Link> {
        let mut links: Vec<Link> = lock(&self.links)
            .values()
            .map(|linked| linked.link.clone())
            .filter(|link| !link.is_closed())
            .collect();
        links.extend(
            self.trust
                .live_links()
                .into_iter()
                .filter(|link| link.remote().role == Role::Client),
        );
        links
    }

    /// How `machine`'s link travels now, while it is online.
    pub fn route_of(&self, machine: &MachineId) -> Option<ftll_protocol::machine::Route> {
        let linked = self.linked(machine)?;
        (!linked.link.is_closed()).then(|| crate::network::route(&linked.link, self.network().as_deref()))
    }

    pub fn home(&self) -> Option<&MachineId> {
        self.home.as_ref()
    }

    /// The agent tools this commander runs.
    pub fn tools(&self) -> &crate::tools::Tools {
        &self.tools
    }

    /// Loadouts: config pushed to satellites, and the blobs skills live in.
    // BYOK (K1)
    pub fn credentials(&self) -> &crate::credentials::Live {
        &self.credentials
    }

    pub fn loadouts(&self) -> &crate::loadout::Loadouts {
        &self.loadouts
    }

    /// Agents' visuals (V1).
    pub fn visuals(&self) -> &crate::visual::Visuals {
        &self.visuals
    }

    // SSH bootstrap (P2)
    /// Adds over SSH, and the machines linked over SSH sessions.
    pub fn ssh(&self) -> &crate::ssh::Ssh {
        &self.ssh
    }

    /// Serves a satellite's link that came over an SSH session this commander opened to
    /// `machine` ([`crate::ssh::link`]): trusted as the SSH user, and only as `machine`.
    pub(crate) async fn serve_ssh(
        self: Arc<Self>,
        link: Link,
        incoming: ftll_link::Incoming,
        hello: ftll_protocol::link::Hello,
        machine: MachineId,
    ) -> Result<(), LinkError> {
        satellites::serve(self, link, incoming, hello, Some(machine.0)).await
    }

    /// Executor: the one MCP server, run or reached from here.
    pub fn executor(&self) -> &crate::executor::Executor {
        &self.executor
    }

    pub(crate) fn executor_arc(&self) -> &Arc<crate::executor::Executor> {
        &self.executor
    }

    /// The MCP catalog's live state: its gateway.
    pub fn catalog(&self) -> &crate::catalog::Catalog {
        &self.catalog
    }

    // Thread transfer (H9)
    /// Moves going, and the signal thread subscriptions follow a moved thread by.
    pub(crate) fn transfers(&self) -> &crate::transfer::Runs {
        &self.transfers
    }

    // Builds (F2)
    /// Builds' signal, drivers, blobs and logs.
    pub fn builds(&self) -> &crate::build::Live {
        &self.builds
    }

    /// Runs `f` on the state, under the lock, on the blocking pool.
    pub(crate) async fn with<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Inner) -> T + Send + 'static,
    ) -> T {
        let inner = self.inner.clone();
        joined(tokio::task::spawn_blocking(move || f(&mut lock(&inner)))).await
    }

    /// Reads the core, for tests and checks.
    pub async fn read<T: Send + 'static>(&self, f: impl FnOnce(&Core) -> T + Send + 'static) -> T {
        self.with(move |inner| f(&inner.core)).await
    }

    // The fleet map (V2)
    /// Each online machine with its newest link.
    pub(crate) fn linked_machines(&self) -> Vec<(MachineId, u64, Link)> {
        lock(&self.links)
            .iter()
            .filter(|(_, linked)| !linked.link.is_closed())
            .map(|(machine, linked)| (machine.clone(), linked.generation.0, linked.link.clone()))
            .collect()
    }

    /// `machine`'s newest link, while it is online.
    pub(crate) fn linked(&self, machine: &MachineId) -> Option<Linked> {
        lock(&self.links).get(machine).cloned()
    }

    /// Whether `machine` is linked now.
    pub fn is_online(&self, machine: &MachineId) -> bool {
        self.linked(machine)
            .is_some_and(|linked| !linked.link.is_closed())
    }

    // Fleet UI
    /// Load history and backend health, and the signal fleet subscribers wait on.
    pub fn fleet(&self) -> &crate::fleet::Live {
        &self.fleet
    }

    // Hub core
    /// Bumped whenever a hub may look different.
    pub fn hub_signal(&self) -> &crate::hub::Signal {
        &self.hub
    }

    /// The hubs' last snapshot, shared by every client watching them.
    pub fn hub_shared(&self) -> &crate::hub::Shared {
        &self.hub_shared
    }

    // Outbox and the decision queue
    /// Bumped whenever the decision queue may look different.
    pub fn queue_signal(&self) -> &crate::hub::Signal {
        &self.queue
    }

    /// Told whenever a machine's link comes or goes.
    pub(crate) fn link_changes(&self) -> watch::Receiver<u64> {
        self.links_changed.subscribe()
    }

    /// Told after every mirrored batch.
    pub(crate) fn ingests(&self) -> watch::Receiver<u64> {
        self.ingested.subscribe()
    }

    pub(crate) fn mirrored(&self) {
        self.ingested.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// Makes `link` the newest of `machine`, closing an older one, unless a newer one is there.
    fn add_link(&self, machine: &MachineId, generation: Generation, link: Link) {
        {
            let mut links = lock(&self.links);
            if links
                .get(machine)
                .is_some_and(|known| known.generation.0 > generation.0)
            {
                link.close("the machine linked again");
                return;
            }
            let linked = Linked {
                generation,
                link,
                relays: Relays::default(),
            };
            if let Some(old) = links.insert(machine.clone(), linked) {
                old.link.close("the machine linked again");
                lock(&old.relays).clear();
            }
        }
        if self.home.as_ref() == Some(machine) {
            self.home_seen.store(true, Ordering::SeqCst);
        }
        self.links_changed.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// `machine`'s link `generation` ended. Ends the relays riding it.
    fn remove_link(&self, machine: &MachineId, generation: Generation) {
        let removed = {
            let mut links = lock(&self.links);
            match links.get(machine) {
                Some(known) if known.generation == generation => links.remove(machine),
                _ => None,
            }
        };
        if let Some(removed) = removed {
            lock(&removed.relays).clear();
            self.links_changed.send_modify(|n| *n = n.wrapping_add(1));
        }
    }

    /// Whether the home satellite has linked since this commander started.
    pub(crate) fn home_seen(&self) -> bool {
        self.home_seen.load(Ordering::SeqCst)
    }

    /// The lock one machine's deliveries take turns on. A test holds it to keep a machine's
    /// queued commands from going while the machine is online.
    #[doc(hidden)]
    pub fn delivery_lock(&self, machine: &MachineId) -> Arc<tokio::sync::Mutex<()>> {
        lock(&self.deliveries).entry(machine.clone()).or_default().clone()
    }

    /// Holds every answered delivery before it is recorded, one permit each, until the test adds
    /// permits to the gate this returns.
    #[cfg(feature = "test-seams")]
    #[doc(hidden)]
    pub fn hold_delivery_records(&self) -> Arc<tokio::sync::Semaphore> {
        let gate = Arc::new(tokio::sync::Semaphore::new(0));
        *lock(&self.record_gate) = Some(gate.clone());
        gate
    }

    /// Waits at the gate [`Commander::hold_delivery_records`] set, if a test set one.
    pub(crate) async fn before_delivery_record(&self) {
        #[cfg(feature = "test-seams")]
        {
            let gate = lock(&self.record_gate).clone();
            if let Some(gate) = gate
                && let Ok(permit) = gate.acquire().await
            {
                permit.forget();
            }
        }
    }

    /// This side of every link: the commander, naming itself and its log.
    pub(crate) fn link_config(&self) -> LinkConfig {
        let mut config = LinkConfig::new(Role::Commander, self.name.as_str());
        config.software = Some(ftll_link::build::software().into());
        config.machine = Some(MachineId(self.name.clone()));
        config.log = Some(self.log.clone());
        // A message's attachments travel inline in its command (composer), which the commander
        // routes on to its machine.
        config.max_frame = config
            .max_frame
            .max(u32::try_from(ftll_protocol::composer::MAX_FRAME_BYTES).unwrap_or(u32::MAX));
        config
    }

    /// Accepts links until the listener fails. Pairing links name the listener's address unless
    /// [`Trust::advertise`] set another.
    pub async fn serve(self: Arc<Self>, listener: impl Into<TcpListener>) -> std::io::Result<()> {
        let listener = listener.into();
        if self.trust.advertised().is_none() {
            let addr = listener.local_addr()?;
            let warning = addr
                .ip()
                .is_loopback()
                .then(|| crate::listen::LOOPBACK_ONLY.to_owned());
            let endpoint = ftll_link::pairing::Endpoint {
                host: addr.ip().to_string(),
                port: addr.port(),
            };
            self.trust.advertise(endpoint, warning);
        }
        loop {
            let stream = listener.accept().await?;
            self.clone().spawn_connection(stream);
        }
    }

    /// Serves `stream` on a task of its own.
    pub fn spawn_connection(self: Arc<Self>, stream: Stream) {
        tokio::spawn(async move {
            let peer = stream.peer.clone();
            if let Err(error) = self.connection(stream).await {
                tracing::debug!(%peer, %error, "link ended with an error");
            }
        });
    }

    /// Serves one link on a byte stream until it closes: TLS if the dialer starts it, then the
    /// handshake, where the trust admits it as its owner or a paired device.
    pub async fn connection(self: Arc<Self>, stream: Stream) -> Result<(), LinkError> {
        let (stream, admission) = self
            .trust
            .secure(stream)
            .await
            .map_err(|error| LinkError::closed(format!("opening the link: {error}")))?;
        // Automations: a webhook's POST comes to the same port; a link's first byte never looks
        // like one. In process there are no webhooks.
        if crate::auth::Origin::of(&stream.peer) != crate::auth::Origin::Memory {
            let (http, stream) = crate::scheduler::hook::sniff(stream)
                .await
                .map_err(|error| LinkError::closed(format!("opening the link: {error}")))?;
            if http {
                // MCP for everything: `/mcp` rides the same port; it needs to know about TLS.
                let secure = admission.secure();
                return crate::scheduler::hook::serve(self, stream, secure)
                    .await
                    .map_err(|error| LinkError::closed(format!("a webhook: {error}")));
            }
            return self.admitted(stream, admission).await;
        }
        self.admitted(stream, admission).await
    }

    /// Serves one link over iroh from `remote`, whose key QUIC proved. The gate already refused
    /// revoked keys before this.
    pub async fn connection_iroh(
        self: Arc<Self>,
        stream: Stream,
        remote: ftll_link::iroh::EndpointId,
    ) -> Result<(), LinkError> {
        let admission = self.trust.admission_iroh(remote);
        self.admitted(stream, admission).await
    }

    async fn admitted(
        self: Arc<Self>,
        stream: Stream,
        admission: crate::auth::Admission,
    ) -> Result<(), LinkError> {
        let (link, incoming, accepted) = Link::accept(stream, self.link_config(), &admission).await?;
        // Kept with its device until the link ends, so revoking the device closes it.
        let Some(_attached) = self.trust.attach(&accepted.identity, &link).await else {
            return Ok(());
        };
        let identity = accepted.identity;
        match identity.role() {
            Role::Satellite => {
                let bound = identity.machine().map(str::to_owned);
                satellites::serve(self, link, incoming, accepted.hello, bound).await
            }
            Role::Client => clients::serve(self, link, incoming, identity).await,
            // Refused by the admission.
            Role::Commander => Ok(()),
        }
    }
}

/// A goodbye or hang-up is how links normally end.
fn closed_cleanly(error: &LinkError) -> bool {
    match error {
        LinkError::Closed(reason) => {
            reason.starts_with("the other side said goodbye") || reason.starts_with("the other side hung up")
        }
        _ => false,
    }
}

/// Awaits a blocking task, re-raising its panic. A blocking task is only cancelled when its runtime
/// shuts down before the task starts, and then the waiter, on that same runtime, is about to be
/// dropped too: it waits for that instead of panicking on a worker or running on with a made-up
/// result that could be written somewhere.
async fn joined<T>(task: tokio::task::JoinHandle<T>) -> T {
    match task.await {
        Ok(value) => value,
        Err(error) => match error.try_into_panic() {
            Ok(panic) => std::panic::resume_unwind(panic),
            Err(_cancelled) => {
                tracing::debug!("a blocking task was cancelled: the runtime is shutting down");
                std::future::pending().await
            }
        },
    }
}

#[cfg(test)]
mod joined_tests {
    use futures_util::FutureExt;

    /// A cancelled task (the runtime shutting down; here an abort) leaves its waiter pending
    /// instead of panicking in `JoinError::into_panic`.
    #[tokio::test]
    async fn a_cancelled_task_leaves_its_waiter_pending() {
        let task = tokio::spawn(std::future::pending::<()>());
        task.abort();
        while !task.is_finished() {
            tokio::task::yield_now().await;
        }
        let mut waiter = std::pin::pin!(super::joined(task));
        assert!((&mut waiter).now_or_never().is_none());
    }
}
