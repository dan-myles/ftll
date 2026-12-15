//! Keeps a service's log within bounds. launchd and systemd append the role's output to one file
//! for as long as the service is installed; the role, told the file in [`LOG_VAR`], rotates it.
//!
//! The manager holds the file open in append mode, so it can't be renamed away: past [`LIMIT`]
//! bytes it is copied to `<log>.1` (older copies shift up to `<log>.KEEP`, the oldest dropped) and
//! then truncated. Every later write lands at the new end. A line written between the copy and the
//! truncation is lost; that is the price of not owning the file. `ftll service logs -f` starts
//! over when the file shrinks.

use std::path::{Path, PathBuf};
use std::time::Duration;

/// The variable a service sets to the file its output goes to.
pub const LOG_VAR: &str = "FTLL_SERVICE_LOG";
/// A log larger than this is rotated.
pub const LIMIT: u64 = 16 * 1024 * 1024;
/// Rotated copies kept.
pub const KEEP: u32 = 3;
/// How often the size is checked.
const EVERY: Duration = Duration::from_secs(60);

/// When running as a service (its log in [`LOG_VAR`]), checks the log now and then for as long
/// as the process lives, on a thread of its own.
pub fn spawn() {
    let Some(log) = std::env::var_os(LOG_VAR).map(PathBuf::from) else {
        return;
    };
    let spawned = std::thread::Builder::new()
        .name("ftll-log-rotation".into())
        .spawn(move || {
            loop {
                if let Err(error) = rotate(&log, LIMIT, KEEP) {
                    tracing::warn!(log = %log.display(), %error, "could not rotate the service log");
                }
                std::thread::sleep(EVERY);
            }
        });
    if let Err(error) = spawned {
        tracing::warn!(%error, "the service log won't be rotated");
    }
}

/// Rotates `log` if it is larger than `limit`, keeping `keep` copies. True if it rotated.
pub fn rotate(log: &Path, limit: u64, keep: u32) -> std::io::Result<bool> {
    let size = match std::fs::metadata(log) {
        Ok(metadata) => metadata.len(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(error),
    };
    if size <= limit || keep == 0 {
        return Ok(false);
    }
    let copy = |n: u32| {
        let mut name = log.as_os_str().to_owned();
        name.push(format!(".{n}"));
        PathBuf::from(name)
    };
    for n in (1..keep).rev() {
        match std::fs::rename(copy(n), copy(n + 1)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    std::fs::copy(log, copy(1))?;
    std::fs::OpenOptions::new().write(true).open(log)?.set_len(0)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    /// P1: the log the manager appends to stays bounded. Past the limit it is copied aside and
    /// truncated, the writer's next line lands at its start, and only `keep` copies stay.
    #[test]
    fn a_log_past_its_limit_is_rotated_under_its_writer() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("dev.ftll.up.log");
        // As launchd and systemd open it.
        let mut writer = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log)
            .unwrap();
        assert!(!super::rotate(&log, 100, 2).unwrap(), "nothing to rotate");
        for round in 0..4 {
            writer
                .write_all(format!("{round}{}\n", "x".repeat(150)).as_bytes())
                .unwrap();
            assert!(super::rotate(&log, 100, 2).unwrap());
            assert_eq!(std::fs::metadata(&log).unwrap().len(), 0);
        }
        writer.write_all(b"after\n").unwrap();
        assert_eq!(std::fs::read_to_string(&log).unwrap(), "after\n");
        let read = |n: u32| std::fs::read_to_string(dir.path().join(format!("dev.ftll.up.log.{n}")));
        assert!(read(1).unwrap().starts_with('3'), "the newest copy is .1");
        assert!(read(2).unwrap().starts_with('2'));
        assert!(read(3).is_err(), "only two copies are kept");
    }
}
