//! `ftll up [--listen lan|ADDR] [--port N] [--data-dir PATH] [--name NAME] [--no-opencode]
//! [--opencode-bin PATH]`
//!
//! This machine's FTLL, the default install: the commander and this machine's satellite (its home
//! satellite) in one process, joined by an in-memory link. Apps connect to the commander only, on
//! loopback port 7420 (and, with `--listen`, other machines over TLS); the satellite listens on
//! nothing. Data lives in `PATH/commander` and
//! `PATH/satellite` (`PATH` is `~/.ftll`, or `FTLL_DATA_DIR`); a satellite left in `PATH` itself by
//! an `ftll up` from before the commander moves into `PATH/satellite` first
//! ([`ftll_satellite::layout`]).

use std::net::SocketAddr;
use std::path::PathBuf;

use ftll_link::transport::memory;
use ftll_protocol::MachineId;

/// `ftll up`'s settings: the satellite's, and where the commander listens.
pub struct Up {
    pub satellite: ftll_satellite::Config,
    pub port: u16,
    pub parent: PathBuf,
    /// Where the commander listens besides loopback, when `--listen` said; else what the app
    /// chose last (dogfood follow-ups, F3).
    pub listen: Option<ftll_commander::Listen>,
    /// iroh and its relay.
    pub network: ftll_commander::NetworkSettings,
    // Export, import, backup (P3)
    /// `--override`: start although this commander was moved away.
    pub override_moved: bool,
}

/// Reads `ftll up`'s flags: a satellite's without `--stdio` and `--commander`, and the
/// commander's `--listen`.
pub fn config(args: Vec<String>) -> std::io::Result<Up> {
    let invalid = |message: &str| std::io::Error::new(std::io::ErrorKind::InvalidInput, message.to_owned());
    let mut listen = None;
    let mut override_moved = false;
    let mut network = ftll_commander::NetworkSettings::default();
    let mut rest = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if let Some(taken) = network.take(&arg, &mut args) {
            taken.map_err(|error| invalid(&error))?;
        } else if arg == "--override" {
            // Export, import, backup (P3)
            override_moved = true;
        } else if arg == "--listen" {
            let value = args
                .next()
                .ok_or_else(|| invalid("--listen needs lan or an address"))?;
            listen = Some(ftll_commander::Listen::parse(&value).map_err(|error| invalid(&error))?);
        } else {
            rest.push(arg);
        }
    }
    let args = rest;
    if args.iter().any(|arg| arg == "--commander") {
        return Err(invalid(
            "`ftll up` runs its own construct; use `ftll satellite --commander`",
        ));
    }
    let mut satellite = ftll_satellite::Config::from_args(args)?;
    let port = match satellite.listen {
        ftll_satellite::Listen::Port(port) => port,
        _ => {
            return Err(invalid(
                "`ftll up` listens on a port; use `ftll satellite --stdio` for a stdio link",
            ));
        }
    };
    let parent = satellite.data_dir.clone();
    satellite.data_dir = parent.join(ftll_satellite::layout::SATELLITE);
    satellite.listen = ftll_satellite::Listen::Uplink;
    Ok(Up {
        satellite,
        port,
        parent,
        listen,
        network,
        override_moved,
    })
}

/// Runs the commander and the home satellite until either stops. `listening` is told the
/// commander's address once it is bound, before the satellite starts its agents.
pub async fn run(mut up: Up, listening: impl FnOnce(SocketAddr)) -> std::io::Result<()> {
    let mut opencode = up.satellite.opencode.take();
    let parent = up.parent.clone();
    let lookup = tokio::task::spawn_blocking(move || {
        crate::shell_path::find_opencode(&mut opencode);
        let doctor = crate::doctor::for_satellite(&parent, opencode.as_ref());
        (opencode, doctor)
    });
    // A window from before the swap can still run the newly installed binary.
    if std::env::var_os(crate::service::rotate::LOG_VAR).is_none() {
        let root = up.parent.clone();
        if let Some(label) =
            tokio::task::spawn_blocking(move || ftll_release::service::owner(&root)).await??
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!("service {label} owns this construct. Check `ftll service status --label {label}`"),
            ));
        }
    }
    // The build both halves announce on their first link, found while the commander opens.
    ftll_link::build::warm();
    std::fs::create_dir_all(&up.parent)?;
    ftll_satellite::layout::adopt(&up.parent)?;
    // After `adopt`, so a data folder from before the commander keeps its machine's name.
    up.satellite.settle_machine()?;
    let commander_dir = up.parent.join(ftll_commander::config::FOLDER);
    let _lock = ftll_commander::lock_for_start(&commander_dir).await?;
    // Export, import, backup (P3): a commander moved away stays stopped, and so does this
    // machine's satellite beside it: it belongs to the new commander now.
    ftll_commander::backup::check_start(&commander_dir, up.override_moved).map_err(|error| {
        std::io::Error::other(format!(
            "{error}. This machine can still run threads for the new construct: `ftll join` its pairing link"
        ))
    })?;
    let home = MachineId(up.satellite.machine.clone());
    let commander =
        ftll_commander::Commander::open_with(&commander_dir, up.satellite.machine.clone(), Some(home))
            .await?;
    (up.satellite.opencode, up.satellite.doctor) = lookup.await.map_err(std::io::Error::other)?;
    // Auto-updates (U7)
    let home = ftll_satellite::update::Home::default();
    commander.set_updater(std::sync::Arc::new(crate::release::CommanderApply {
        home: Some(home.clone()),
        dir: commander_dir.clone(),
    }));
    // The home satellite's link: in memory, no port, no credential.
    let address = memory::Address::new();
    let mut accept = address.listen()?;
    let inproc = commander.clone();
    let links = tokio::spawn(async move {
        while let Some(stream) = accept.accept().await {
            inproc.clone().spawn_connection(stream);
        }
    });
    // Diagnostics (N3/S5): `ftll doctor` checks the port this commander took.
    let doctor_port = up.satellite.doctor.as_ref().map(|doctor| doctor.port.clone());
    let ready_dir = commander_dir.clone();
    let listening = move |addr: SocketAddr| {
        crate::release::ready(&ready_dir);
        if let Some(port) = doctor_port {
            let _ = port.set(addr.port());
        }
        listening(addr)
    };
    let result = tokio::select! {
        served = ftll_commander::listen_and_serve(commander.clone(), up.listen.as_ref(), up.port, &up.network, listening) => served,
        ran = ftll_satellite::run_via(up.satellite, |_| {}, Some(address), Some(home)) => ran,
    };
    links.abort();
    result
}
