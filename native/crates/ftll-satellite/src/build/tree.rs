//! The machine a build's code is on: reading the thread's tree as blobs, a thin bundle of what
//! the host lacks, and placing artifacts that came back.
//!
//! The tree is the commit plus uncommitted work, as REAPI and `nix copy` think of it: `HEAD`,
//! `git diff --binary HEAD` (staged and unstaged tracked changes) and the untracked files git
//! doesn't ignore, packed. Each is content-addressed, so the same dirty state twice is the same
//! blobs and is sent once.

use std::path::{Path, PathBuf};

use ftll_protocol::build::{BlobRef, MAX_ARTIFACT, MAX_DIRTY, relative};
use ftll_protocol::fleet::Artifact;
use ftll_protocol::lane::BlobId;
use ftll_protocol::{ErrorCode, RpcError};

use super::pack;
use crate::git::run::{self, git};

/// A file under `blobs/tmp` that is removed unless it was stored.
pub(super) struct Staged(PathBuf);

impl Staged {
    pub(super) fn new(blobs: &Path, what: &str) -> std::io::Result<Self> {
        let dir = blobs.join("tmp");
        std::fs::create_dir_all(&dir)?;
        Ok(Self(
            dir.join(format!("build-{what}-{}", uuid::Uuid::new_v4().simple())),
        ))
    }

    pub(super) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Hashes `staged` into the blob store `blobs` (moving it), returning its id and size.
pub(super) fn store(blobs: &Path, staged: &Staged) -> std::io::Result<BlobRef> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = std::fs::File::open(&staged.0)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 256 * 1024];
    let mut size = 0u64;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        size += read as u64;
        hasher.update(&buffer[..read]);
    }
    let hex: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    let blob = BlobId::parse(&hex).expect("a sha-256 digest");
    let target = blobs.join(blob.as_str());
    if target.exists() {
        // The same bytes are here already: nothing to keep.
        std::fs::remove_file(&staged.0)?;
    } else {
        std::fs::rename(&staged.0, target)?;
    }
    Ok(BlobRef { blob, size })
}

/// Bytes into the blob store.
fn store_bytes(blobs: &Path, what: &str, bytes: &[u8]) -> std::io::Result<BlobRef> {
    let file = Staged::new(blobs, what)?;
    std::fs::write(&file.0, bytes)?;
    store(blobs, &file)
}

/// What a snapshot found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub commit: String,
    pub diff: Option<BlobRef>,
    pub untracked: Option<BlobRef>,
}

/// The tree in `dir` as blobs in `blobs`.
pub async fn snapshot(dir: &Path, blobs: &Path) -> Result<Snapshot, RpcError> {
    let commit = git(dir, ["rev-parse", "--verify", "HEAD^{commit}"])
        .output()
        .await
        .map_err(|error| {
            RpcError::bad_request(format!(
                "Builds need the code in git with at least one commit, and this checkout isn't: {error}"
            ))
        })?
        .trim()
        .to_owned();
    let diff = git(dir, ["diff", "--binary", "--no-ext-diff", "--no-color", "HEAD"])
        .cap(MAX_DIRTY as usize)
        .deadline(run::WRITE)
        .bytes()
        .await
        .map_err(|error| match error {
            run::GitError::TooLarge(_) => RpcError::bad_request(format!(
                "The uncommitted changes come to more than {} MB. Commit some of them first.",
                MAX_DIRTY >> 20
            )),
            other => RpcError::internal(other),
        })?;
    let listed = git(dir, ["ls-files", "--others", "--exclude-standard", "-z"])
        .deadline(run::WRITE)
        .bytes()
        .await
        .map_err(RpcError::internal)?;
    let untracked: Vec<String> = listed
        .split(|b| *b == 0)
        .filter(|p| !p.is_empty())
        .map(|p| String::from_utf8_lossy(p).into_owned())
        .collect();
    let (dir, blobs) = (dir.to_owned(), blobs.to_owned());
    tokio::task::spawn_blocking(move || {
        let diff = (!diff.is_empty())
            .then(|| store_bytes(&blobs, "diff", &diff))
            .transpose()
            .map_err(RpcError::internal)?;
        let untracked = if untracked.is_empty() {
            None
        } else {
            let file = Staged::new(&blobs, "untracked").map_err(RpcError::internal)?;
            let mut out =
                std::io::BufWriter::new(std::fs::File::create(&file.0).map_err(RpcError::internal)?);
            pack::pack(&dir, &untracked, &mut out, MAX_DIRTY).map_err(|error| {
                if error.kind() == std::io::ErrorKind::FileTooLarge {
                    RpcError::bad_request(format!(
                        "The untracked files come to more than {} MB. Ignore or commit some first.",
                        MAX_DIRTY >> 20
                    ))
                } else {
                    RpcError::internal(error)
                }
            })?;
            std::io::Write::flush(&mut out).map_err(RpcError::internal)?;
            drop(out);
            Some(store(&blobs, &file).map_err(RpcError::internal)?)
        };
        Ok(Snapshot {
            commit,
            diff,
            untracked,
        })
    })
    .await
    .map_err(RpcError::internal)?
}

/// A bundle of `commit` without what `not` (commits the host holds) reaches, as a blob.
pub async fn bundle(
    dir: &Path,
    blobs: &Path,
    build: &str,
    commit: &str,
    not: &[String],
) -> Result<BlobRef, RpcError> {
    let hex = |s: &str| s.len() >= 7 && s.len() <= 64 && s.bytes().all(|b| b.is_ascii_hexdigit());
    if !hex(commit)
        || !not.iter().all(|c| hex(c))
        || !build.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err(RpcError::bad_request("a bundle names commits by their hashes"));
    }
    // A bundle carries refs, so the commit gets one for as long as the bundle takes.
    let name = format!("refs/ftll/build/{build}");
    git(dir, ["update-ref", "--no-deref", &name, commit])
        .output()
        .await
        .map_err(RpcError::internal)?;
    let file = Staged::new(blobs, "bundle").map_err(RpcError::internal)?;
    let mut args = vec![
        "bundle".to_owned(),
        "create".to_owned(),
        "--quiet".to_owned(),
        file.0.to_string_lossy().into_owned(),
        name.clone(),
    ];
    // Only commits this checkout has can be left out.
    for have in not {
        if git(dir, ["cat-file", "-e", &format!("{have}^{{commit}}")])
            .output()
            .await
            .is_ok()
        {
            args.push(format!("^{have}"));
        }
    }
    let made = git(dir, args)
        .deadline(std::time::Duration::from_secs(600))
        .output()
        .await;
    let _ = git(dir, ["update-ref", "-d", &name]).output().await;
    made.map_err(RpcError::internal)?;
    let blobs = blobs.to_owned();
    tokio::task::spawn_blocking(move || store(&blobs, &file))
        .await
        .map_err(RpcError::internal)?
        .map_err(RpcError::internal)
}

/// Writes `files` (blobs in `blobs`) under `into` in the checkout `root`, confined to it.
pub async fn place(
    root: &Path,
    blobs: &Path,
    into: &str,
    files: Vec<Artifact>,
) -> Result<Vec<(String, u64)>, RpcError> {
    relative(into).map_err(|why| RpcError::bad_request(format!("into {into}: {why}")))?;
    for file in &files {
        relative(&file.path).map_err(|why| RpcError::bad_request(format!("{}: {why}", file.path)))?;
        if file.size > MAX_ARTIFACT {
            return Err(RpcError::bad_request(format!("{} is too large", file.path)));
        }
    }
    let (root, blobs, into) = (root.to_owned(), blobs.to_owned(), into.to_owned());
    tokio::task::spawn_blocking(move || -> Result<Vec<(String, u64)>, RpcError> {
        let root = std::fs::canonicalize(&root).map_err(RpcError::internal)?;
        // The folder itself, made without following a symlink out of the checkout.
        let marker = format!("{into}/.ftll");
        let folder = place_parents(&root, &marker)?;
        let folder = folder.parent().expect("under into").to_path_buf();
        let mut written = Vec::new();
        for file in files {
            let source = blobs.join(file.blob.as_str());
            let mut reader = std::fs::File::open(&source)
                .map_err(|_| RpcError::new(ErrorCode::NotFound, format!("{} hasn't arrived", file.path)))?;
            if file.dir {
                let unpacked = pack::unpack(&folder, &mut reader).map_err(RpcError::internal)?;
                written.push((file.path.clone(), unpacked.len() as u64));
            } else {
                let name = Path::new(&file.path)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .ok_or_else(|| RpcError::bad_request(format!("{} has no file name", file.path)))?;
                pack::write_one(&folder, &name, 0o755, &mut reader, file.size).map_err(RpcError::internal)?;
                written.push((format!("{into}/{name}"), file.size));
            }
        }
        Ok(written)
    })
    .await
    .map_err(RpcError::internal)?
}

/// Creates the folders above `path` in `root` and refuses a symlink among them.
fn place_parents(root: &Path, path: &str) -> Result<PathBuf, RpcError> {
    let mut at = root.to_path_buf();
    let rel = Path::new(path);
    for part in rel.parent().unwrap_or(Path::new("")).components() {
        at.push(part);
        match std::fs::symlink_metadata(&at) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(RpcError::bad_request(format!(
                    "{} is a symlink; artifacts aren't written through one",
                    at.display()
                )));
            }
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => {
                return Err(RpcError::bad_request(format!(
                    "{} is a file, not a folder",
                    at.display()
                )));
            }
            Err(_) => std::fs::create_dir(&at).map_err(RpcError::internal)?,
        }
    }
    Ok(root.join(rel))
}
