//! The satellite role: runs on every machine FTLL controls, as `ftll satellite` (and, for now,
//! `ftll up`).
//!
//! It owns that machine's projects, threads, event log and agent backends, and serves them to any
//! number of clients over `ftll-protocol`. Clients never touch the machine directly.
//!
//! - [`config`]: flags, environment and the data directory.
//! - [`server`]: the transport: links, requests, subscriptions and blobs.
//! - [`store`]: SQLite: the event log, its projections and command receipts.
//! - [`orchestrator`]: commands and backend events in, events out.
//! - [`approvals`]: answering approvals and questions, and runtime modes.
//! - [`projects`], [`threads`]: the domain rules for each.
//! - [`queue`], [`attachments`], [`files`]: the composer's queue, attachments and workspace file
//!   search.
//! - [`backends`]: starting the agent backends.
//! - [`manage`]: thread and project management, search, and shelf upkeep.
//! - [`git`]: git status, branches, per-thread worktrees, checkpoints and diffs.
//! - [`terminal`]: integrated terminals: PTYs in a thread's workspace, served on lanes.
//! - [`files`]: a workspace's files: the tree, reads, small saves, file and content search, and
//!   opening one in an editor.
//! - [`scripts`]: a repository's own config and scripts, run in a thread's terminals.
//! - [`clone`]: cloning a repository as a new project, as a job on this machine.
//! - [`uplink`]: dialing the commander, registering, and serving it this machine's log.
//! - [`trust`]: how this satellite reaches its commander and proves who it is.
//! - [`layout`]: where `ftll up` keeps this satellite's data, and moving the old layout there.
//! - [`mcp`]: the `ftll` MCP server its agents call, and forwarding their calls to the commander.
//! - [`executor`]: the `executor` MCP server its agents call, tunnelled to the commander's Executor.
//! - [`hub`]: a thread's project hub context, asked of the commander before each turn.
//! - [`loadout`]: applying the config the commander pushes: skills, rules, agents, MCP servers and
//!   settings in a folder `opencode serve` reads, and secrets in its environment.

pub mod approvals;
// Artifacts (H5)
pub mod artifacts;
pub mod attachments;
// Builds (F2)
pub mod backends;
// Baku (B1)
pub mod baku;
pub mod build;
// Projects and scripts
pub mod clone;
pub mod config;
// BYOK (K1)
pub mod credentials;
// New and publish (N1)
pub mod create;
pub mod deferred;
// Build hosts and device mirrors (F1)
pub mod devices;
// Diagnostics (N3/S5)
pub mod diagnose;
pub mod doctor;
pub mod executor;
pub mod trace;
// Composer and Files panel: the one workspace file index, the tree, reads and search.
pub mod files;
// Build hosts and device mirrors (F1)
pub mod fleet;
pub mod git;
// D3
pub mod handoff;
pub mod hub;
pub mod layout;
pub mod loadout;
pub mod manage;
pub mod mcp;
pub mod orchestrator;
pub mod projects;
pub mod queue;
// Projects and scripts
pub mod scripts;
pub mod server;
// Settings and providers
pub mod settings;
pub mod store;
pub mod terminal;
pub mod threads;
// Thread transfer (H9)
pub mod transfer;
pub mod trust;
pub mod uplink;
// Self-update (U6)
pub mod update;
// Repos, not folders (G1)
pub mod repos;

use std::net::SocketAddr;
use std::sync::Arc;

use ftll_backend::Backend;
use ftll_protocol::MachineId;
use tokio::net::TcpListener;

pub use config::{Config, DEFAULT_PORT, Listen};
pub use orchestrator::Orchestrator;
pub use server::Server;

/// How often snoozed threads are checked for waking and idle ones for settling.
const SHELF_TICK: std::time::Duration = std::time::Duration::from_secs(30);

/// Serves `orchestrator` on `listener` until the listener fails.
pub async fn serve<B: Backend>(
    listener: TcpListener,
    machine: MachineId,
    orchestrator: Arc<Orchestrator<B>>,
) -> std::io::Result<()> {
    Arc::new(Server::new(machine, orchestrator)).serve(listener).await
}

/// Serves one client on `stream` (stdin and stdout, say) until the link closes.
pub async fn serve_stream<B: Backend>(
    stream: ftll_link::Stream,
    machine: MachineId,
    orchestrator: Arc<Orchestrator<B>>,
) -> std::io::Result<()> {
    Arc::new(Server::new(machine, orchestrator))
        .connection(stream)
        .await
        .map_err(std::io::Error::other)
}

/// Runs the satellite `config` describes until its listener fails or, with [`Listen::Stdio`],
/// the commander on the other end hangs up. `listening` is told the address once TCP is bound.
pub async fn run(config: Config, listening: impl FnOnce(SocketAddr)) -> std::io::Result<()> {
    run_via(
        config,
        listening,
        None::<ftll_link::transport::memory::Address>,
        None,
    )
    .await
}

/// As [`run`], reaching the commander through `uplink` when given (an in-memory address, for
/// `ftll up`) instead of `config.commander`.
pub async fn run_via<D: ftll_link::Dialer + 'static>(
    mut config: Config,
    listening: impl FnOnce(SocketAddr),
    uplink: Option<D>,
    home: Option<update::Home>,
) -> std::io::Result<()> {
    config.settle_machine()?;
    // Baku (B1): FTLL's own Baku lives in this data folder.
    baku::init(&config.data_dir);
    // Self-update (U6): the build this satellite announces, found beside starting up (Q2).
    ftll_link::build::warm();
    // D3: the endpoints a previous satellite held its OpenCode server with, bound again.
    let previous = handoff::take(&config.data_dir).await;
    // Agent tools: the endpoint is bound first, so OpenCode starts configured with it.
    let (tools, endpoint) = ftll_mcp::http::bind_again(previous.as_ref().map(|p| &p.tools)).await?;
    // Executor: so is the tunnel, which both servers find through their environment.
    let (executor, executor_endpoint) =
        ftll_mcp::http::bind_again(previous.as_ref().map(|p| &p.executor)).await?;
    let opencode_home = config.data_dir.join(config::OPENCODE_HOME);
    std::fs::create_dir_all(opencode_home.join("config").join("opencode"))?;
    if !opencode_home.join("config.json").exists() {
        std::fs::write(opencode_home.join("config.json"), "{}")?;
    }
    // Approvals: OpenCode's grants, config and logins of FTLL's own, so nothing from the user's own
    // OpenCode loosens what FTLL enforces. Projects whose plugins the user chose not to run go to a
    // second server that reads no project config. Both carry FTLL's tools.
    // Loadouts: both servers read (and watch) the config file FTLL keeps in its own folder, which
    // takes the place of the empty one approvals' isolation names.
    let config_file = config
        .data_dir
        .join(loadout::FOLDER)
        .join(ftll_opencode::config::FILE);
    let mut user_file = None;
    let opencode = config.opencode.clone().map(|opencode| {
        let with = |env: Vec<(std::ffi::OsString, std::ffi::OsString)>, pidfile: &str| {
            ftll_opencode::mcp::with_server(
                ftll_opencode::ServerConfig {
                    pidfile: Some(config.data_dir.join(pidfile)),
                    env: opencode.env.iter().cloned().chain(env).collect(),
                    ..opencode.clone()
                },
                ftll_mcp::SERVER,
                &endpoint.url,
                &endpoint.authorization(),
                mcp::EXECUTION_TIMEOUT_MS,
            )
        };
        let native = with(
            ftll_opencode::approvals::isolation(&opencode_home),
            config::OPENCODE_PIDFILE,
        );
        let restricted = with(
            ftll_opencode::approvals::without_project_config(&opencode_home),
            config::OPENCODE_RESTRICTED_PIDFILE,
        );
        // Loadouts
        let (native, theirs) = ftll_opencode::config::with_config_file(native, &config_file);
        let (restricted, _) = ftll_opencode::config::with_config_file(restricted, &config_file);
        user_file = theirs;
        // Executor
        let tunnel = |mut server: ftll_opencode::ServerConfig| {
            server.env.push((
                ftll_opencode::config::EXECUTOR_URL.into(),
                executor_endpoint.url.clone().into(),
            ));
            server.env.push((
                ftll_opencode::config::EXECUTOR_TOKEN.into(),
                executor_endpoint.token.clone().into(),
            ));
            server
        };
        (tunnel(native), tunnel(restricted))
    });
    let restarter = loadout::RestarterSlot::default();
    // Onboarding: the doctor asks the backend how it is, once it is up.
    let harness = doctor::HarnessSlot::default();
    // Settings and providers: an OpenCode server the user runs, when the settings name one and
    // this machine has its password.
    let external = {
        let (dir, keychain) = (
            config.data_dir.join(loadout::FOLDER),
            ftll_keychain::Keychain::open(&config.data_dir),
        );
        tokio::task::spawn_blocking(move || settings::external(&dir, &keychain))
            .await
            .map_err(std::io::Error::other)?
    };
    let server = match &external {
        Some((url, _)) => ftll_protocol::provider::Server::External { url: url.clone() },
        None => ftll_protocol::provider::Server::Managed,
    };
    let handoff = handoff::Handoff {
        data_dir: config.data_dir.clone(),
        endpoints: handoff::Endpoints {
            tools: endpoint.clone(),
            executor: executor_endpoint.clone(),
        },
        restarter: restarter.clone(),
    };
    let setup = Setup {
        home,
        user_file,
        handoff: Some(Arc::new(handoff)),
        restarter: restarter.clone(),
        harness: harness.clone(),
        executor: Some((executor, executor_endpoint)),
        server: Some(server),
    };
    run_inner(
        config,
        listening,
        uplink,
        Some((tools, endpoint)),
        setup,
        |sessions, sink| async move {
            // Settings and providers: an OpenCode server the user runs, which FTLL drives and
            // never starts, stops or restarts.
            if let Some((url, password)) = external {
                tracing::info!(%url, "using the OpenCode server the settings name");
                let client = ftll_opencode::http::Client::new(url, &password);
                let opencode = ftll_opencode::OpenCode::attach(client, sink)
                    .await
                    .map_err(std::io::Error::other)?;
                opencode.know(sessions);
                let backend = deferred::Deferred::attached(opencode);
                let _ = harness.set(backend.clone() as Arc<dyn doctor::Harness>);
                return Ok(Some(backend));
            }
            // Onboarding: an OpenCode that can't start (missing, or the wrong version) leaves the
            // satellite running without it, so the agent check can say why and fix it; the fix
            // starts it in place ([`deferred`]).
            let Some((native, restricted)) = opencode else {
                return Ok(None);
            };
            let backend = deferred::Deferred::boot(native, restricted, sink, sessions).await;
            // Loadouts: new secret values restart it, while idle.
            let _ = restarter.set(backend.clone() as Arc<dyn loadout::Restarter>);
            let _ = harness.set(backend.clone() as Arc<dyn doctor::Harness>);
            Ok(Some(backend))
        },
    )
    .await
}

// Loadouts
/// How this satellite's backend takes pushed config: an `OPENCODE_CONFIG` file it replaces, to keep
/// underneath, and what restarts the backend once it is up.
#[derive(Default)]
struct Setup {
    home: Option<update::Home>,
    user_file: Option<std::path::PathBuf>,
    // D3
    /// What a planned exit hands the next satellite.
    handoff: Option<Arc<handoff::Handoff>>,
    restarter: loadout::RestarterSlot,
    // Onboarding
    harness: doctor::HarnessSlot,
    // Executor
    /// The tunnel's listener and endpoint, bound before the backend was configured.
    executor: Option<(TcpListener, ftll_mcp::Endpoint)>,
    // Settings and providers
    /// Where the backend's server runs.
    server: Option<ftll_protocol::provider::Server>,
}

/// As [`run`], with the agent backend `start` makes from the sessions this satellite's threads
/// already have and the sink its events go to. `None` runs without one.
pub async fn run_with<B, F>(
    config: Config,
    listening: impl FnOnce(SocketAddr),
    start: impl FnOnce(Vec<ftll_opencode::session::Known>, backends::Sink) -> F,
) -> std::io::Result<()>
where
    B: Backend,
    F: Future<Output = std::io::Result<Option<Arc<B>>>>,
{
    run_with_uplink(
        config,
        listening,
        None::<ftll_link::transport::memory::Address>,
        start,
    )
    .await
}

/// As [`run_with`], dialing the commander through `uplink` when given.
pub async fn run_with_uplink<B, F, D>(
    config: Config,
    listening: impl FnOnce(SocketAddr),
    uplink: Option<D>,
    start: impl FnOnce(Vec<ftll_opencode::session::Known>, backends::Sink) -> F,
) -> std::io::Result<()>
where
    B: Backend,
    F: Future<Output = std::io::Result<Option<Arc<B>>>>,
    D: ftll_link::Dialer + 'static,
{
    run_inner(config, listening, uplink, None, Setup::default(), start).await
}

// MCP for everything
/// As [`run_with`], telling `start` the endpoint this satellite serves agents' tools on: for a
/// backend that calls them itself, as the test kit's scripted one does.
pub async fn run_with_tools<B, F>(
    config: Config,
    listening: impl FnOnce(SocketAddr),
    start: impl FnOnce(Vec<ftll_opencode::session::Known>, backends::Sink, ftll_mcp::Endpoint) -> F,
) -> std::io::Result<()>
where
    B: Backend,
    F: Future<Output = std::io::Result<Option<Arc<B>>>>,
{
    let (tools, endpoint) = ftll_mcp::http::bind().await?;
    let told = endpoint.clone();
    run_inner(
        config,
        listening,
        None::<ftll_link::transport::memory::Address>,
        Some((tools, endpoint)),
        Setup::default(),
        move |sessions, sink| start(sessions, sink, told),
    )
    .await
}

/// As [`run_with_uplink`], serving agents' tools on `tools` (a listener bound with
/// `ftll_mcp::http::bind` before the backend was configured), or on a fresh one.
async fn run_inner<B, F, D>(
    config: Config,
    listening: impl FnOnce(SocketAddr),
    uplink: Option<D>,
    tools: Option<(TcpListener, ftll_mcp::Endpoint)>,
    setup: Setup,
    start: impl FnOnce(Vec<ftll_opencode::session::Known>, backends::Sink) -> F,
) -> std::io::Result<()>
where
    B: Backend,
    F: Future<Output = std::io::Result<Option<Arc<B>>>>,
    D: ftll_link::Dialer + 'static,
{
    let max_runtime_mode = approvals::managed::read(approvals::managed::PATH.as_ref()).await?;
    // CLI integration tests can add a ceiling without writing to the system policy folder.
    // Even in a test build, a fixture can never relax an administrator's policy.
    #[cfg(feature = "test-seams")]
    let max_runtime_mode = match max_runtime_mode {
        Some(mode) => Some(mode),
        None => approvals::managed::read(&config.data_dir.join("test-policy.json")).await?,
    };
    std::fs::create_dir_all(&config.data_dir)?;
    // One satellite per data folder. Held for its life; the OS releases it however we exit.
    let lock = std::fs::File::create(config.data_dir.join(config::LOCK))?;
    lock.try_lock().map_err(|_| {
        std::io::Error::other(format!(
            "another ftll satellite is using {}",
            config.data_dir.display()
        ))
    })?;

    // Trust: how to reach the commander, if any, decided before anything starts, so a satellite
    // that isn't paired says so at once.
    let uplink_config = config.clone();
    let target = tokio::task::spawn_blocking(move || trust::target(&uplink_config))
        .await
        .map_err(std::io::Error::other)??;

    // Loopback only until clients authenticate. Remote machines arrive over SSH or peer-to-peer.
    // Bound before OpenCode starts, so a client that started this satellite can connect meanwhile.
    let listener = match config.listen {
        Listen::Port(port) => {
            // A parent that owns the port may hand its listener over.
            let listener = match ftll_link::transport::tcp::inherited(port)? {
                Some(listener) => TcpListener::from_std(listener)?,
                None => TcpListener::bind(("127.0.0.1", port)).await?,
            };
            let addr = listener.local_addr()?;
            tracing::info!(%addr, data = %config.data_dir.display(), "ftll satellite listening");
            if let Some(doctor) = &config.doctor {
                let _ = doctor.port.set(addr.port());
            }
            listening(addr);
            Some(listener)
        }
        Listen::Stdio | Listen::Uplink => None,
    };

    let store = store::Store::open(&config.data_dir.join(config::DATABASE)).map_err(std::io::Error::other)?;
    // Loadouts: OpenCode starts on the last applied config, before the commander pushes again.
    let loadout_dir = config.data_dir.join(loadout::FOLDER);
    let prepared = (loadout_dir.clone(), setup.user_file.clone());
    let blobs = server::Blobs::new(config.data_dir.join(config::BLOBS));
    tokio::task::spawn_blocking(move || {
        // A crash mid-upload leaves a staged file behind; one satellite per folder, so none is in
        // use now.
        blobs.sweep_staged()?;
        loadout::prepare(&prepared.0, prepared.1.as_deref())
    })
    .await
    .map_err(std::io::Error::other)??;
    let (sink, events) = backends::channel();
    // S4: with how far each was told, so the backend picks up there.
    let sessions = store.session_marks().map_err(std::io::Error::other)?;
    let backend = start(sessions, sink).await?;
    let options = manage::Options {
        max_runtime_mode,
        scratch_dir: Some(config.data_dir.join(config::SCRATCH)),
        // Agent questions (U6)
        question_files: Some(config.data_dir.join(config::QUESTION_FILES)),
        settle_after: config.settle_after,
        database: Some(config.data_dir.join(config::DATABASE)),
        title_retry: None,
        // Thread extras (U4): the commander's `threads.settle_on_merge` decides; on until it says.
        keep_merged: false,
        // Diagnostics (N3/S5)
        doctor: config.doctor.clone(),
    };
    let orchestrator = Orchestrator::with_options(store, backend, options).map_err(std::io::Error::other)?;
    // git
    let default_prefix =
        std::env::var("FTLL_BRANCH_PREFIX").unwrap_or_else(|_| git::BRANCH_PREFIX.to_owned());
    orchestrator.git.configure(git::Config {
        worktrees: Some(config.data_dir.join(config::WORKTREES)),
        prefix: default_prefix.clone(),
        blobs: Some(config.data_dir.join(config::BLOBS)),
        ..git::Config::default()
    });
    tokio::spawn(orchestrator.clone().keep_checkpoints());
    // Scripts follow the log. Recover checkouts interrupted by a restart.
    tokio::spawn(orchestrator.clone().keep_scripts());
    orchestrator.recover_clones().await;
    // Loadouts
    let uplink_slot = mcp::UplinkSlot::default();
    let applier = {
        let blobs = server::Blobs::new(config.data_dir.join(config::BLOBS));
        let runs = orchestrator.clone() as Arc<dyn loadout::Runs>;
        let (gate, slot) = (orchestrator.gate.clone(), uplink_slot.clone());
        tokio::task::spawn_blocking(move || {
            loadout::Applier::open(
                loadout_dir,
                blobs,
                setup.user_file,
                runs,
                gate,
                setup.restarter,
                slot,
            )
        })
        .await
        .map_err(std::io::Error::other)??
    };
    // Settings and providers: the settings last applied, until the commander pushes again.
    orchestrator
        .settings
        .set_machine(MachineId(config.machine.clone()));
    if let Some(server) = setup.server {
        orchestrator.settings.set_server(server);
    }
    settings::take(&orchestrator, &applier.settings().await, &default_prefix);
    // A backend that stops answering is restarted through the loadout's gate.
    applier.watch_health();
    // BYOK (K1): the commander's accounts in this machine's OpenCode, watched for refreshes.
    let credentials = credentials::Credentials::new(
        MachineId(config.machine.clone()),
        orchestrator.clone(),
        Some(applier.clone()),
        uplink_slot.clone(),
        orchestrator.logins.clone(),
    );
    tokio::spawn(credentials.clone().watch(credentials::SCAN));

    tokio::spawn(orchestrator.clone().follow_backend(events));
    tokio::spawn(orchestrator.clone().keep_shelves(SHELF_TICK));
    // Resume at reset (U6): threads set to go on when their usage limit resets.
    tokio::spawn(
        orchestrator
            .clone()
            .keep_resumes(std::time::Duration::from_secs(15)),
    );
    tokio::spawn(orchestrator.clone().keep_titles());
    tokio::spawn(orchestrator.clone().keep_idle());
    // Composer: messages admitted before a restart that the backend may not have.
    tokio::spawn(orchestrator.clone().resume_outbox());
    // The first cleanup tick is immediate. Restore the saved rules before it runs.
    tokio::spawn(orchestrator.clone().keep_cleanup());
    // Baku (B1): an install that ends puts Baku's skill in the agents' config.
    {
        let applier = Arc::downgrade(&applier);
        let mut states = baku::auto::states();
        tokio::spawn(async move {
            while states.changed().await.is_ok() {
                let Some(applier) = applier.upgrade() else { return };
                applier.rewrite().await;
            }
        });
    }
    applier.on_settings(settings::hook(
        Arc::downgrade(&orchestrator),
        default_prefix,
        ftll_keychain::Keychain::open(&config.data_dir),
    ));
    #[cfg(feature = "test-seams")]
    if let Some(gh) = std::env::var_os("FTLL_GH") {
        orchestrator
            .git
            .configure_forge(Arc::new(git::forge::Gh::new(gh)), git::pr::Timing::default());
    }
    tokio::spawn(orchestrator.clone().keep_prs());
    // Onboarding
    let mut checkup = doctor::Doctor::new(
        MachineId(config.machine.clone()),
        config.data_dir.clone(),
        config.opencode.as_ref().map(|opencode| opencode.binary.clone()),
        setup.harness,
    );
    checkup.applier = Some(applier.clone());
    // Repos, not folders (G1): once, what each project from before is, as git goes.
    {
        let orchestrator = orchestrator.clone();
        tokio::spawn(async move { repos::migrate(&orchestrator).await });
    }
    let server = Arc::new(
        Server::new(MachineId(config.machine), orchestrator)
            .with_blobs(config.data_dir.join(config::BLOBS))
            // Builds (F2)
            .with_builds(
                config.data_dir.join("builds"),
                config.data_dir.join(config::BLOBS),
            )
            // Repos, not folders (G1)
            .with_repos(config.data_dir.join("repos"), config.data_dir.join(config::BLOBS))
            .with_uplink(uplink_slot)
            .with_loadout(applier)
            .with_doctor(Arc::new(checkup))
            .with_credentials(credentials)
            // Self-update (U6)
            .with_update(update::Updater::holding(config.data_dir.clone(), setup.handoff))
            // Build hosts and device mirrors (F1)
            .with_simlock(Some(devices::Source::Data(config.data_dir.clone())))
            // Fleet roles (F1): what it joined for, which its registration carries.
            .with_fleet(
                ftll_link::pairing::Joined::load(&config.data_dir)
                    .ok()
                    .flatten()
                    .and_then(|joined| joined.fleet),
            ),
    );
    if let Some(home) = setup.home {
        let _ = home.set(server.update_admission());
    }
    // Agent tools, for this machine's agents, forwarded up the uplink.
    let (tools, endpoint) = match tools {
        Some(bound) => bound,
        None => ftll_mcp::http::bind().await?,
    };
    tracing::info!(url = %endpoint.url, "ftll MCP server listening");
    let host = Arc::new(mcp::Host::new(
        server.orchestrator.clone(),
        server.machine.clone(),
        server.uplink.clone(),
    ));
    tokio::spawn(mcp::serve(tools, endpoint.token, host.clone()));
    // Baku (B1): scenes settle with their threads.
    tokio::spawn(baku::settle::keep(
        server.orchestrator.clone(),
        server.uplink.clone(),
    ));
    // Executor: the tunnel to the commander's, for this machine's agents.
    let (executor, executor_endpoint) = match setup.executor {
        Some(bound) => bound,
        None => ftll_mcp::http::bind().await?,
    };
    tracing::info!(url = %executor_endpoint.url, "executor tunnel listening");
    tokio::spawn(executor::serve(
        executor,
        executor_endpoint.token,
        host,
        server.uplink.clone(),
    ));
    // Commander: dial out to it beside serving clients. Refused for good, the satellite still runs.
    if let Some(dialer) = uplink {
        let server = server.clone();
        tokio::spawn(async move {
            uplink::run_over(server, dialer, None, uplink::HEARTBEAT, std::future::pending()).await;
        });
    } else if let Some(target) = target
        // SSH bootstrap (P2): over stdio, the commander is the one on the other end.
        && config.listen != Listen::Stdio
    {
        tokio::spawn(uplink::run(server.clone(), target, std::future::pending()));
    }
    let served = match (listener, config.listen) {
        (Some(listener), _) => server.serve(listener).await,
        // Reached through the commander only: runs until the process is told to stop.
        (None, Listen::Uplink) => std::future::pending().await,
        // SSH bootstrap (P2): the commander that started this over SSH, until it hangs up.
        (None, _) => uplink::run_stream(server.clone(), ftll_link::transport::stdio::current())
            .await
            .map_err(std::io::Error::other),
    };
    drop(lock);
    served
}
