//! Memory files on disk, under `<commander>/projects/<project>/memory/`: a copy of each file's
//! current revision for people and tools to read. SQLite holds the truth; the disk follows it.
//!
//! A write goes to a fresh temp file beside its target (created exclusively, so never through a
//! link), is synced, then renamed over the target. The revision row commits after the rename. A
//! crash between the two leaves the disk ahead of SQLite; [`reconcile`] (on every start) puts
//! the disk back to the committed revision and removes temp files a crash left. The caller never
//! got a result for that write, so it retries it under the same `expected_revision`.
//!
//! No directory on the way, nor the target, may be a symbolic link: the commander's folder is
//! private (0700), and anything that put a link there is refused rather than followed.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use ftll_protocol::ProjectId;
use sha2::{Digest, Sha256};

/// Temp files end with this, so a start can sweep what a crash left.
const TEMP: &str = ".ftll-tmp";

/// Why a disk write didn't happen.
#[derive(Debug)]
pub enum DiskError {
    /// A link where a folder or the file should be.
    Symlink(PathBuf),
    Io(std::io::Error),
}

impl std::fmt::Display for DiskError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DiskError::Symlink(path) => write!(f, "{} is a symbolic link", path.display()),
            DiskError::Io(error) => write!(f, "{error}"),
        }
    }
}

impl From<std::io::Error> for DiskError {
    fn from(error: std::io::Error) -> Self {
        DiskError::Io(error)
    }
}

/// The folder name of `project`: its id when that is a plain name, else a hash of it.
fn component(project: &ProjectId) -> String {
    let id = project.as_str();
    let plain = !id.is_empty()
        && id.len() <= 64
        && !id.starts_with('.')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
    if plain {
        id.to_owned()
    } else {
        let digest = Sha256::digest(id.as_bytes());
        format!("p-{}", &hex(&digest)[..32])
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `project`'s memory root under the commander's folder `base`, relative parts first.
fn parts(project: &ProjectId) -> [String; 3] {
    ["projects".into(), component(project), "memory".into()]
}

/// Where `project`'s memory files live under the commander's folder `base`.
pub fn root(base: &Path, project: &ProjectId) -> PathBuf {
    parts(project)
        .iter()
        .fold(base.to_owned(), |dir, part| dir.join(part))
}

/// Makes each folder of `parts` under `base` that is missing, refusing any that is a link.
fn folders(base: &Path, parts: &[&str]) -> Result<PathBuf, DiskError> {
    let mut dir = base.to_owned();
    for part in parts {
        dir.push(part);
        match std::fs::symlink_metadata(&dir) {
            Ok(meta) if meta.file_type().is_symlink() => return Err(DiskError::Symlink(dir)),
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => {
                return Err(DiskError::Io(std::io::Error::other(format!(
                    "{} is not a folder",
                    dir.display()
                ))));
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let mut builder = std::fs::DirBuilder::new();
                #[cfg(unix)]
                std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
                builder.create(&dir)?;
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(dir)
}

static NEXT: AtomicU64 = AtomicU64::new(0);

/// Writes `text` as memory file `path` (checked by `check_path`) of `project`, atomically.
/// `crash` stops after the rename, as a crash there would, for tests.
pub fn write(base: &Path, project: &ProjectId, path: &str, text: &str, crash: bool) -> Result<(), DiskError> {
    let [a, b, c] = parts(project);
    let (folder, name) = match path.split_once('/') {
        Some((folder, name)) => (Some(folder), name),
        None => (None, path),
    };
    let mut chain = vec![a.as_str(), b.as_str(), c.as_str()];
    chain.extend(folder);
    let dir = folders(base, &chain)?;
    let target = dir.join(name);
    if std::fs::symlink_metadata(&target).is_ok_and(|meta| meta.file_type().is_symlink()) {
        return Err(DiskError::Symlink(target));
    }
    let temp = loop {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let temp = dir.join(format!(".{name}.{}-{n}{TEMP}", std::process::id()));
        // Exclusive: never opens through a link someone left at that name.
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
        {
            Ok(mut file) => {
                let written = file.write_all(text.as_bytes()).and_then(|()| file.sync_all());
                if let Err(error) = written {
                    let _ = std::fs::remove_file(&temp);
                    return Err(error.into());
                }
                break temp;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error.into()),
        }
    };
    if let Err(error) = std::fs::rename(&temp, &target) {
        let _ = std::fs::remove_file(&temp);
        return Err(error.into());
    }
    if let Ok(dir) = std::fs::File::open(&dir) {
        let _ = dir.sync_all();
    }
    if crash {
        return Err(DiskError::Io(std::io::Error::other(
            "stopped after the rename, as a crash would",
        )));
    }
    Ok(())
}

/// What `project`'s memory file `path` holds on disk, if it is a plain file there.
pub fn read(base: &Path, project: &ProjectId, path: &str) -> Option<String> {
    let file = root(base, project).join(path);
    let meta = std::fs::symlink_metadata(&file).ok()?;
    if !meta.is_file() {
        return None;
    }
    std::fs::read_to_string(file).ok()
}

/// Every project memory folder under the commander's folder `base`.
pub fn roots(base: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(base.join("projects")) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_dir()))
        .map(|entry| entry.path().join("memory"))
        .filter(|root| std::fs::symlink_metadata(root).is_ok_and(|meta| meta.is_dir()))
        .collect()
}

/// In the memory folder `root`, removes temp files a crash left and Markdown files that aren't
/// in `known` (paths no revision committed). Links are left alone and never followed.
pub fn sweep(root: &Path, known: &[&str]) {
    let mut dirs = vec![(root.to_owned(), None)];
    dirs.extend(
        ftll_protocol::hub::memory::FOLDERS
            .iter()
            .map(|f| (root.join(f), Some(*f))),
    );
    for (dir, folder) in dirs {
        if !std::fs::symlink_metadata(&dir).is_ok_and(|meta| meta.is_dir()) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            if !entry.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = match folder {
                Some(folder) => format!("{folder}/{name}"),
                None => name.clone(),
            };
            let stray = name.ends_with(".md") && !known.contains(&path.as_str());
            if name.ends_with(TEMP) || stray {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}
