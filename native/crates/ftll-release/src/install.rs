//! Putting a verified release in place of the running one. Blocking: call from `spawn_blocking`.
//!
//! A binary inside an app bundle is replaced with the whole app, so the app and its `ftll` stay
//! one build; any other binary is replaced on its own. The old one is kept beside it as `.prev`
//! (`ftll.prev`, `FTLL.app.prev`) until the next update, so a watchdog or the caller can put it
//! back.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{Error, Version};

/// Locked across a standalone Construct's handover to its update watchdog. Only a
/// live lock counts, so a crashed updater can never leave the desktop disabled.
pub const HANDOVER: &str = "update.lock";

/// What an update replaces for the binary at `exe`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// The binary itself.
    Binary(PathBuf),
    /// The app bundle it is in.
    Bundle(PathBuf),
}

impl Target {
    /// What replacing `exe` replaces.
    pub fn of(exe: &Path) -> Self {
        match exe
            .ancestors()
            .find(|dir| dir.extension().is_some_and(|ext| ext == "app"))
        {
            Some(bundle) if cfg!(target_os = "macos") => Target::Bundle(bundle.to_owned()),
            _ => Target::Binary(exe.to_owned()),
        }
    }

    /// The release asset this takes: the app zip, or this platform's tarball.
    pub fn asset(&self) -> Result<String, String> {
        match self {
            Target::Bundle(_) => Ok(crate::APP_ASSET.to_owned()),
            Target::Binary(_) => {
                crate::binary_asset().ok_or_else(|| "FTLL isn't released for this platform".to_owned())
            }
        }
    }

    /// The file or folder replaced.
    pub fn path(&self) -> &Path {
        match self {
            Target::Binary(path) | Target::Bundle(path) => path,
        }
    }
}

/// `path` with `.prev` after its name.
pub fn prev_of(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".prev");
    path.with_file_name(name)
}

/// Checks that `binary` runs here and is FTLL `version`.
pub fn says_version(binary: &Path, version: &Version) -> Result<(), Error> {
    let output = Command::new(binary)
        .arg("--version")
        .output()
        .map_err(|error| Error::Unpack(format!("the new build doesn't run here: {error}")))?;
    let said = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    if !output.status.success() || said != format!("ftll {version}") {
        return Err(Error::Unpack(format!(
            "the new build says {said:?}, not ftll {version}"
        )));
    }
    Ok(())
}

/// Let macOS check the installed file while the old process is still serving.
/// Even a rename can trigger another scan after the check in staging. This probe
/// is best effort. The watchdog still decides whether the new process is healthy.
#[cfg(target_os = "macos")]
pub fn warm_installed(binary: &Path) {
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    // A bare filename must never resolve to some other ftll on PATH.
    let Ok(binary) = std::path::absolute(binary) else {
        return;
    };
    let Ok(mut child) = Command::new(binary)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return;
    };
    // A digest-verified build may still be broken. Don't let it hold up the handover.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
        }
    }
}

/// Unpacks `asset` (downloaded and verified for `target`) into `stage`, checks it is `version`,
/// and returns what goes in place: a binary or an app.
pub fn unpack(target: &Target, asset: &Path, stage: &Path, version: &Version) -> Result<PathBuf, Error> {
    match target {
        Target::Bundle(_) => {
            let into = stage.join("app");
            let _ = std::fs::remove_dir_all(&into);
            let app = crate::unpack_app(asset, &into)?;
            says_version(&app.join("Contents/MacOS/ftll"), version)?;
            Ok(app)
        }
        Target::Binary(_) => {
            let binary = stage.join("ftll");
            crate::unpack_binary(asset, &binary)?;
            says_version(&binary, version)?;
            Ok(binary)
        }
    }
}

/// A new build put in place of an old one, kept as `.prev`.
#[derive(Debug)]
pub struct Swap {
    at: PathBuf,
}

impl Swap {
    /// Puts `new` (an unpacked binary or app) in place of `target`.
    pub fn put(target: &Target, new: &Path) -> Result<Self, Error> {
        let swap = match target {
            Target::Binary(at) => Self::binary(at, new),
            Target::Bundle(at) => Self::bundle(at, new),
        }?;
        #[cfg(target_os = "macos")]
        match target {
            Target::Binary(at) => warm_installed(at),
            Target::Bundle(at) => warm_installed(&at.join("Contents/MacOS/ftll")),
        }
        Ok(swap)
    }

    /// Copies `new` beside `at` and renames it over it, `at` copied to `.prev` first.
    fn binary(at: &Path, new: &Path) -> Result<Self, Error> {
        let dir = at
            .parent()
            .ok_or_else(|| Error::Unpack("the binary has no folder".into()))?;
        let name = at.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let staged = dir.join(format!(".{name}.new-{}", std::process::id()));
        let prev = prev_of(at);
        let result = (|| {
            std::fs::copy(new, &staged)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))?;
            }
            std::fs::File::open(&staged)?.sync_all()?;
            std::fs::copy(at, &prev)?;
            std::fs::rename(&staged, at)
        })();
        if let Err(error) = result {
            let _ = std::fs::remove_file(&staged);
            return Err(error.into());
        }
        Ok(Self { at: at.to_owned() })
    }

    /// Renames the app aside and the new one into its place: the app is never missing.
    fn bundle(at: &Path, new: &Path) -> Result<Self, Error> {
        let prev = prev_of(at);
        let _ = std::fs::remove_dir_all(&prev);
        std::fs::rename(at, &prev)?;
        if let Err(error) = std::fs::rename(new, at) {
            let _ = std::fs::rename(&prev, at);
            return Err(error.into());
        }
        Ok(Self { at: at.to_owned() })
    }

    /// The binary or app now in place.
    pub fn at(&self) -> &Path {
        &self.at
    }

    /// Puts the old build back.
    pub fn undo(&self) -> Result<(), Error> {
        undo(&self.at)
    }
}

/// Puts the build kept as `at`'s `.prev` back in place of `at`.
pub fn undo(at: &Path) -> Result<(), Error> {
    let prev = prev_of(at);
    if !prev.exists() {
        return Err(Error::Unpack(format!(
            "there's no {} to go back to",
            prev.display()
        )));
    }
    if at.is_dir() {
        std::fs::remove_dir_all(at)?;
    }
    std::fs::rename(&prev, at)?;
    Ok(())
}

/// Downloads `release`'s asset for `target` into `stage`, verifies it, unpacks it and checks it
/// is the release's version. Returns the binary or app to put in place.
pub async fn stage(
    source: &crate::Source,
    release: &crate::Release,
    target: &Target,
    stage: &Path,
) -> Result<PathBuf, Error> {
    let asset = target.asset().map_err(|reason| Error::NoAsset {
        tag: release.tag.clone(),
        asset: reason,
    })?;
    tokio::fs::create_dir_all(stage).await?;
    let file = source.fetch(release, &asset, stage).await?;
    let (target, stage, version) = (target.clone(), stage.to_owned(), release.version.clone());
    tokio::task::spawn_blocking(move || unpack(&target, &file, &stage, &version))
        .await
        .map_err(|error| Error::Unpack(error.to_string()))?
}
