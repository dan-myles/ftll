//! Self-update (U6): this machine takes its commander's build. `update.apply` names the
//! commander's binary as a blob; it is fetched over the link like a skill's files, checked against
//! its SHA-256, staged beside the running binary and renamed over it, the old one kept as
//! `<binary>.prev`. Then the satellite starts a watchdog (`ftll update-watch`) and exits. The
//! watchdog starts the new build with the same arguments and waits for it to register with the
//! commander (it writes [`READY`] each time it does); if that doesn't happen within
//! [`ftll_protocol::update::ROLLBACK_SECS`], it puts the old binary back and starts that.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use ftll_link::Link;
use ftll_protocol::lane::BlobId;
use ftll_protocol::machine::Uplink;
use ftll_protocol::{ErrorCode, Reply, RpcError};

use crate::server::blobs::Blobs;

/// Under the data folder: written with the satellite's pid each time it registers with its
/// commander, so a watchdog knows the new build came back.
pub const READY: &str = "update-ready";
/// Under the data folder: what the watchdog and the builds it starts print.
pub const LOG: &str = "update.log";
/// How long the commander's binary may take to arrive.
const FETCH: Duration = Duration::from_secs(600);

fn internal(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

/// What this machine needs to update itself.
#[derive(Debug)]
pub struct Updater {
    pub data_dir: PathBuf,
}

impl Updater {
    pub fn new(data_dir: PathBuf) -> Arc<Self> {
        Arc::new(Self { data_dir })
    }

    /// Marks this process as registered: a watchdog waiting on it is done.
    pub fn registered(&self) {
        let path = self.data_dir.join(READY);
        if let Err(error) = std::fs::write(&path, std::process::id().to_string()) {
            tracing::warn!(%error, "writing the update-ready mark");
        }
    }

    /// Fetches and installs blob `blob` as this machine's binary. On success the caller answers,
    /// then [`Updater::restart`]s.
    pub async fn apply(&self, blobs: &Blobs, link: &Link, blob: &BlobId, size: u64) -> Result<(), RpcError> {
        let ticket = match link
            .request_within::<_, Reply>(&Uplink::ConfigBlob { blob: blob.clone() }, FETCH)
            .await
        {
            Ok(Reply::Blob {
                ticket,
                size: offered,
            }) if offered == size => ticket,
            Ok(Reply::Blob { size: offered, .. }) => {
                return Err(RpcError::new(
                    ErrorCode::BadRequest,
                    format!("the commander's binary is {offered} bytes, not {size}"),
                ));
            }
            Ok(other) => return Err(internal(format!("the commander answered with {other:?}"))),
            Err(ftll_link::LinkError::Remote(error)) => return Err(error),
            Err(error) => return Err(internal(error)),
        };
        blobs.fetch(link, &ticket, blob, size).await?;
        let (from, expected) = (blobs.path(blob), blob.as_str().to_owned());
        tokio::task::spawn_blocking(move || install(&from, &expected))
            .await
            .map_err(internal)?
            .map_err(|error| internal(format!("installing the new build: {error}")))
    }

    /// Starts the watchdog on the new build, then ends this process. The watchdog runs from the
    /// old binary, kept as `.prev`: the new one is what it may have to undo.
    /// A failure is also written to [`LOG`], beside what a watchdog writes, so it can be read
    /// where this process's own log can't.
    pub fn restart(&self) -> Result<(), RpcError> {
        let started = self.start_watchdog();
        if let Err(error) = &started {
            use std::io::Write;
            if let Ok(mut log) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.data_dir.join(LOG))
            {
                let _ = writeln!(log, "update: couldn't start the watchdog: {}", error.message);
            }
        }
        started
    }

    fn start_watchdog(&self) -> Result<(), RpcError> {
        let exe = std::env::current_exe()
            .and_then(|e| e.canonicalize())
            .map_err(internal)?;
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.data_dir.join(LOG))
            .map_err(internal)?;
        let mut watch = std::process::Command::new(prev_of(&exe));
        watch
            .arg("update-watch")
            .arg("--exe")
            .arg(&exe)
            .arg("--pid")
            .arg(std::process::id().to_string())
            .arg("--ready")
            .arg(self.data_dir.join(READY))
            .arg("--lock")
            .arg(self.data_dir.join(crate::config::LOCK))
            .arg("--")
            .args(std::env::args_os().skip(1))
            .stdin(std::process::Stdio::null())
            .stdout(log.try_clone().map_err(internal)?)
            .stderr(log);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // Its own session: it outlives this process and whatever started it.
            watch.process_group(0);
        }
        watch.spawn().map_err(internal)?;
        tracing::info!("updating: the watchdog takes over; this build stops");
        Ok(())
    }
}

/// Puts `from` (whose SHA-256 must be `expected`) in place of the running binary, the old one
/// kept beside it as `.prev`. Blocking.
pub fn install(from: &Path, expected: &str) -> std::io::Result<()> {
    install_at(&std::env::current_exe()?.canonicalize()?, from, expected)
}

/// Puts `from` (whose SHA-256 must be `expected`) in place of the binary at `exe`, the old one
/// kept beside it as `.prev`. Blocking.
pub fn install_at(exe: &Path, from: &Path, expected: &str) -> std::io::Result<()> {
    let exe = exe.to_owned();
    let dir = exe
        .parent()
        .ok_or_else(|| std::io::Error::other("the binary has no folder"))?;
    let name = exe
        .file_name()
        .ok_or_else(|| std::io::Error::other("the binary has no name"))?
        .to_string_lossy()
        .into_owned();
    let staged = dir.join(format!(".{name}.new-{}", std::process::id()));
    std::fs::copy(from, &staged)?;
    let fail = |error: std::io::Error| {
        let _ = std::fs::remove_file(&staged);
        error
    };
    if ftll_link::build::file_digest(&staged).map_err(fail)? != expected {
        let _ = std::fs::remove_file(&staged);
        return Err(std::io::Error::other("the new build did not arrive whole"));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755)).map_err(fail)?;
    }
    std::fs::copy(&exe, prev_of(&exe)).map_err(fail)?;
    std::fs::rename(&staged, &exe).map_err(fail)
}

/// Where the binary before an update is kept.
pub fn prev_of(exe: &Path) -> PathBuf {
    let mut name = exe.file_name().unwrap_or_default().to_os_string();
    name.push(".prev");
    exe.with_file_name(name)
}
