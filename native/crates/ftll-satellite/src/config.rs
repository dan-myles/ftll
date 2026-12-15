//! `ftll satellite [--stdio] [--port N] [--data-dir PATH] [--name NAME] [--no-opencode]
//! [--opencode-bin PATH] [--commander ADDR]`
//!
//! Environment: `FTLL_PORT`, `FTLL_DATA_DIR` (default `~/.ftll`), `FTLL_MACHINE` (what `--name`
//! sets), `FTLL_AUTO_SETTLE_DAYS` (default 7; 0 never settles).
//!
//! Unnamed, a satellite takes the host's name the first time it starts and keeps it in its data
//! folder ([`MACHINE`]), since its machine id is its name: renaming the Mac later must not leave
//! its threads on a machine that never comes back ([`settled_name`]).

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
/// Files attached to answers to agent questions, a folder per thread (U6).
pub const QUESTION_FILES: &str = "question-files";
/// Blobs (content-addressed files) in the data folder.
pub const BLOBS: &str = "blobs";
/// The machine's name, kept beside the database once a satellite first starts unnamed.
pub const MACHINE: &str = "machine";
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
    /// The link to its commander on stdin and stdout, as a commander starts it over SSH
    /// (`ftll machines add --ssh`). The satellite stops when it closes.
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
    /// Empty until [`Config::settle_machine`] names it, when neither `--name` nor `FTLL_MACHINE`
    /// did.
    pub machine: String,
    /// How to start `opencode serve`, or `None` to run without an agent backend.
    pub opencode: Option<ServerConfig>,
    /// Settle threads idle this long; `None` never does.
    pub settle_after: Option<std::time::Duration>,
    // Commander
    /// The commander to dial and register with, as `host:port`; `None` runs on its own.
    pub commander: Option<String>,
    // Diagnostics (N3/S5)
    /// How `machine.diagnose` runs `ftll doctor` here; `None` refuses it. The `ftll` binary
    /// fills it in, as only it has the `doctor` command.
    pub doctor: Option<crate::diagnose::Doctor>,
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
            machine: ftll_link::machine::named().unwrap_or_default(),
            opencode: Some(ServerConfig::default()),
            settle_after: (settle_days > 0).then(|| std::time::Duration::from_secs(settle_days * 86_400)),
            commander: None,
            doctor: None,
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
                "--name" => {
                    config.machine = args
                        .next()
                        .map(|name| name.trim().to_owned())
                        .filter(|name| !name.is_empty())
                        .ok_or_else(|| usage("--name needs a name"))?
                }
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

impl Config {
    /// Names the machine when `--name` and `FTLL_MACHINE` didn't: see [`settled_name`].
    pub fn settle_machine(&mut self) -> std::io::Result<()> {
        if self.machine.is_empty() {
            // O2: a satellite that joined a commander is the machine it joined as, so
            // `ftll join <link> --name forge` then `ftll satellite` (as `ftll join` says to run
            // it, and as `ftll service install --role satellite` runs it) just works.
            let joined = ftll_link::pairing::Joined::load(&self.data_dir)?
                .filter(|joined| joined.role == ftll_protocol::link::Role::Satellite);
            self.machine = match joined {
                Some(joined) => joined.name,
                None => settled_name(&self.data_dir)?,
            };
        }
        Ok(())
    }
}

/// The name the satellite whose data is in `dir` goes by when nobody names it: the one kept in
/// `dir/machine`, else the host's name (`ftll_link::machine::local`), which it then keeps.
///
/// A data folder from before the name was kept was named by `HOSTNAME`, else `this-machine`
/// (macOS doesn't export `HOSTNAME`, so most Macs were `this-machine`). It keeps that name:
/// the commander knows its threads by it.
pub fn settled_name(dir: &std::path::Path) -> std::io::Result<String> {
    let file = dir.join(MACHINE);
    match std::fs::read_to_string(&file) {
        Ok(text) if !text.trim().is_empty() => return Ok(text.trim().to_owned()),
        Ok(_) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let name = if dir.join(DATABASE).exists() {
        std::env::var("HOSTNAME")
            .ok()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| ftll_link::machine::FALLBACK.to_owned())
    } else {
        ftll_link::machine::local()
    };
    std::fs::create_dir_all(dir)?;
    let staged = dir.join(format!("{MACHINE}.tmp"));
    std::fs::write(&staged, format!("{name}\n"))?;
    std::fs::rename(&staged, &file)?;
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// O2: `ftll join <link> --name forge`, then `ftll satellite` with no name, runs as forge.
    #[test]
    fn a_joined_satellite_runs_as_the_machine_it_joined_as() {
        let dir = std::env::temp_dir().join(format!("ftll-joined-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        ftll_link::pairing::Joined {
            commander: "10.0.0.2:7420".into(),
            fingerprint: String::new(),
            name: "forge".into(),
            role: ftll_protocol::link::Role::Satellite,
            joined: 1,
            endpoint: None,
            relay: None,
            addrs: Vec::new(),
            fleet: None,
        }
        .save(&dir)
        .unwrap();
        let mut config = Config::from_args(["--data-dir".to_owned(), dir.display().to_string()]).unwrap();
        if config.machine.is_empty() {
            config.settle_machine().unwrap();
            assert_eq!(config.machine, "forge");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_new_folder_takes_the_hosts_name_an_old_one_keeps_its_own_and_both_remember() {
        let root = std::env::temp_dir().join(format!("ftll-machine-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let fresh = root.join("fresh");
        let name = settled_name(&fresh).unwrap();
        assert_eq!(name, ftll_link::machine::local());
        assert_ne!(
            name,
            ftll_link::machine::FALLBACK,
            "the system names this machine"
        );
        std::fs::write(fresh.join(MACHINE), "renamed-by-hand\n").unwrap();
        assert_eq!(settled_name(&fresh).unwrap(), "renamed-by-hand");

        // An install from before: a database and no name kept. Unless HOSTNAME was exported,
        // it was `this-machine`, and stays so.
        let old = root.join("old");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join(DATABASE), b"").unwrap();
        let expected = std::env::var("HOSTNAME")
            .ok()
            .filter(|name| !name.trim().is_empty())
            .unwrap_or_else(|| ftll_link::machine::FALLBACK.to_owned());
        assert_eq!(settled_name(&old).unwrap(), expected);
        assert_eq!(
            std::fs::read_to_string(old.join(MACHINE)).unwrap().trim(),
            expected
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
