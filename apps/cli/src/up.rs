//! `ftll up [--listen lan|tailscale|ADDR] [--port N] [--data-dir PATH] [--name NAME] [--no-opencode]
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
}

/// Reads `ftll up`'s flags: a satellite's without `--stdio` and `--commander`, and the
/// commander's `--listen`.
pub fn config(args: Vec<String>) -> std::io::Result<Up> {
    let invalid = |message: &str| std::io::Error::new(std::io::ErrorKind::InvalidInput, message.to_owned());
    let mut listen = None;
    let mut network = ftll_commander::NetworkSettings::default();
    let mut rest = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if let Some(taken) = network.take(&arg, &mut args) {
            taken.map_err(|error| invalid(&error))?;
        } else if arg == "--listen" {
            let value = args
                .next()
                .ok_or_else(|| invalid("--listen needs lan, tailscale or an address"))?;
            listen = Some(ftll_commander::Listen::parse(&value).map_err(|error| invalid(&error))?);
        } else {
            rest.push(arg);
        }
    }
    let args = rest;
    if args.iter().any(|arg| arg == "--commander") {
        return Err(invalid(
            "`ftll up` runs its own commander; use `ftll satellite --commander`",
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
    })
}

/// Runs the commander and the home satellite until either stops. `listening` is told the
/// commander's address once it is bound, before the satellite starts its agents.
pub async fn run(mut up: Up, listening: impl FnOnce(SocketAddr)) -> std::io::Result<()> {
    std::fs::create_dir_all(&up.parent)?;
    ftll_satellite::layout::adopt(&up.parent)?;
    // After `adopt`, so a data folder from before the commander keeps its machine's name.
    up.satellite.settle_machine()?;
    let commander_dir = up.parent.join(ftll_commander::config::FOLDER);
    let _lock = ftll_commander::lock(&commander_dir)?;
    let home = MachineId(up.satellite.machine.clone());
    let commander =
        ftll_commander::Commander::open_with(&commander_dir, up.satellite.machine.clone(), Some(home))
            .await?;
    // The home satellite's link: in memory, no port, no credential.
    let address = memory::Address::new();
    let mut accept = address.listen()?;
    let inproc = commander.clone();
    let links = tokio::spawn(async move {
        while let Some(stream) = accept.accept().await {
            inproc.clone().spawn_connection(stream);
        }
    });
    let result = tokio::select! {
        served = ftll_commander::listen_and_serve(commander.clone(), up.listen.as_ref(), up.port, &up.network, listening) => served,
        ran = ftll_satellite::run_via(up.satellite, |_| {}, Some(address)) => ran,
    };
    links.abort();
    result
}
