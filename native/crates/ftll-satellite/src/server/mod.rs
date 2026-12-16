//! The transport: clients link over `ftll-link` (loopback TCP, or one stream such as stdio), one
//! task per link.
//!
//! A client's [`ClientRequest`]s arrive as link requests and are answered as link replies or
//! errors. Subscriptions stream as link notifications. Blobs move on lanes ([`ftll_blobs`]).

mod subscriptions;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use ftll_backend::Backend;
use ftll_link::transport::tcp::TcpListener;
use ftll_link::{Inbound, IncomingRequest, Link, LinkConfig, LinkError, Stream, Trusted};
use ftll_protocol::link::Role;
use ftll_protocol::{ClientRequest, ErrorCode, MachineId, Reply, Request, RequestId, RpcError};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::task::AbortHandle;

use crate::orchestrator::Orchestrator;
pub use ftll_blobs::Blobs;
// Loadouts
pub use ftll_blobs::hex as blobs_hex;
use subscriptions::Topic;

/// This build, as the handshake names it.
pub const SOFTWARE: &str = concat!("ftll ", env!("CARGO_PKG_VERSION"));

/// A link's subscription tasks. Dropping it, on any exit from the link, stops them: a dropped
/// `AbortHandle` alone would leave them running.
#[derive(Default)]
struct Subscriptions(HashMap<RequestId, AbortHandle>);

impl Drop for Subscriptions {
    fn drop(&mut self) {
        for task in self.0.values() {
            task.abort();
        }
    }
}

pub struct Server<B> {
    pub machine: MachineId,
    pub orchestrator: Arc<Orchestrator<B>>,
    /// Where blobs are kept; `None` refuses blob requests.
    pub blobs: Option<Blobs>,
    // Agent tools
    /// Where the uplink puts its link for agents' tool calls ([`crate::mcp`]).
    pub uplink: crate::mcp::UplinkSlot,
    // Loadouts
    /// Applies the config the commander pushes; `None` refuses it.
    pub loadout: Option<Arc<crate::loadout::Applier>>,
    // Onboarding
    /// Answers `setup.doctor` and `setup.fix`; `None` refuses them.
    pub doctor: Option<Arc<crate::doctor::Doctor>>,
    // BYOK (K1)
    /// The commander's accounts on this machine; `None` refuses them.
    pub credentials: Option<Arc<crate::credentials::Credentials>>,
    // Self-update (U6)
    /// Takes the commander's build; `None` refuses `update.apply`.
    pub update: Option<Arc<crate::update::Updater>>,
    // Builds (F2)
    /// This machine's builds, as a host and as where a thread's code is; `None` refuses them.
    pub builds: Option<Arc<crate::build::Builds>>,
    // Build hosts and device mirrors (F1)
    /// This machine's Simlock, for the commander's `device.*`; `None` refuses them.
    pub simlock: Option<crate::devices::Source>,
    /// The roles it joined for, sent as it registers (fleet roles).
    pub fleet: Option<Vec<ftll_protocol::fleet::Duty>>,
    // Repos, not folders (G1)
    /// This machine's copies of the repositories FTLL manages; `None` refuses `repos.*`.
    pub repos: Option<Arc<crate::repos::Repos>>,
}

impl<B: Backend> Server<B> {
    pub fn new(machine: MachineId, orchestrator: Arc<Orchestrator<B>>) -> Self {
        let uplink = crate::mcp::UplinkSlot::default();
        // Hub core: threads' hub context comes up the same link.
        orchestrator.hub.attach(uplink.clone());
        Self {
            machine,
            orchestrator,
            blobs: None,
            uplink,
            loadout: None,
            doctor: None,
            update: None,
            credentials: None,
            builds: None,
            // Build hosts and device mirrors (F1)
            simlock: None,
            fleet: None,
            repos: None,
        }
    }

    // Repos, not folders (G1)
    /// Keeps copies of repositories under `dir`, their bundles in `blobs`.
    pub fn with_repos(mut self, dir: PathBuf, blobs: PathBuf) -> Self {
        self.orchestrator.git.manage(dir.clone(), self.uplink.clone());
        self.repos = Some(Arc::new(crate::repos::Repos::new(dir, blobs)));
        self
    }

    /// The roles it joined for (`ftll join --as`), which its registration carries.
    pub fn with_fleet(mut self, fleet: Option<Vec<ftll_protocol::fleet::Duty>>) -> Self {
        self.fleet = fleet;
        self
    }

    // Build hosts and device mirrors (F1)
    pub fn with_simlock(mut self, simlock: Option<crate::devices::Source>) -> Self {
        self.simlock = simlock;
        self
    }

    // BYOK (K1)
    pub fn with_credentials(mut self, credentials: Arc<crate::credentials::Credentials>) -> Self {
        self.credentials = Some(credentials);
        self
    }

    // Onboarding
    // Self-update (U6)
    pub fn with_update(mut self, update: Arc<crate::update::Updater>) -> Self {
        self.update = Some(update);
        self
    }

    pub fn with_doctor(mut self, doctor: Arc<crate::doctor::Doctor>) -> Self {
        self.doctor = Some(doctor);
        self
    }

    // Loadouts
    /// Applies pushed config with `applier`.
    pub fn with_loadout(mut self, applier: Arc<crate::loadout::Applier>) -> Self {
        self.loadout = Some(applier);
        self
    }

    /// Puts this server's uplink in `slot`, which an MCP host already reads.
    pub fn with_uplink(mut self, slot: crate::mcp::UplinkSlot) -> Self {
        self.orchestrator.hub.attach(slot.clone());
        self.orchestrator.git.relink(slot.clone());
        self.uplink = slot;
        self
    }

    // Builds (F2)
    /// Keeps builds' mirrors, slots and runs in `dir`, their blobs with the machine's own.
    pub fn with_builds(mut self, dir: PathBuf, blobs: PathBuf) -> Self {
        self.builds = Some(Arc::new(crate::build::Builds::new(dir, blobs)));
        self
    }

    /// Keeps blobs in `dir`.
    pub fn with_blobs(mut self, dir: PathBuf) -> Self {
        // Thread transfer (H9): a move's manifest and bundle go in the same store.
        self.orchestrator.transfer.set_blobs(dir.clone());
        self.blobs = Some(Blobs::new(dir));
        self
    }

    /// This side of every link: a satellite, naming its machine and log.
    fn link_config(&self) -> LinkConfig {
        let mut config = LinkConfig::new(Role::Satellite, self.machine.as_str());
        config.software = Some(ftll_link::build::software().into());
        config.machine = Some(self.machine.clone());
        config.log = Some(self.orchestrator.log().clone());
        // Composer: a message's attachments travel inline in its command, so a frame takes the
        // largest message the composer sends.
        config.max_frame = config
            .max_frame
            .max(u32::try_from(ftll_protocol::composer::MAX_FRAME_BYTES).unwrap_or(u32::MAX));
        config
    }

    /// Accepts clients until the listener fails.
    pub async fn serve(self: Arc<Self>, listener: impl Into<TcpListener>) -> std::io::Result<()> {
        let listener = listener.into();
        loop {
            let stream = listener.accept().await?;
            let server = self.clone();
            tokio::spawn(async move {
                let peer = stream.peer.clone();
                if let Err(error) = server.connection(stream).await {
                    tracing::warn!(%peer, %error, "client link ended with an error");
                }
            });
        }
    }

    /// Serves one client on a byte stream until the link closes.
    pub async fn connection(self: Arc<Self>, stream: Stream) -> Result<(), LinkError> {
        let config = self.link_config();
        let Some(stream) = turn_away_json_lines(stream, &config).await? else {
            return Ok(());
        };
        // Only apps dial a satellite; its commander is reached the other way round ([`crate::uplink`]).
        // Loopback TCP and stdio vouch for the other end until pairing and tokens (unit C3).
        let admit = Trusted::roles([Role::Client]);
        let (link, incoming, accepted) = Link::accept(stream, config, &admit).await?;
        tracing::info!(client = %accepted.hello.name, peer = %link.remote().peer, "client linked");
        self.serve_link(link, incoming).await
    }

    /// Answers the other side's requests on `link` until it closes: a client's on a link it
    /// dialed, or the commander's on the uplink this satellite dialed.
    pub async fn serve_link(&self, link: Link, mut incoming: ftll_link::Incoming) -> Result<(), LinkError> {
        let mut subscriptions = Subscriptions::default();
        while let Some(inbound) = incoming.next().await {
            match inbound {
                Inbound::Request(request) => {
                    subscriptions.0.retain(|_, task| !task.is_finished());
                    self.request(request, &link, &mut subscriptions.0).await;
                }
                Inbound::Notify(payload) => {
                    tracing::debug!(?payload, "ignored a notification from a client");
                }
            }
        }
        drop(subscriptions);
        match link.error() {
            Some(error) if !closed_cleanly(&error) => Err(error),
            _ => Ok(()),
        }
    }

    async fn request(
        &self,
        incoming: IncomingRequest,
        link: &Link,
        subscriptions: &mut HashMap<RequestId, AbortHandle>,
    ) {
        let ClientRequest { id, request, .. } = match incoming.decode() {
            Ok(request) => request,
            Err(error) => {
                let _ = incoming.fail(RpcError::new(ErrorCode::BadRequest, error.to_string()));
                return;
            }
        };
        // terminal
        let Some((incoming, request)) =
            crate::terminal::serve::request(&self.orchestrator, incoming, link, request)
        else {
            return;
        };
        let (topic, after) = match request {
            // Loadouts: only the commander this satellite dialed pushes config.
            Request::Command(ftll_protocol::Command::Config(ftll_protocol::config::Command::Apply {
                bundle,
            })) => {
                self.apply_config(incoming, link, bundle);
                return;
            }
            // Thread transfer (H9): only the commander this satellite dialed runs a move's steps.
            Request::Command(ftll_protocol::Command::Transfer(_))
                if link.remote().role != Role::Commander =>
            {
                let _ = incoming.fail(RpcError::new(
                    ErrorCode::BadRequest,
                    "only the construct on this machine moves threads",
                ));
                return;
            }
            // Repos, not folders (G1): only the commander this satellite dialed carries
            // repositories to it.
            Request::Command(ftll_protocol::Command::Repos(command)) => {
                match &self.repos {
                    Some(repos) if link.remote().role == Role::Commander => {
                        let repos = repos.clone();
                        let orchestrator = self.orchestrator.clone();
                        tokio::spawn(async move {
                            let result = match command {
                                ftll_protocol::repos::Command::Autopilot { work } => orchestrator
                                    .autopilot(id, *work)
                                    .await
                                    .map(|result| ftll_protocol::repos::Reply::Autopilot { result }),
                                other => repos.command(&orchestrator, other).await,
                            };
                            let _ = match result {
                                Ok(reply) => incoming.reply(&ftll_protocol::Reply::Repos(reply)),
                                Err(error) => incoming.fail(error),
                            };
                        });
                    }
                    Some(_) => {
                        let _ = incoming.fail(RpcError::new(
                            ErrorCode::BadRequest,
                            "only the construct on this machine carries repositories",
                        ));
                    }
                    None => {
                        let _ = incoming.fail(RpcError::new(
                            ErrorCode::Unsupported,
                            "this machine's FTLL doesn't keep repositories",
                        ));
                    }
                }
                return;
            }
            // Builds (F2): only the commander this satellite dialed runs builds' steps.
            Request::Command(ftll_protocol::Command::Build(command)) => {
                match &self.builds {
                    Some(builds) if link.remote().role == Role::Commander => {
                        builds.request(&self.orchestrator, incoming, link, command);
                    }
                    Some(_) => {
                        let _ = incoming.fail(RpcError::new(
                            ErrorCode::BadRequest,
                            "only the construct on this machine runs builds",
                        ));
                    }
                    None => {
                        let _ = incoming.fail(RpcError::new(
                            ErrorCode::Unsupported,
                            "this machine's FTLL doesn't take builds",
                        ));
                    }
                }
                return;
            }
            // Self-update (U6): only the commander this satellite dialed hands it a build.
            Request::Command(ftll_protocol::Command::Update(ftll_protocol::update::Command::Apply {
                blob,
                size,
            })) => {
                self.update_apply(incoming, link, blob, size);
                return;
            }
            // Auto-updates (U7): the commander's release, from GitHub, this machine's own asset.
            Request::Command(ftll_protocol::Command::Update(ftll_protocol::update::Command::Release {
                tag,
                source,
            })) => {
                self.update_release(incoming, link, tag, source);
                return;
            }
            // Self-update (U6): a supported OpenCode, installed on this machine.
            Request::Command(ftll_protocol::Command::Update(ftll_protocol::update::Command::Opencode {
                version,
                ..
            })) => {
                if link.remote().role != Role::Commander {
                    let _ = incoming.fail(RpcError::new(
                        ErrorCode::BadRequest,
                        "only the construct on this machine installs its agent",
                    ));
                    return;
                }
                let doctor = self.doctor.clone();
                tokio::spawn(async move {
                    let outcome = match doctor {
                        Some(doctor) => doctor.install(&version).await.map(|()| Reply::Accepted),
                        None => Err(RpcError::new(
                            ErrorCode::Unsupported,
                            "this satellite doesn't install its agent",
                        )),
                    };
                    let _ = answer(incoming, outcome);
                });
                return;
            }
            // Build hosts and device mirrors (F1): only the commander this satellite dialed.
            Request::Command(ftll_protocol::Command::Device(device)) => {
                let (simlock, machine, link) = (self.simlock.clone(), self.machine.clone(), link.clone());
                tokio::spawn(async move {
                    let outcome = crate::devices::command(simlock.as_ref(), machine, &link, device).await;
                    let _ = answer(incoming, outcome);
                });
                return;
            }
            // BYOK (K1): only the commander this satellite dialed pushes accounts.
            Request::Command(ftll_protocol::Command::Credentials(push)) => {
                self.credentials_push(incoming, link, push);
                return;
            }
            // BYOK (K1): a sign-in started for an account hands its login up once it completes.
            Request::Command(ftll_protocol::Command::Provider(
                command @ (ftll_protocol::provider::Command::SignInWait { .. }
                | ftll_protocol::provider::Command::SignInCode { .. }),
            )) if self.credentials.as_ref().is_some_and(|c| {
                matches!(&command,
                    ftll_protocol::provider::Command::SignInWait { attempt, .. }
                    | ftll_protocol::provider::Command::SignInCode { attempt, .. } if c.captures(attempt))
            }) =>
            {
                let (orchestrator, credentials) = (self.orchestrator.clone(), self.credentials.clone());
                tokio::spawn(async move {
                    let attempt = match &command {
                        ftll_protocol::provider::Command::SignInWait { attempt, .. }
                        | ftll_protocol::provider::Command::SignInCode { attempt, .. } => attempt.clone(),
                        _ => String::new(),
                    };
                    let outcome = orchestrator
                        .handle(id, ftll_protocol::Command::Provider(command))
                        .await;
                    let outcome = match credentials {
                        Some(credentials) => {
                            crate::credentials::after_sign_in(&credentials, &attempt, outcome).await
                        }
                        None => outcome,
                    };
                    let _ = answer(incoming, outcome);
                });
                return;
            }
            // Onboarding: the agent check and its fixes.
            Request::Command(ftll_protocol::Command::Setup(command)) if command.on_machine().is_some() => {
                let doctor = self.doctor.clone();
                tokio::spawn(async move {
                    let _ = answer(incoming, crate::doctor::answer(doctor.as_deref(), command).await);
                });
                return;
            }
            Request::Command(command) => {
                // Commands can wait on the backend; don't hold up this link's other requests.
                let orchestrator = self.orchestrator.clone();
                tokio::spawn(async move {
                    let _ = answer(incoming, orchestrator.handle(id, command).await);
                });
                return;
            }
            Request::Unsubscribe { subscription } => {
                let result = match subscriptions.remove(&subscription) {
                    Some(task) => {
                        task.abort();
                        Ok(Reply::Accepted)
                    }
                    None => Err(RpcError::new(ErrorCode::NotFound, "no such subscription")),
                };
                let _ = answer(incoming, result);
                return;
            }
            Request::BackupGet { .. } => {
                let _ = incoming.fail(RpcError::new(
                    ErrorCode::Unsupported,
                    "only a construct keeps backups",
                ));
                return;
            }
            Request::BlobGet { blob } => {
                match &self.blobs {
                    Some(blobs) => blobs.get(incoming, link.clone(), blob),
                    None => {
                        let _ = incoming.fail(no_blobs());
                    }
                }
                return;
            }
            Request::BlobPut { blob, size, ticket } => {
                match &self.blobs {
                    Some(blobs) => blobs.put(incoming, link.clone(), blob, size, ticket),
                    None => {
                        let _ = incoming.fail(no_blobs());
                    }
                }
                return;
            }
            Request::SubscribeShell { after } => (Topic::Shell, after),
            Request::SubscribeThread { thread, after, .. } => (Topic::Thread(thread), after),
            // Fleet UI
            Request::SubscribeFleet => {
                let _ = incoming.fail(RpcError::new(
                    ErrorCode::Unsupported,
                    "a satellite has no fleet; its construct does",
                ));
                return;
            }
            // Hub core
            Request::SubscribeHub => {
                let _ = incoming.fail(RpcError::new(
                    ErrorCode::Unsupported,
                    "a satellite has no project hubs; its construct does",
                ));
                return;
            }
            // Automations
            Request::SubscribeAutomations => {
                let _ = incoming.fail(RpcError::new(
                    ErrorCode::Unsupported,
                    "a satellite has no automations; its construct does",
                ));
                return;
            }
            // Outbox and the decision queue
            Request::SubscribeQueue => {
                let _ = incoming.fail(RpcError::new(
                    ErrorCode::Unsupported,
                    "a satellite has no decision queue; its construct does",
                ));
                return;
            }
            // Board
            Request::SubscribeBoard { .. } => {
                let _ = incoming.fail(RpcError::new(
                    ErrorCode::Unsupported,
                    "a satellite has no Boards; its construct does",
                ));
                return;
            }
            // The fleet map (V2)
            Request::SubscribeFlows => {
                let _ = incoming.fail(RpcError::new(
                    ErrorCode::Unsupported,
                    "a satellite has one link; its construct has the fleet's",
                ));
                return;
            }
            // Commander
            Request::SubscribeLog { after, at } => {
                self.subscribe_log(incoming, link, subscriptions, id, after, at)
                    .await;
                return;
            }
            Request::SubscribeLive { thread } => {
                self.subscribe_live(incoming, link, subscriptions, id, thread)
                    .await;
                return;
            }
            // Files panel
            Request::SubscribeGrep { scope, query } => {
                self.subscribe_grep(incoming, link, subscriptions, id, scope, query)
                    .await;
                return;
            }
            // terminal: answered above.
            Request::TerminalAttach { .. }
            | Request::TerminalResize { .. }
            | Request::TerminalClose { .. }
            | Request::TerminalList { .. } => return,
            // Build hosts and device mirrors (F1): a leased device's screen, on a lane.
            // Baku (B1): this machine's scene for one of its threads, on a lane.
            Request::SceneWatch { thread } => {
                let link = link.clone();
                tokio::spawn(async move {
                    let outcome = crate::baku::stage::watch(&link, &thread)
                        .await
                        .map(|ticket| Reply::Fleet(ftll_protocol::fleet::Reply::Watching { ticket }));
                    let _ = answer(incoming, outcome);
                });
                return;
            }
            Request::DeviceWatch { lease } => {
                let simlock = self.simlock.as_ref().and_then(crate::devices::Source::get);
                let link = link.clone();
                tokio::spawn(async move {
                    let outcome = match simlock {
                        Some(simlock) => crate::devices::screen::watch(simlock, &link, &lease)
                            .await
                            .map(|ticket| Reply::Fleet(ftll_protocol::fleet::Reply::Watching { ticket })),
                        None => Err(RpcError::new(
                            ErrorCode::Unsupported,
                            "this machine has no Simlock set up",
                        )),
                    };
                    let _ = answer(incoming, outcome);
                });
                return;
            }
        };
        if subscriptions.contains_key(&id) {
            let error = RpcError::new(
                ErrorCode::Conflict,
                "that request id already names a subscription",
            );
            let _ = incoming.fail(error);
            return;
        }
        let live = self.orchestrator.live();
        let (initial, cursor) = match subscriptions::start(&self.orchestrator, &topic, after).await {
            Ok(started) => started,
            Err(error) => {
                let _ = incoming.fail(error);
                return;
            }
        };
        let initial = match subscriptions::encode(&id, initial, link) {
            Ok(initial) => initial,
            Err(error) => {
                let _ = incoming.fail(error);
                return;
            }
        };
        // The reply goes out before the subscription's first item: both queue on the same link.
        if incoming.reply(&Reply::Subscribed).is_err() {
            return;
        }
        // git: a thread's subscription also carries its workspace's status.
        let git = match &topic {
            Topic::Thread(thread) => Some(crate::git::watch::follow(
                self.orchestrator.clone(),
                thread.clone(),
                id.clone(),
                link.clone(),
            )),
            Topic::Shell => None,
        };
        let follow = subscriptions::follow(
            self.orchestrator.clone(),
            live,
            topic,
            id.clone(),
            Vec::new(),
            cursor,
            link.clone(),
        );
        let first = link.clone();
        let task = tokio::spawn(async move {
            // The first items (a thread's snapshot) go before anything else, git status included.
            for payload in initial {
                if !subscriptions::send(&first, payload).await {
                    return;
                }
            }
            match git {
                Some(git) => tokio::select! { () = follow => {}, () = git => {} },
                None => follow.await,
            }
        });
        subscriptions.insert(id, task.abort_handle());
    }
}

impl<B: Backend> Server<B> {
    // Commander
    /// Starts the replication feed: only for the commander this satellite dialed.
    async fn subscribe_log(
        &self,
        incoming: IncomingRequest,
        link: &Link,
        subscriptions: &mut HashMap<RequestId, AbortHandle>,
        id: RequestId,
        after: Option<ftll_protocol::Seq>,
        at: Option<ftll_protocol::Millis>,
    ) {
        if link.remote().role != Role::Commander {
            let error = RpcError::new(ErrorCode::BadRequest, "only a construct may follow this log");
            let _ = incoming.fail(error);
            return;
        }
        if subscriptions.contains_key(&id) {
            let error = RpcError::new(
                ErrorCode::Conflict,
                "that request id already names a subscription",
            );
            let _ = incoming.fail(error);
            return;
        }
        let live = self.orchestrator.live();
        let cursor = match subscriptions::start_log(&self.orchestrator, after, at).await {
            Ok(cursor) => cursor,
            Err(error) => {
                let _ = incoming.fail(error);
                return;
            }
        };
        if incoming.reply(&Reply::Subscribed).is_err() {
            return;
        }
        let task = tokio::spawn(subscriptions::follow_log(
            self.orchestrator.clone(),
            live,
            id.clone(),
            cursor,
            link.clone(),
        ));
        subscriptions.insert(id, task.abort_handle());
    }
}

impl<B: Backend> Server<B> {
    // Commander
    /// A thread's items that are not in the log (its git status), for a commander serving the
    /// thread from its mirror.
    async fn subscribe_live(
        &self,
        incoming: IncomingRequest,
        link: &Link,
        subscriptions: &mut HashMap<RequestId, AbortHandle>,
        id: RequestId,
        thread: ftll_protocol::ThreadId,
    ) {
        if subscriptions.contains_key(&id) {
            let error = RpcError::new(
                ErrorCode::Conflict,
                "that request id already names a subscription",
            );
            let _ = incoming.fail(error);
            return;
        }
        let wanted = thread.clone();
        let known = self.orchestrator.read(move |store| store.thread(&wanted)).await;
        match known {
            Ok(Some(_)) => {}
            Ok(None) => {
                let _ = incoming.fail(RpcError::new(
                    ErrorCode::NotFound,
                    format!("no such thread {thread}"),
                ));
                return;
            }
            Err(error) => {
                let _ = incoming.fail(RpcError::new(ErrorCode::Internal, error.to_string()));
                return;
            }
        }
        if incoming.reply(&Reply::Subscribed).is_err() {
            return;
        }
        let task = tokio::spawn(crate::git::watch::follow(
            self.orchestrator.clone(),
            thread,
            id.clone(),
            link.clone(),
        ));
        subscriptions.insert(id, task.abort_handle());
    }
}

impl<B: Backend> Server<B> {
    // Files panel
    /// A content search, streamed until it ends or the client unsubscribes, which stops it.
    async fn subscribe_grep(
        &self,
        incoming: IncomingRequest,
        link: &Link,
        subscriptions: &mut HashMap<RequestId, AbortHandle>,
        id: RequestId,
        scope: ftll_protocol::files::Scope,
        query: ftll_protocol::files::GrepQuery,
    ) {
        if subscriptions.contains_key(&id) {
            let error = RpcError::new(
                ErrorCode::Conflict,
                "that request id already names a subscription",
            );
            let _ = incoming.fail(error);
            return;
        }
        let (root, snapshot, regex) = match self.orchestrator.grep_start(&scope, &query).await {
            Ok(started) => started,
            Err(error) => {
                let _ = incoming.fail(error);
                return;
            }
        };
        let running = crate::files::grep::Running::start(&self.orchestrator.files.greps);
        if incoming.reply(&Reply::Subscribed).is_err() {
            return;
        }
        let task = tokio::spawn(crate::files::grep::follow(
            root,
            snapshot,
            regex,
            self.orchestrator.files.limits().grep_budget,
            id.clone(),
            link.clone(),
            running,
        ));
        subscriptions.insert(id, task.abort_handle());
    }
}

impl<B: Backend> Server<B> {
    // Loadouts
    /// Applies a bundle the commander pushed, on a task of its own.
    // BYOK (K1)
    fn credentials_push(
        &self,
        incoming: IncomingRequest,
        link: &Link,
        push: ftll_protocol::credential::Push,
    ) {
        if link.remote().role != Role::Commander {
            let _ = incoming.fail(RpcError::new(
                ErrorCode::BadRequest,
                "only the construct on this machine gives it accounts",
            ));
            return;
        }
        let Some(credentials) = self.credentials.clone() else {
            let _ = incoming.fail(RpcError::new(
                ErrorCode::Unsupported,
                "this satellite doesn't take accounts",
            ));
            return;
        };
        tokio::spawn(async move {
            let outcome = credentials.push(push).await;
            if let Err(error) = &outcome {
                tracing::warn!(%error, "could not take the construct's accounts");
            }
            let _ = answer(incoming, outcome);
        });
    }

    // Auto-updates (U7)
    /// Installs the commander's release from its releases, answers, then hands over to the
    /// watchdog and stops.
    fn update_release(&self, incoming: IncomingRequest, link: &Link, tag: String, source: String) {
        if link.remote().role != Role::Commander {
            let _ = incoming.fail(RpcError::new(
                ErrorCode::BadRequest,
                "only the construct on this machine updates it",
            ));
            return;
        }
        let Some(updater) = self.update.clone() else {
            let _ = incoming.fail(RpcError::new(
                ErrorCode::Unsupported,
                "this satellite doesn't update itself",
            ));
            return;
        };
        tokio::spawn(async move {
            // As `update.apply`: accepted only once the watchdog runs.
            let outcome = match updater.begin() {
                Ok(busy) => match updater.take_release(&busy, Some(&source), &tag).await {
                    Ok(()) => updater.restart(&busy),
                    Err(error) => Err(error),
                },
                Err(error) => Err(error),
            };
            let restarting = outcome.is_ok();
            let _ = answer(incoming, outcome.map(|()| Reply::Accepted));
            if restarting {
                // The answer goes out before this process does.
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                std::process::exit(0);
            }
        });
    }

    // Self-update (U6)
    /// Installs the commander's build, answers, then hands over to the watchdog and stops.
    fn update_apply(
        &self,
        incoming: IncomingRequest,
        link: &Link,
        blob: ftll_protocol::lane::BlobId,
        size: u64,
    ) {
        if link.remote().role != Role::Commander {
            let _ = incoming.fail(RpcError::new(
                ErrorCode::BadRequest,
                "only the construct on this machine updates it",
            ));
            return;
        }
        let (Some(updater), Some(blobs)) = (self.update.clone(), self.blobs.clone()) else {
            let _ = incoming.fail(RpcError::new(
                ErrorCode::Unsupported,
                "this satellite doesn't update itself",
            ));
            return;
        };
        let link = link.clone();
        tokio::spawn(async move {
            // Accepted only once the watchdog runs: it waits for this process to let go of the
            // data folder before it starts the new build. If it doesn't start, the old build is
            // back in place and the commander hears why (`restart` has logged it).
            let outcome = match updater.begin() {
                Ok(busy) => match updater.apply(&busy, &blobs, &link, &blob, size).await {
                    Ok(()) => updater.restart(&busy),
                    Err(error) => Err(error),
                },
                Err(error) => Err(error),
            };
            let restarting = outcome.is_ok();
            let _ = answer(incoming, outcome.map(|()| Reply::Accepted));
            if restarting {
                // The answer goes out before this process does.
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                std::process::exit(0);
            }
        });
    }

    fn apply_config(&self, incoming: IncomingRequest, link: &Link, bundle: ftll_protocol::config::Bundle) {
        if link.remote().role != Role::Commander {
            let error = RpcError::new(
                ErrorCode::BadRequest,
                "only the construct on this machine pushes config",
            );
            let _ = incoming.fail(error);
            return;
        }
        let Some(applier) = self.loadout.clone() else {
            let error = RpcError::new(ErrorCode::Unsupported, "this satellite doesn't take config");
            let _ = incoming.fail(error);
            return;
        };
        let link = link.clone();
        tokio::spawn(async move {
            let (rev, hash) = (bundle.rev, bundle.hash.clone());
            let outcome = applier.apply(bundle, Some(&link)).await.map(|(took, deadbolt)| {
                Reply::Config(ftll_protocol::config::Reply::Applied {
                    rev,
                    hash,
                    took,
                    deadbolt,
                })
            });
            if let Err(error) = &outcome {
                tracing::warn!(%error, "could not apply the construct's config");
            }
            let _ = answer(incoming, outcome);
        });
    }
}

fn answer(incoming: IncomingRequest, result: Result<Reply, RpcError>) -> Result<(), LinkError> {
    match result {
        Ok(reply) => incoming.reply(&reply),
        Err(error) => incoming.fail(error),
    }
}

fn no_blobs() -> RpcError {
    RpcError::new(ErrorCode::Unsupported, "this machine keeps no blobs")
}

/// A goodbye or hang-up from the client is how links normally end.
fn closed_cleanly(error: &LinkError) -> bool {
    match error {
        LinkError::Closed(reason) => {
            reason.starts_with("the other side said goodbye") || reason.starts_with("the other side hung up")
        }
        _ => false,
    }
}

/// FTLL before protocol 7 spoke JSON lines and opened with `{"type":"hello",…}`. Such a client
/// gets a JSON-lines goodbye it can show, instead of a silent hang-up. Anything else goes on to
/// the link handshake with its first byte put back.
async fn turn_away_json_lines(mut stream: Stream, config: &LinkConfig) -> Result<Option<Stream>, LinkError> {
    let mut first = [0u8; 1];
    let read = tokio::time::timeout(config.handshake_timeout, stream.reader.read_exact(&mut first)).await;
    match read {
        Err(_) => return Err(LinkError::closed("handshake timed out")),
        // Connected and closed without a byte: a port probe, such as `ftll doctor`'s or a script's.
        Ok(Err(error)) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
        Ok(Err(error)) => return Err(LinkError::closed(format!("reading the preamble: {error}"))),
        Ok(Ok(_)) => {}
    }
    if first[0] == b'{' {
        let goodbye = serde_json::json!({
            "type": "goodbye",
            "reason": format!(
                "this FTLL ({SOFTWARE}) speaks protocol {}; update the app",
                ftll_protocol::PROTOCOL_VERSION
            ),
        });
        let line = format!("{goodbye}\n");
        let _ = tokio::time::timeout(config.handshake_timeout, async {
            stream.writer.write_all(line.as_bytes()).await?;
            stream.writer.shutdown().await
        })
        .await;
        tracing::info!(peer = %stream.peer, "turned away a client speaking JSON lines");
        return Ok(None);
    }
    Ok(Some(stream.map(
        |reader| Box::new(std::io::Cursor::new(first).chain(reader)),
        |writer| writer,
    )))
}
