//! Drive files on disk, under `<commander>/captains/<id>/`: a copy of each file's current revision
//! for people and tools to read. SQLite holds the truth; the disk follows it.
//!
//! A write goes to a fresh temp file beside its target (created exclusively, so never through a
//! link), is synced, then renamed over the target. No folder on the way, nor the target, may be a
//! symbolic link. Ids and paths are checked before they get here ([`wire::check_id`],
//! [`wire::check_path`]): plain names, one folder deep at most.
//!
//! [`wire::check_id`]: ftll_protocol::captain::check_id
//! [`wire::check_path`]: ftll_protocol::captain::check_path

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use ftll_protocol::captain::{self as wire, CaptainId};

const FOLDER: &str = "captains";
const TEMP: &str = ".ftll-tmp";

static NEXT: AtomicU64 = AtomicU64::new(0);

/// Where `captain`'s Drive lives under the commander's folder `base`.
pub fn root(base: &Path, captain: &CaptainId) -> PathBuf {
    base.join(FOLDER).join(captain.as_str())
}

fn not_link(path: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(std::io::Error::other(format!(
            "{} is a symbolic link",
            path.display()
        ))),
        _ => Ok(()),
    }
}

/// Makes `dir` (under `base`) and each folder on the way, refusing links.
fn folders(base: &Path, parts: &[&str]) -> std::io::Result<PathBuf> {
    let mut dir = base.to_owned();
    for part in parts {
        dir.push(part);
        not_link(&dir)?;
        if !dir.is_dir() {
            let mut builder = std::fs::DirBuilder::new();
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
            match builder.create(&dir) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
    }
    Ok(dir)
}

/// Writes `text` as `captain`'s Drive file `path`, atomically.
pub fn write(base: &Path, captain: &CaptainId, path: &str, text: &str) -> std::io::Result<()> {
    if wire::check_id(captain).is_err() || wire::check_path(path).is_err() {
        return Err(std::io::Error::other("not a Drive path"));
    }
    let (folder, name) = match path.split_once('/') {
        Some((folder, name)) => (Some(folder), name),
        None => (None, path),
    };
    let mut parts = vec![FOLDER, captain.as_str()];
    parts.extend(folder);
    let dir = folders(base, &parts)?;
    let target = dir.join(name);
    not_link(&target)?;
    let temp = loop {
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let temp = dir.join(format!(".{name}.{}-{n}{TEMP}", std::process::id()));
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
        {
            Ok(mut file) => {
                if let Err(error) = file.write_all(text.as_bytes()).and_then(|()| file.sync_all()) {
                    let _ = std::fs::remove_file(&temp);
                    return Err(error);
                }
                break temp;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    };
    if let Err(error) = std::fs::rename(&temp, &target) {
        let _ = std::fs::remove_file(&temp);
        return Err(error);
    }
    Ok(())
}

/// What `captain`'s Drive file `path` holds on disk, if it is a plain file there.
pub fn read(base: &Path, captain: &CaptainId, path: &str) -> Option<String> {
    let file = root(base, captain).join(path);
    let meta = std::fs::symlink_metadata(&file).ok()?;
    meta.is_file().then(|| std::fs::read_to_string(file).ok())?
}

/// Removes `captain`'s Drive folder. Links are removed, never followed.
pub fn remove(base: &Path, captain: &CaptainId) {
    if wire::check_id(captain).is_err() {
        return;
    }
    let root = root(base, captain);
    if std::fs::symlink_metadata(&root).is_ok_and(|meta| meta.is_dir()) {
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// Removes the folders of captains not in `known`, and the temp files a crash left.
pub fn sweep(base: &Path, known: &[CaptainId]) {
    let Ok(entries) = std::fs::read_dir(base.join(FOLDER)) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !entry.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        if !known.iter().any(|c| c.as_str() == name) {
            let _ = std::fs::remove_dir_all(entry.path());
            continue;
        }
        let mut dirs = vec![entry.path()];
        dirs.extend(wire::FOLDERS.iter().map(|f| entry.path().join(f)));
        for dir in dirs {
            let Ok(files) = std::fs::read_dir(&dir) else {
                continue;
            };
            for file in files.flatten() {
                if file.file_name().to_string_lossy().ends_with(TEMP) {
                    let _ = std::fs::remove_file(file.path());
                }
            }
        }
    }
}
