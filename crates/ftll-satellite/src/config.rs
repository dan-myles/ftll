//! `ftll satellite [--stdio] [--port N] [--data-dir PATH] [--name NAME] [--no-opencode]
//! [--opencode-bin PATH] [--commander ADDR]`
//!
//! Environment: `FTLL_PORT`, `FTLL_DATA_DIR` (default `~/.ftll`), `FTLL_MACHINE` (what `--name`
//! sets), `FTLL_AUTO_SETTLE_DAYS` (default 7; 0 never settles).

use std::path::PathBuf;

use ftll_opencode::ServerConfig;

pub const DEFAULT_PORT: u16 = 7420;
/// The file names keep the retired `ftlld` name, so existing data folders open as they are.
pub const DATABASE: &str = "ftlld.sqlite";
/// Held while a satellite runs, so two never share a data folder.
pub const LOCK: &str = "ftlld.lock";
/// The `opencode serve` this satellite runs, so the next one can stop it if it survived.
pub const OPENCODE_PIDFILE: &str = "opencode.pid";
/// Under the data directory: one folder per scratch thread.
pub const SCRATCH: &str = "scratch";
/// Blobs (content-addressed files) in the data folder.
pub const BLOBS: &str = "blobs";
/// Where threads' worktrees go, one folder per project.
pub const WORKTREES: &str = "worktrees";
const AUTO_SETTLE_DAYS: u64 = 7;
/// The server for projects run without their own config, when one runs.
pub const OPENCODE_RESTRICTED_PIDFILE: &str = "opencode-without-project-config.pid";
/// OpenCode's own data, config, state and cache, apart from the user's OpenCode.
pub const OPENCODE_HOME: &str = "opencode";

/// Where a satellite takes its clients.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listen {
    /// TCP on loopback; port 0 picks a free one.
    Port(u16),
    /// One connection on stdin and stdout, as over SSH. The satellite stops when it closes.
    Stdio,
    // Commander
    /// No listener of its own: clients reach this satellite only through its commander, as
    /// `ftll up`'s home satellite.
    Uplink,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub listen: Listen,
    pub data_dir: PathBuf,
    pub machine: String,
    /// How to start `opencode serve`, or `None` to run without an agent backend.
    pub opencode: Option<ServerConfig>,
    /// Settle threads idle this long; `None` never does.
    pub settle_after: Option<std::time::Duration>,
    // Commander
    /// The commander to dial and register with, as `host:port`; `None` runs on its own.
    pub commander: Option<String>,
}

pub const USAGE: &str = "ftll satellite [--stdio] [--port N] [--data-dir PATH] [--name NAME] [--no-opencode] [--opencode-bin PATH] [--commander ADDR]";

fn usage(message: &str) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        format!("{message}\nusage: {USAGE}"),
    )
}

/// `~/.ftll`, or `FTLL_DATA_DIR`.
pub fn default_data_dir() -> std::io::Result<PathBuf> {
    if let Some(dir) = std::env::var_os("FTLL_DATA_DIR") {
        return Ok(PathBuf::from(dir));
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .ok_or_else(|| usage("set HOME or FTLL_DATA_DIR"))?;
    Ok(PathBuf::from(home).join(".ftll"))
}

impl Config {
    pub fn from_args(args: impl IntoIterator<Item = String>) -> std::io::Result<Self> {
        let port = match std::env::var("FTLL_PORT") {
            Ok(port) => port.parse().map_err(|_| usage("FTLL_PORT needs a number"))?,
            Err(_) => DEFAULT_PORT,
        };
        let settle_days = match std::env::var("FTLL_AUTO_SETTLE_DAYS") {
            Ok(days) => days
                .parse()
                .map_err(|_| usage("FTLL_AUTO_SETTLE_DAYS needs a number of days"))?,
            Err(_) => AUTO_SETTLE_DAYS,
        };
        let mut config = Config {
            listen: Listen::Port(port),
            data_dir: default_data_dir()?,
            machine: std::env::var("FTLL_MACHINE")
                .or_else(|_| std::env::var("HOSTNAME"))
                .unwrap_or_else(|_| "this-machine".into()),
            opencode: Some(ServerConfig::default()),
            settle_after: (settle_days > 0).then(|| std::time::Duration::from_secs(settle_days * 86_400)),
            commander: None,
        };
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--port" => {
                    config.listen = Listen::Port(
                        args.next()
                            .and_then(|p| p.parse().ok())
                            .ok_or_else(|| usage("--port needs a number"))?,
                    )
                }
                "--stdio" => config.listen = Listen::Stdio,
                "--name" => config.machine = args.next().ok_or_else(|| usage("--name needs a name"))?,
                "--data-dir" => {
                    config.data_dir = args
                        .next()
                        .ok_or_else(|| usage("--data-dir needs a path"))?
                        .into()
                }
                "--no-opencode" => config.opencode = None,
                "--opencode-bin" => {
                    let binary = args.next().ok_or_else(|| usage("--opencode-bin needs a path"))?;
                    config.opencode = Some(ServerConfig {
                        binary: binary.into(),
                        ..ServerConfig::default()
                    });
                }
                // Commander
                "--commander" => {
                    config.commander = Some(
                        args.next()
                            .filter(|addr| !addr.is_empty())
                            .ok_or_else(|| usage("--commander needs an address, such as 127.0.0.1:7420"))?,
                    )
                }
                other => return Err(usage(&format!("unknown argument {other}"))),
            }
        }
        Ok(config)
    }
}
