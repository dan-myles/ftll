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

use ftll_blobs::Blobs;

/// Under the data folder: written with the satellite's pid each time it registers with its
/// commander, so a watchdog knows the new build came back.
pub const READY: &str = "update-ready";
/// Keep a refused satellite from repeatedly reinstalling a release that
/// failed to register and was rolled back by the watchdog.
const PENDING: &str = "update-pending";
/// Under the data folder: what the watchdog and the builds it starts print.
pub const LOG: &str = "update.log";
/// Under the data folder: left when an update couldn't put the old build back, saying what to
/// check. No update runs while it is there; a person deletes it once the binary works.
pub const BROKEN: &str = "update-broken";
/// How long the commander's binary may take to arrive.
const FETCH: Duration = Duration::from_secs(600);

/// The in-process satellite publishes its gate once its runs and builds are ready.
/// A Construct must hold off while its home satellite is still starting.
pub type Home = Arc<std::sync::OnceLock<Admission>>;

/// The same gate protects the last idle check on a joined satellite and on `ftll up`.
pub struct Admission {
    gate: Arc<crate::loadout::Gate>,
    runs: Arc<dyn crate::loadout::Runs>,
    host: Option<Arc<crate::build::host::Host>>,
}

impl Admission {
    pub fn new<B: ftll_backend::Backend>(
        orchestrator: &Arc<crate::Orchestrator<B>>,
        host: Option<Arc<crate::build::host::Host>>,
    ) -> Self {
        Self {
            gate: orchestrator.gate.clone(),
            runs: orchestrator.clone(),
            host,
        }
    }

    /// Hold the returned guard through restart. Never hold a writer while work
    /// drains: an active turn may itself need a build or another message.
    pub async fn try_idle(&self) -> Result<tokio::sync::OwnedRwLockWriteGuard<()>, (u32, u32)> {
        let closed = self.gate.try_close();
        let threads = self.runs.running().await as u32;
        let builds = self.host.as_ref().map_or(0, |host| host.running() as u32);
        match closed {
            Some(guard) if threads == 0 && builds == 0 => Ok(guard),
            _ => Err((threads, builds)),
        }
    }

    async fn idle(&self) -> tokio::sync::OwnedRwLockWriteGuard<()> {
        loop {
            if let Ok(closed) = self.try_idle().await {
                return closed;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }
}

/// Keep both the update claim and exclusive admission until the process exits.
pub(crate) type Handover = (Busy, tokio::sync::OwnedRwLockWriteGuard<()>);

/// What this machine needs to update itself.
#[derive(Debug)]
pub struct Updater {
    pub data_dir: PathBuf,
    /// The binary this process runs, found as it starts. On Linux `current_exe` reads
    /// `/proc/self/exe`, which names `<path> (deleted)` once an update has renamed the new build
    /// over it, so it can't be asked again after the swap.
    exe: Option<PathBuf>,
    /// An update is under way: fetched, installed or restarting. One at a time.
    busy: std::sync::atomic::AtomicBool,
}

/// This machine's one update under way, from [`Updater::begin`]. Fetching, installing and
/// restarting take it, so two updates at once can't share the staging file or keep each other's
/// new build as `.prev`. Dropping it ends the update.
#[derive(Debug)]
pub struct Busy(Arc<Updater>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.busy.store(false, std::sync::atomic::Ordering::Release);
    }
}

impl Updater {
    /// Starts an update, or refuses while another is under way or a failed one left
    /// [`BROKEN`].
    pub fn begin(self: &Arc<Self>) -> Result<Busy, RpcError> {
        if let Some(said) = broken(&self.data_dir) {
            return Err(RpcError::new(ErrorCode::Conflict, said));
        }
        self.busy
            .compare_exchange(
                false,
                true,
                std::sync::atomic::Ordering::Acquire,
                std::sync::atomic::Ordering::Relaxed,
            )
            .map_err(|_| {
                RpcError::new(
                    ErrorCode::Conflict,
                    "an update is already under way on this machine",
                )
            })?;
        Ok(Busy(self.clone()))
    }

    pub fn new(data_dir: PathBuf) -> Arc<Self> {
        let exe = std::env::current_exe().and_then(|exe| exe.canonicalize());
        if let Err(error) = &exe {
            tracing::warn!(%error, "can't tell which binary this process runs; it won't update itself");
        }
        Arc::new(Self {
            data_dir,
            exe: exe.ok(),
            busy: Default::default(),
        })
    }

    /// An updater for the binary at `exe`, for tests.
    #[cfg(test)]
    fn with_exe(data_dir: PathBuf, exe: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            data_dir,
            exe: Some(exe),
            busy: Default::default(),
        })
    }

    /// The binary this process started from.
    fn exe(&self) -> Result<PathBuf, RpcError> {
        self.exe
            .clone()
            .ok_or_else(|| RpcError::internal("can't tell which binary this process runs"))
    }

    /// Marks this process as registered: a watchdog waiting on it is done.
    pub async fn registered(&self) {
        let path = self.data_dir.join(READY);
        if let Err(error) = tokio::fs::write(&path, std::process::id().to_string()).await {
            tracing::warn!(%error, "writing the update-ready mark");
            return;
        }
        let pending = self.data_dir.join(PENDING);
        if tokio::fs::read_to_string(&pending).await.as_deref().ok() == Some(ftll_link::build::version()) {
            let _ = tokio::fs::remove_file(pending).await;
        }
    }

    /// Apply a manually offered build under the same idle gate as signed releases.
    pub(crate) async fn apply(
        self: &Arc<Self>,
        admission: Admission,
        blobs: &Blobs,
        link: &Link,
        blob: &BlobId,
        size: u64,
    ) -> Result<Handover, RpcError> {
        let busy = self.begin()?;
        // Refused before anything is downloaded.
        let exe = self.exe()?;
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
                    format!("the construct's binary is {offered} bytes, not {size}"),
                ));
            }
            Ok(other) => {
                return Err(RpcError::internal(format!(
                    "the construct answered with {other:?}"
                )));
            }
            Err(ftll_link::LinkError::Remote(error)) => return Err(error),
            Err(error) => return Err(RpcError::internal(error)),
        };
        blobs.fetch(link, &ticket, blob, size).await?;
        let (from, expected) = (blobs.path(blob), blob.as_str().to_owned());
        let closed = admission.try_idle().await.map_err(|_| {
            RpcError::new(
                ErrorCode::Conflict,
                "This machine is busy. Try again after its work finishes.",
            )
        })?;
        let updater = self.clone();
        tokio::task::spawn_blocking(move || {
            install_at(&exe, &from, &expected)
                .map_err(|error| RpcError::internal(format!("installing the new build: {error}")))?;
            updater.restart(&busy)?;
            Ok((busy, closed))
        })
        .await
        .map_err(RpcError::internal)?
    }

    /// Starts the watchdog on the new build; the caller answers, then ends this process. The
    /// watchdog runs from the old binary, kept as `.prev`: the new one is what it may have to undo.
    ///
    /// Called only after an install. If the watchdog doesn't start, the old binary goes back in
    /// place: this process keeps running it, and a later update must not keep the new build as
    /// `.prev` over it. Failures are also written to [`LOG`], beside what a watchdog writes, so
    /// they can be read where this process's own log can't.
    pub fn restart(&self, _busy: &Busy) -> Result<(), RpcError> {
        let started = self.start_watchdog();
        if let Err(error) = &started {
            let mut said = format!("update: couldn't start the watchdog: {}", error.message);
            match &self.exe {
                Some(exe) => match put_back(exe) {
                    Ok(()) => said.push_str("; the old build is back in place"),
                    Err(undo) => {
                        said.push_str(&format!("; and couldn't put the old build back: {undo}"));
                        mark_broken(&self.data_dir, exe, &undo);
                    }
                },
                None => said.push_str("; and can't tell which binary to put back"),
            }
            tracing::error!("{said}");
            use std::io::Write;
            if let Ok(mut log) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.data_dir.join(LOG))
            {
                let _ = writeln!(log, "{said}");
            }
        }
        started
    }

    fn start_watchdog(&self) -> Result<(), RpcError> {
        let exe = self.exe()?;
        let log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.data_dir.join(LOG))
            .map_err(RpcError::internal)?;
        let mut watch = std::process::Command::new(watchdog_of(&exe));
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
            .stdout(log.try_clone().map_err(RpcError::internal)?)
            .stderr(log);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            // Its own process group: it outlives this process and whatever started it.
            watch.process_group(0);
        }
        watch.spawn().map_err(RpcError::internal)?;
        tracing::info!("updating: the watchdog takes over; this build stops");
        Ok(())
    }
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
    std::fs::rename(&staged, &exe).map_err(fail)?;
    #[cfg(target_os = "macos")]
    ftll_release::install::warm_installed(&exe);
    Ok(())
}

/// What [`BROKEN`] says, when a failed update left it in `data_dir`.
pub fn broken(data_dir: &Path) -> Option<String> {
    let said = std::fs::read_to_string(data_dir.join(BROKEN)).ok()?;
    Some(said.trim().to_owned())
}

/// Leaves [`BROKEN`]: the binary at `exe` is a build that never ran, and the old one couldn't be put
/// back. Until a person checks it, a later update must not keep it as `.prev`.
fn mark_broken(data_dir: &Path, exe: &Path, undo: &std::io::Error) {
    let marker = data_dir.join(BROKEN);
    let said = format!(
        "An update couldn't put the old build back ({undo}), so {} may be a build that never ran. \
         Check that it runs (`{} --version`); the build before it is {} or, for an app, its .prev beside it. \
         Then delete {} to allow updates again.",
        exe.display(),
        exe.display(),
        prev_of(exe).display(),
        marker.display(),
    );
    if let Err(error) = std::fs::write(&marker, &said) {
        tracing::error!(%error, "couldn't leave the update-broken mark");
    }
}

/// Puts the build before an update back in place of `exe`: `<binary>.prev`, or `<app>.prev` when
/// an auto-update (U7) replaced the whole app.
fn put_back(exe: &Path) -> std::io::Result<()> {
    let prev = prev_of(exe);
    if prev.exists() {
        return std::fs::rename(prev, exe);
    }
    let target = ftll_release::install::Target::of(exe);
    ftll_release::install::undo(target.path()).map_err(|error| std::io::Error::other(error.to_string()))
}

/// The old build's binary, which the watchdog runs: `<binary>.prev`, or inside `<app>.prev` when
/// an auto-update (U7) replaced the whole app.
pub fn watchdog_of(exe: &Path) -> PathBuf {
    let prev = prev_of(exe);
    if prev.exists() {
        return prev;
    }
    if let ftll_release::install::Target::Bundle(bundle) = ftll_release::install::Target::of(exe)
        && let Ok(inside) = exe.strip_prefix(&bundle)
    {
        let old = ftll_release::install::prev_of(&bundle).join(inside);
        if old.exists() {
            return old;
        }
    }
    prev
}

// Auto-updates (U7)
impl Updater {
    /// Install this machine's asset from the linked Construct's release source.
    /// With no link, use the local source. Trust only this build's keys and a newer version than
    /// this one. Keep the returned guards until this process exits.
    pub(crate) async fn take_release(
        self: &Arc<Self>,
        admission: Admission,
        request: Option<(&str, &ftll_link::IncomingRequest)>,
        tag: &str,
    ) -> Result<Handover, RpcError> {
        let busy = self.begin()?;
        let wanted = tag
            .strip_prefix('v')
            .and_then(|s| ftll_release::Version::parse(s).ok())
            .ok_or_else(|| RpcError::new(ErrorCode::BadRequest, "Invalid FTLL release tag."))?;
        let tag = tag.to_owned();
        let label = tag.clone();
        let refused = move |error: ftll_release::Error| {
            let code = if error.refused() {
                ErrorCode::BadRequest
            } else {
                ErrorCode::Unreachable
            };
            RpcError::new(code, format!("release {label}: {error}"))
        };
        let pending = self.data_dir.join(PENDING);
        if request.is_none() && tokio::fs::read_to_string(&pending).await.ok() == Some(wanted.to_string()) {
            return Err(RpcError::new(
                ErrorCode::Conflict,
                "This release did not register. Check update.log before retrying.",
            ));
        }
        let source = match request {
            Some((api, _)) => ftll_release::Source::at(api),
            None => ftll_release::Source::github(),
        };
        let release = source.release(&tag).await.map_err(&refused)?;
        let current =
            ftll_release::Version::parse(ftll_link::build::version()).map_err(RpcError::internal)?;
        if release.tag != tag || release.version != wanted {
            return Err(RpcError::new(
                ErrorCode::BadRequest,
                "The release did not match the Construct's version.",
            ));
        }
        if !release.version.cmp_precedence(&current).is_gt() {
            return Err(RpcError::new(
                ErrorCode::Conflict,
                format!(
                    "this machine runs ftll {current}, not older than {}",
                    release.version
                ),
            ));
        }
        let exe = self.exe()?;
        let target = ftll_release::install::Target::of(&exe);
        let stage = self.data_dir.join("updates").join(&tag);
        let staged = async {
            let new = ftll_release::install::stage(&source, &release, &target, &stage)
                .await
                .map_err(&refused)?;
            // A joined machine can defer to the next idle tick. A refused
            // machine has no live link, so wait here until its own work ends.
            let closed = if let Some((_, incoming)) = request {
                let guard = admission
                    .try_idle()
                    .await
                    .map_err(|_| RpcError::new(ErrorCode::Expired, "Work started during the download."))?;
                if incoming.is_cancelled() {
                    return Err(RpcError::new(ErrorCode::Expired, "The update request ended."));
                }
                guard
            } else {
                admission.idle().await
            };
            Ok((new, closed))
        }
        .await;
        // Clean only this attempt's files while still holding the update
        // claim. Once a swap starts, finish even if the link disappears.
        let updater = self.clone();
        let result = tokio::task::spawn_blocking(move || {
            let result = (|| {
                let (new, closed) = staged?;
                std::fs::write(&pending, wanted.to_string()).map_err(RpcError::internal)?;
                let installed = ftll_release::install::Swap::put(&target, &new)
                    .map_err(refused)
                    .and_then(|_| updater.restart(&busy));
                if installed.is_err() {
                    let _ = std::fs::remove_file(&pending);
                }
                installed.map(|()| closed)
            })();
            let _ = std::fs::remove_dir_all(stage);
            result.map(|closed| (busy, closed))
        })
        .await
        .map_err(RpcError::internal)?;
        tracing::info!(version = %release.version, ok = result.is_ok(), "took the construct's release");
        result
    }
}

/// Where the binary before an update is kept.
pub fn prev_of(exe: &Path) -> PathBuf {
    let mut name = exe.file_name().unwrap_or_default().to_os_string();
    name.push(".prev");
    exe.with_file_name(name)
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::time::{Duration, Instant};

    use super::*;

    /// A stand-in build at `path`: a script that writes its arguments to `ran`, and says `name`.
    fn build(path: &Path, name: &str, ran: &Path) {
        std::fs::write(
            path,
            format!(
                "#!/bin/sh\n# {name}\nprintf '%s\\n' \"$@\" > '{}'\n",
                ran.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn installed(root: &Path) -> (Arc<Updater>, PathBuf, PathBuf) {
        let (bin, data) = (root.join("bin"), root.join("data"));
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let (exe, new, ran) = (bin.join("ftll"), root.join("new"), root.join("ran"));
        build(&exe, "old", &ran);
        build(&new, "new", &ran);
        let digest = ftll_link::build::file_digest(&new).unwrap();
        install_at(&exe, &new, &digest).unwrap();
        #[cfg(target_os = "macos")]
        {
            assert_eq!(std::fs::read_to_string(&ran).unwrap(), "--version\n");
            std::fs::remove_file(&ran).unwrap();
        }
        (Updater::with_exe(data, exe.clone()), exe, ran)
    }

    #[test]
    fn the_watchdog_runs_the_old_build_on_the_binary_this_process_started_from() {
        let root = tempfile::tempdir().unwrap();
        let (updater, exe, ran) = installed(root.path());
        // Not `current_exe`, which is this test binary, and on Linux names `<path> (deleted)`
        // once an update renamed a new build over it.
        updater.start_watchdog().unwrap();
        let deadline = Instant::now() + Duration::from_secs(60);
        let args = loop {
            if let Ok(args) = std::fs::read_to_string(&ran)
                && args.ends_with('\n')
            {
                break args;
            }
            assert!(Instant::now() < deadline, "the watchdog never ran");
            std::thread::sleep(Duration::from_millis(20));
        };
        let args: Vec<&str> = args.lines().collect();
        assert_eq!(args[0], "update-watch");
        assert_eq!(args[1..3], ["--exe", exe.to_str().unwrap()]);
        assert!(std::fs::read_to_string(prev_of(&exe)).unwrap().contains("# old"));
    }

    #[tokio::test]
    async fn only_registration_on_the_expected_version_clears_a_pending_update() {
        let root = tempfile::tempdir().unwrap();
        let updater = Updater::new(root.path().to_owned());
        let pending = root.path().join(PENDING);
        std::fs::write(&pending, "9999.1.0").unwrap();
        updater.registered().await;
        assert_eq!(std::fs::read_to_string(&pending).unwrap(), "9999.1.0");
        std::fs::write(&pending, ftll_link::build::version()).unwrap();
        updater.registered().await;
        assert!(!pending.exists());
    }

    #[test]
    fn one_update_at_a_time() {
        let root = tempfile::tempdir().unwrap();
        let updater = Updater::with_exe(root.path().to_owned(), root.path().join("ftll"));
        let first = updater.begin().unwrap();
        let second = updater.begin().unwrap_err();
        assert_eq!(second.code, ErrorCode::Conflict, "{}", second.message);
        drop(first);
        updater.begin().expect("free again once the first ended");
    }

    #[test]
    fn an_old_build_that_cant_go_back_stops_updates_until_a_person_clears_it() {
        let root = tempfile::tempdir().unwrap();
        let (updater, exe, _) = installed(root.path());
        // No old build to start a watchdog from or to put back.
        std::fs::remove_file(prev_of(&exe)).unwrap();
        let busy = updater.begin().unwrap();
        assert!(updater.restart(&busy).is_err());
        drop(busy);
        let refused = updater.begin().unwrap_err();
        assert_eq!(refused.code, ErrorCode::Conflict);
        assert!(
            refused.message.contains("couldn't put the old build back"),
            "{}",
            refused.message
        );
        assert!(
            refused.message.contains(BROKEN),
            "it says what to delete: {}",
            refused.message
        );
        std::fs::remove_file(updater.data_dir.join(BROKEN)).unwrap();
        updater.begin().expect("updates again once a person cleared it");
    }

    #[test]
    fn a_watchdog_that_doesnt_start_puts_the_old_build_back() {
        let root = tempfile::tempdir().unwrap();
        let (updater, exe, _) = installed(root.path());
        // The old build can't run: no watchdog starts from it.
        std::fs::set_permissions(prev_of(&exe), std::fs::Permissions::from_mode(0o644)).unwrap();
        let busy = updater.begin().unwrap();
        assert!(updater.restart(&busy).is_err());
        assert!(
            std::fs::read_to_string(&exe).unwrap().contains("# old"),
            "the old build is back"
        );
        assert!(!prev_of(&exe).exists());
        let log = std::fs::read_to_string(updater.data_dir.join(LOG)).unwrap();
        assert!(
            log.contains("couldn't start the watchdog") && log.contains("the old build is back in place"),
            "{log}"
        );
    }
}
