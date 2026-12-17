//! The commander role: the one machine in a fleet that knows every other, as `ftll commander`.
//! See `docs/COMMANDER.md`.
//!
//! Satellites dial in and register; the commander keeps a registry of them and a **mirror** of
//! each one's event log, pulled over `subscribe_log` and folded into the same projections the
//! satellite keeps. Clients talk only to the commander: their shell stream is the commander's own
//! log, into which every satellite's shell events are re-emitted, and their thread streams are
//! served from the mirrors, also while a satellite is offline.
//!
//! - [`config`]: flags, environment and the data folder (`~/.ftll/commander`).
//! - [`auth`]: who may link: TLS with a pinned certificate, the local token, paired devices and
//!   their scopes, pairing codes, approval and revocation.
//! - [`listen`]: where the commander listens (`--listen lan|ADDR`).
//! - [`network`]: iroh, its relay mode (`--relay auto|commander|n0|URL|off`), and each link's route.
//! - [`reach`]: who can reach it (this machine, or other machines too), chosen in the app and
//!   changed while it runs.
//! - [`relay`]: the commander's own iroh relay, run in this process.
//! - [`core`]: the state and every change to it, in SQLite, synchronous.
//! - [`registry`]: machines, their status and load.
//! - [`fleet`]: what the Machines screen shows: load over the last hour, backend health, and the
//!   whole fleet for `subscribe_fleet`.
//! - [`mirror`]: one satellite log's mirror.
//! - [`placement`]: logical projects, where threads run, and what clients see of both.
//! - [`outbox`]: commands queued for a machine that is offline (`delivery: when_online`).
//! - [`server`]: the listener, and clients' and satellites' links; [`server::router`] carries
//!   clients' commands to the satellite that runs them.
//! - [`hub`]: project hubs (swarms): the inbox fed from the mirrors, the wake loop, the circuit
//!   breaker, PM threads and their rotation, and the context every hub thread's session gets.
//! - [`tools`]: FTLL's agent tools (`ftll_thread`, `ftll_machine` and the rest of M1's, `ask_user`), which satellites
//!   forward their agents' calls to.
//! - [`loadout`]: loadouts, assignments and secrets, and pushing each satellite its config.
//! - [`build`]: builds on build hosts: the queue, placement on slots, cancel (F2).
//! - [`blobs`]: content-addressed files (skill files, for now), moved on lanes.
//! - [`executor`]: Executor, the one MCP server, run here and tunnelled to every satellite.
//! - [`catalog`]: every MCP server definition, and the gateway that lets Executor reach them.
//! - [`scheduler`]: automations: schedules, triggers and the actions they take, durable fires,
//!   webhooks, and agents' follow-up timers.
//! - [`setup`]: onboarding: its progress, the agent check (forwarded), importing agent setups.
//! - [`ssh`]: adding a machine over SSH, and the machines linked over an SSH session.
//!
//! The commander never depends on an agent backend: it runs no model (`tests/it/dependencies.rs`).

pub mod auth;
// Export, import, backup (P3)
pub mod backup;
pub mod blobs;
// Builds (F2)
pub mod build;
// Named swarms (H7)
pub mod captain;
pub mod catalog;
pub mod config;
pub mod core;
// BYOK (K1)
pub mod credentials;
// Build hosts and device mirrors (F1)
pub mod devices;
pub mod executor;
pub mod fleet;
// The fleet map (V2)
pub mod flows;
pub mod hub;
pub mod listen;
pub mod loadout;
pub mod mirror;
pub mod network;
pub mod outbox;
pub mod placement;
// Boat machines (V1)
pub mod provision;
// Threads across machines (A2): pushing to a satellite while its link is newest
mod push;
// Outbox and the decision queue
pub mod queue;
// Dogfood follow-ups (F3)
pub mod reach;
pub mod registry;
// Auto-updates (U7)
pub mod relay;
pub mod release;
// Automations
pub mod scheduler;
pub mod schema;
// Thread extras (U4)
pub mod search;
pub mod server;
pub mod setup;
// Settings and providers
pub mod settings;
// SSH bootstrap (P2)
mod slack;
pub mod ssh;
// Batches (H10)
pub mod swarm;
// Portable secrets (K2)
pub mod secrets;
// Issues agents file (I1)
pub mod feedback;
// Autopilot (AP1)
pub mod autopilot;
// The Chief of Staff (C1)
pub mod chief;
pub mod tools;
// Thread transfer (H9)
pub mod transfer;
// Self-update (U6)
pub mod update;
// Agents' visuals (V1)
pub mod visual;
// Threads across machines (A2): the hub, captain and batch loops' one driver
mod wake;
// Repos, not folders (G1)
pub mod repos;

use std::net::SocketAddr;

use ftll_protocol::LogId;

pub use config::{Config, DEFAULT_PORT};
pub use core::{Core, Generation, Registered};
pub use listen::Listen;
pub use network::Settings as NetworkSettings;
pub use server::Commander;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Store(#[from] ftll_store::StoreError),
    #[error("database: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("stored JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    // Fleet UI
    #[error("no machine {0} in this fleet")]
    NoMachine(ftll_protocol::MachineId),
    #[error("{0} is not a log id this construct can keep a mirror for")]
    BadLog(LogId),
    #[error("no mirror of {0}")]
    NoMirror(LogId),
    /// The link is no longer the one feeding this mirror: a newer link of the machine took over.
    #[error("a newer link feeds this mirror")]
    Superseded,
    /// A test seam stopped an ingest after its mirror commit ([`Core::crash_after_next_mirror`]).
    #[error("stopped after the mirror commit, as a crash would")]
    Crashed,
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Exclusive use of a commander's data folder until this guard is dropped.
#[must_use]
#[derive(Debug)]
pub struct CommanderLock(std::fs::File);

impl Drop for CommanderLock {
    fn drop(&mut self) {
        // A child between fork and exec can still hold a copy of the descriptor. Closing our
        // copy alone would leave the next start blocked until the child runs again.
        if let Err(error) = self.0.unlock() {
            tracing::warn!(%error, "could not unlock the construct's data folder");
        }
    }
}

/// Takes the commander's data folder `dir`, creating it. One commander per folder.
pub fn lock(dir: &std::path::Path) -> std::io::Result<CommanderLock> {
    private_dir(dir)?;
    let lock = std::fs::File::create(dir.join(config::LOCK))?;
    lock.try_lock().map_err(|error| match error {
        std::fs::TryLockError::WouldBlock => std::io::Error::new(
            std::io::ErrorKind::WouldBlock,
            format!("another ftll construct is using {}", dir.display()),
        ),
        std::fs::TryLockError::Error(error) => error,
    })?;
    let lock = CommanderLock(lock);
    // Export, import, backup (P3): a restore a crash cut short is finished before anything opens.
    backup::finish_pending(dir)?;
    Ok(lock)
}

/// Keep a managed process alive through transient contention. A failed exit
/// makes launchd or systemd start a fresh process every few seconds. Manual
/// starts and maintenance commands should still fail immediately.
pub async fn lock_for_start(dir: &std::path::Path) -> std::io::Result<CommanderLock> {
    use std::time::Duration;

    let managed = std::env::var_os(ftll_release::service::LOG_VAR).is_some();
    let mut delay = Duration::from_millis(200);
    loop {
        let folder = dir.to_owned();
        let result = tokio::task::spawn_blocking(move || lock(&folder)).await?;
        match result {
            Err(error) if managed && error.kind() == std::io::ErrorKind::WouldBlock => {
                if delay == Duration::from_millis(200) {
                    tracing::warn!("{error}, waiting for it to stop");
                }
                tokio::time::sleep(delay).await;
                delay = (delay * 2).min(Duration::from_secs(15));
            }
            other => return other,
        }
    }
}

/// Makes the commander's data folder `dir`, private to this user (0700): it holds the local
/// token, the certificate and keys. A folder already there with more open permissions (made by an
/// earlier version, 0755) is tightened; its parents keep theirs.
pub fn private_dir(dir: &std::path::Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        builder.mode(0o700);
        builder.create(dir)?;
        let mode = std::fs::metadata(dir)?.permissions().mode();
        if mode & 0o077 != 0 {
            tracing::info!(dir = %dir.display(), mode = format!("{:03o}", mode & 0o777), "made the construct's folder private");
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        }
        Ok(())
    }
    #[cfg(not(unix))]
    builder.create(dir)
}

/// Runs the commander `config` describes until a listener fails. `listening` is told the loopback
/// address once everything is bound, after the commander's data is open and recovered.
pub async fn run(config: Config, listening: impl FnOnce(SocketAddr)) -> std::io::Result<()> {
    run_with(config, listening, None).await
}

/// As [`run`], with the host's way to put a release in place (auto-updates, U7).
pub async fn run_with(
    config: Config,
    listening: impl FnOnce(SocketAddr),
    updater: Option<std::sync::Arc<dyn release::Apply>>,
) -> std::io::Result<()> {
    let lock = lock_for_start(&config.data_dir).await?;
    // Export, import, backup (P3): a commander moved away stays stopped.
    backup::check_start(&config.data_dir, config.override_moved)?;
    let commander = Commander::open(&config.data_dir, config.name.clone()).await?;
    if let Some(updater) = updater {
        commander.set_updater(updater);
    }
    let served = listen_and_serve(
        commander,
        config.listen.as_ref(),
        config.port,
        &config.network,
        listening,
    )
    .await;
    drop(lock);
    served
}

/// Binds `listen` on `port` for `commander` (loopback always), tells `listening` the loopback
/// address, and serves until a listener fails. `ftll commander` and `ftll up` both run on it.
pub async fn listen_and_serve(
    commander: std::sync::Arc<Commander>,
    listen: Option<&Listen>,
    port: u16,
    network: &network::Settings,
    listening: impl FnOnce(SocketAddr),
) -> std::io::Result<()> {
    // Self-update (U6): the build every link's welcome announces, found beside binding (Q2).
    ftll_link::build::warm();
    // Diagnostics (N3/S5): OpenTelemetry export, if the user set a receiver.
    settings::sync_otlp(&commander).await;
    // Dogfood follow-ups (F3): `--listen` when given, else what the app chose last.
    let dir = commander.read(|core| core.dir().to_path_buf()).await;
    let (listen, fixed) = reach::at_start(&dir, listen);
    let listen = &listen;
    let bound = listen::bind(listen, port).await?;
    commander
        .trust()
        .advertise(bound.advertise.clone(), bound.warning.clone());
    if network.transport == network::Transport::Iroh || network.relay != ftll_link::iroh::RelayChoice::Auto {
        // iroh runs beside TCP: pairing links name it, and devices that paired over TCP keep
        // working. `--transport tcp` with no `--relay` leaves it off.
        let bind = bound
            .listeners
            .first()
            .map(|listener| listener.local_addr())
            .transpose()?
            .map(|addr| addr.ip())
            .unwrap_or(bound.local.ip());
        let advertise = bound.advertise.host.parse().unwrap_or(bound.local.ip());
        let place = network::Place {
            bind,
            advertise,
            port: bound.local.port(),
            fixed: port != 0,
        };
        network::start(&commander, listen.clone(), place, network).await?;
    }
    tracing::info!(
        addr = %bound.local,
        pairing = %bound.advertise,
        fingerprint = %commander.trust().fingerprint(),
        log = %commander.log(),
        "ftll construct listening"
    );
    let local = bound.local;
    // Dogfood follow-ups (F3): the accept loops belong to the reach, which can move them.
    let (reach, mut failures) = reach::Reach::serve(&commander, dir, listen.clone(), fixed, bound);
    commander.set_reach(reach);
    listening(local);
    // Until a listener fails.
    failures.recv().await.unwrap_or(Ok(()))
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_child_between_fork_and_exec_cannot_extend_the_commander_lock() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let owner = super::lock(dir).unwrap();
        // A fork inherits the same open file description until exec closes the descriptor.
        let inherited = owner.0.try_clone().unwrap();
        assert!(super::lock(dir).is_err());
        drop(owner);
        let next = super::lock(dir).unwrap();
        drop(inherited);
        assert!(super::lock(dir).is_err());
        drop(next);
    }

    /// P1 and C2b: the commander's folder holds its token, certificate and keys. A new one is made
    /// 0700, and one an earlier version made 0755 is tightened when the commander opens it; an
    /// upload a crash cut off is swept then, and stored blobs stay.
    #[tokio::test]
    async fn opening_makes_the_folder_private_and_sweeps_cut_off_uploads() {
        let root = tempfile::tempdir().unwrap();
        let mode = |dir: &std::path::Path| std::fs::metadata(dir).unwrap().permissions().mode() & 0o777;
        let fresh = root.path().join("ftll").join("commander");
        drop(super::lock(&fresh).unwrap());
        assert_eq!(mode(&fresh), 0o700);

        let old = root.path().join("old");
        let blobs = old.join(crate::blobs::FOLDER);
        std::fs::create_dir_all(blobs.join("tmp")).unwrap();
        std::fs::set_permissions(&old, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(blobs.join("tmp").join("abc.1.0"), b"half").unwrap();
        std::fs::write(blobs.join("abc"), b"kept").unwrap();
        let commander = crate::Commander::open(&old, "hq").await.unwrap();
        assert_eq!(mode(&old), 0o700);
        assert_eq!(std::fs::read_dir(blobs.join("tmp")).unwrap().count(), 0);
        assert!(blobs.join("abc").is_file());
        drop(commander);
    }
}
