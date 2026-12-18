//! Each launch runs a verified copy in its own private directory. The
//! directory lock excludes even a second supervisor during a Vault change.

use std::fs::{self, File};
use std::io;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::Path;
use std::process::Command;

use ftll_opencode::watchdog;
use tempfile::TempDir;

pub(super) struct Home {
    dir: TempDir,
    _lock: File,
}

impl Home {
    pub(super) fn open(data: &Path) -> io::Result<Self> {
        let root = data.canonicalize()?.join("cliproxy");
        match fs::DirBuilder::new().mode(0o700).create(&root) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                let meta = root.symlink_metadata()?;
                if !meta.is_dir() || meta.permissions().mode() & 0o077 != 0 {
                    return Err(io::Error::other("CLIProxy needs a private directory"));
                }
            }
            Err(error) => return Err(error),
        }
        let lock = File::open(&root)?;
        lock.try_lock()
            .map_err(|_| io::Error::other("another proxy owns this machine's logins"))?;
        for entry in fs::read_dir(&root)? {
            let entry = entry?;
            let name = entry.file_name();
            if entry.file_type()?.is_dir()
                && name
                    .to_str()
                    .and_then(|name| name.strip_prefix("run-"))
                    .is_some_and(|id| id.len() == 16 && id.bytes().all(|b| b.is_ascii_alphanumeric()))
            {
                reap(&entry.path())?;
                fs::remove_dir_all(entry.path())?;
            }
        }
        let dir = tempfile::Builder::new()
            .prefix("run-")
            .rand_bytes(16)
            .permissions(fs::Permissions::from_mode(0o700))
            .tempdir_in(root)?;
        Ok(Self { dir, _lock: lock })
    }

    pub(super) fn path(&self) -> &Path {
        self.dir.path()
    }

    pub(super) fn close(self) -> io::Result<()> {
        reap(self.path())?;
        self.dir.close()
    }
}

// Usually the watchdog has already reaped the server. If the watchdog
// itself died, only signal the recorded group leader running the exact
// executable in this launch's random directory. Never trust a pid alone.
fn reap(dir: &Path) -> io::Result<()> {
    let record = dir.join("pid");
    let text = match fs::read_to_string(record) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let Ok(pid) = text.parse::<u32>() else {
        return Ok(());
    };
    if pid <= 1 || !watchdog::group_alive(pid) {
        return Ok(());
    }
    let output = Command::new("ps")
        .args(["-ww", "-p", &text, "-o", "pgid=", "-o", "args="])
        .output()?;
    let expected = format!("{}/cli-proxy-api -local-model -config config.yaml", dir.display());
    let line = String::from_utf8_lossy(&output.stdout);
    if line
        .trim()
        .split_once(char::is_whitespace)
        .is_some_and(|(group, args)| group == text && args.trim_start() == expected)
    {
        watchdog::stop_group(pid, watchdog::GRACE);
    }
    Ok(())
}
