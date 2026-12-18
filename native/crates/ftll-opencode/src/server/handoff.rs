//! D3: the file a daemon leaves for the next one when it holds its `opencode serve` over a planned
//! restart. It sits beside the pidfile, readable by this user only, and is taken (read, then
//! removed) by the next start, which adopts the server only if it would start one the same way.

use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};

use super::{Record, ServerConfig};
use crate::config::SECRET_PREFIX;
use crate::watchdog::RUNTIME;

/// Changes whenever what the file holds, or what a held watchdog expects, changes.
pub const VERSION: u32 = 1;
/// How long the watchdog, or a held server, gets to answer one step of a handoff.
pub const ANSWER_WAIT: Duration = Duration::from_secs(2);
/// How long a held server waits for the next daemon. An update's new build starts within a
/// second or two; one that hasn't adopted by then starts its own.
pub const HOLD_FOR: Duration = Duration::from_secs(60);

/// What the next daemon needs to reach a held server and decide whether to take it.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Handoff {
    pub version: u32,
    /// The server process: the next daemon checks it is still that process.
    pub server: Record,
    /// OpenCode's password, which this file alone carries out of the old process.
    pub password: String,
    /// The watchdog's loopback port, and the token a connection there presents.
    pub watchdog: u16,
    pub token: String,
    /// [`digest`]s of the config the server runs, without and with its secrets.
    pub base: String,
    pub full: String,
}

/// The handoff file for a server recorded in `pidfile`.
pub fn path(pidfile: &Path) -> PathBuf {
    let mut name = pidfile.as_os_str().to_owned();
    name.push(".handoff");
    PathBuf::from(name)
}

impl Handoff {
    /// Writes the file at `path`, readable by this user only. Blocking.
    pub fn write(&self, path: &Path) -> std::io::Result<()> {
        write_private(path, &serde_json::to_vec(self).map_err(std::io::Error::other)?)
    }
}

/// Puts `bytes` at `path` in one rename, readable by this user only. Blocking.
pub fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut staged = path.as_os_str().to_owned();
    staged.push(".new");
    let staged = PathBuf::from(staged);
    let _ = std::fs::remove_file(&staged);
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&staged)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    std::fs::rename(&staged, path)
}

/// A SHA-256 over everything `config` starts a server with: the binary (path, size and change
/// time), arguments, port, environment and the inherited variables the watchdog passes on. With
/// `secrets` false, FTLL's secret variables are left out: a new daemon learns them only once its
/// construct pushes them again. The values themselves never reach the file.
pub async fn digest(config: &ServerConfig, secrets: bool) -> String {
    let binary = tokio::fs::metadata(&config.binary).await.ok().map(|meta| {
        let changed = meta
            .modified()
            .ok()
            .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |at| at.as_nanos());
        (meta.len(), changed)
    });
    let mut env: Vec<_> = config
        .env
        .iter()
        .filter(|(name, _)| secrets || !name.to_string_lossy().starts_with(SECRET_PREFIX))
        .collect();
    env.sort();
    let mut hash = Sha256::new();
    let mut part = |bytes: &[u8]| {
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    };
    part(config.binary.as_os_str().as_encoded_bytes());
    part(format!("{binary:?} {:?} {:?}", config.port, config.extra_args).as_bytes());
    for (name, value) in env {
        part(name.as_encoded_bytes());
        part(value.as_encoded_bytes());
    }
    for name in RUNTIME {
        part(name.as_bytes());
        part(std::env::var_os(name).unwrap_or_default().as_encoded_bytes());
    }
    hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}
