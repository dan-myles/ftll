//! `ftll commander [--listen lan|tailscale|ADDR] [--port N] [--data-dir PATH] [--name NAME]`
//!
//! Environment: `FTLL_DATA_DIR` (the data folder's parent, default `~/.ftll`), `FTLL_MACHINE`
//! (what `--name` sets).

use std::path::PathBuf;

pub use crate::listen::Listen;

pub const DEFAULT_PORT: u16 = 7420;
/// Under the parent data folder.
pub const FOLDER: &str = "commander";
/// Held while a commander runs, so two never share a data folder.
pub const LOCK: &str = "commander.lock";

pub const USAGE: &str = "ftll commander [--listen lan|tailscale|ADDR] [--port N] [--data-dir PATH] [--name NAME] \
     [--transport iroh|tcp] [--relay auto|commander|n0|off|URL] [--relay-port N] [--override]";

#[derive(Debug, Clone)]
pub struct Config {
    /// Where to listen besides loopback, when `--listen` said: then the app can't change it.
    /// `None` takes what the app chose last ([`crate::reach`]), loopback only at first. Other
    /// machines link over TLS or iroh and must pair first.
    pub listen: Option<Listen>,
    /// 0 picks a free port.
    pub port: u16,
    pub data_dir: PathBuf,
    pub name: String,
    /// iroh and its relay.
    pub network: crate::network::Settings,
    // Export, import, backup (P3)
    /// `--override`: start although this commander was moved away ([`crate::backup::check_start`]).
    pub override_moved: bool,
}

fn usage(message: &str) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::InvalidInput,
        format!("{message}\nusage: {USAGE}"),
    )
}

/// `~/.ftll/commander`, or `FTLL_DATA_DIR/commander`.
pub fn default_data_dir() -> std::io::Result<PathBuf> {
    if let Some(dir) = std::env::var_os("FTLL_DATA_DIR") {
        return Ok(PathBuf::from(dir).join(FOLDER));
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .ok_or_else(|| usage("set HOME or FTLL_DATA_DIR"))?;
    Ok(PathBuf::from(home).join(".ftll").join(FOLDER))
}

impl Config {
    pub fn from_args(args: impl IntoIterator<Item = String>) -> std::io::Result<Self> {
        let mut config = Config {
            listen: None,
            port: DEFAULT_PORT,
            data_dir: default_data_dir()?,
            name: ftll_link::machine::local(),
            network: crate::network::Settings::default(),
            override_moved: false,
        };
        let mut args = args.into_iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--listen" => {
                    let listen = args
                        .next()
                        .ok_or_else(|| usage("--listen needs lan, tailscale or an address"))?;
                    config.listen = Some(Listen::parse(&listen).map_err(|error| usage(&error))?)
                }
                "--port" => {
                    config.port = args
                        .next()
                        .and_then(|port| port.parse().ok())
                        .ok_or_else(|| usage("--port needs a number"))?
                }
                "--data-dir" => {
                    config.data_dir = args
                        .next()
                        .ok_or_else(|| usage("--data-dir needs a path"))?
                        .into()
                }
                "--name" => config.name = args.next().ok_or_else(|| usage("--name needs a name"))?,
                // Export, import, backup (P3)
                "--override" => config.override_moved = true,
                other => match config.network.take(other, &mut args) {
                    Some(taken) => taken.map_err(|error| usage(&error))?,
                    None => return Err(usage(&format!("unknown argument {other}"))),
                },
            }
        }
        Ok(config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_set_the_address_folder_and_name() {
        let args = [
            "--listen",
            "0.0.0.0",
            "--port",
            "0",
            "--data-dir",
            "/tmp/c",
            "--name",
            "hq",
        ];
        let config = Config::from_args(args.map(String::from)).unwrap();
        assert_eq!(
            (config.listen, config.port, config.data_dir, config.name.as_str()),
            (
                Some(Listen::Addr("0.0.0.0".parse().unwrap())),
                0,
                PathBuf::from("/tmp/c"),
                "hq"
            )
        );
        assert!(Config::from_args(["--listen".to_owned(), "wifi".to_owned()]).is_err());
        assert!(Config::from_args(["--port".to_owned(), "x".to_owned()]).is_err());
        assert!(Config::from_args(["--bogus".to_owned()]).is_err());
    }
}
