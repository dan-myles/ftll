//! Reading and writing inside one folder, confined to it.
//!
//! Every operation opens the scope's folder once as a capability ([`cap_std::fs::Dir`]) and
//! resolves the relative path from there, component by component, refusing `..` past the folder,
//! absolute paths, and symlinks that lead outside it (a symlink inside it is followed). What is
//! read is checked on the open handle, so nothing swapped in between a check and the open is
//! read. These calls block: run them on the blocking pool.

use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};

use cap_std::ambient_authority;
use cap_std::fs::{Dir, OpenOptions};
use ftll_protocol::files::{
    self, Body, Citation, Entry, EntryKind, FileContent, MAX_ENTRIES, MAX_IMAGE, MAX_SAVE, MAX_TEXT,
};
use ftll_protocol::{ErrorCode, RpcError};
use sha2::{Digest, Sha256};

/// How much of a file's start decides whether it is binary.
const SNIFF: usize = 8 * 1024;

/// What an I/O error means to the client.
pub(crate) fn io_error(path: &str, error: &std::io::Error) -> RpcError {
    use std::io::ErrorKind as K;
    match error.kind() {
        K::NotFound => RpcError::new(ErrorCode::NotFound, format!("{path} isn't there")),
        // cap-std's answer to a path that leads outside the folder.
        K::PermissionDenied => RpcError::new(
            ErrorCode::Forbidden,
            format!("{path} is outside this folder, or can't be read"),
        ),
        _ => RpcError::new(ErrorCode::Internal, format!("{path}: {error}")),
    }
}

/// A relative path from a client, checked for shape: no absolute paths, no NUL, no `.git`
/// component (git's own files are git's), `/`-separated. Confinement itself is the capability's.
pub(crate) fn relative(path: &str) -> Result<PathBuf, RpcError> {
    if path.contains('\0') {
        return Err(RpcError::bad_request("a path may not contain NUL"));
    }
    let trimmed = path.trim_matches('/');
    if path.starts_with('/') && !trimmed.is_empty() || Path::new(path).is_absolute() {
        return Err(RpcError::bad_request(format!(
            "{path} is not relative to the folder"
        )));
    }
    let relative = PathBuf::from(if trimmed.is_empty() { "." } else { trimmed });
    for component in relative.components() {
        match component {
            Component::Normal(name) if name == ".git" => {
                return Err(RpcError::new(
                    ErrorCode::Forbidden,
                    "git's own folder is left to git",
                ));
            }
            Component::Prefix(_) | Component::RootDir => {
                return Err(RpcError::bad_request(format!(
                    "{path} is not relative to the folder"
                )));
            }
            _ => {}
        }
    }
    Ok(relative)
}

pub(crate) fn open_root(root: &Path) -> Result<Dir, RpcError> {
    Dir::open_ambient_dir(root, ambient_authority()).map_err(|error| {
        RpcError::new(
            ErrorCode::NotFound,
            format!("the folder {} can't be opened: {error}", root.display()),
        )
    })
}

// Dreaming: code drift (N3/S5)
/// A name can be missing only in a complete read of a regular text file.
/// Check all names at one path together, with a byte budget across the checkout.
pub fn missing(root: &Path, paths: &[Citation]) -> Result<files::Reply, RpcError> {
    if paths.len() > files::MAX_EXIST {
        return Err(RpcError::bad_request(format!(
            "ask about at most {} citations at once",
            files::MAX_EXIST
        )));
    }
    let base = open_root(root)?;
    let mut grouped = std::collections::BTreeMap::<&str, Vec<usize>>::new();
    for (index, citation) in paths.iter().enumerate() {
        if let Citation::Symbol { name, .. } = citation
            && (name.is_empty() || name.len() > files::MAX_QUERY)
        {
            return Err(RpcError::bad_request("expected a short identifier"));
        }
        grouped.entry(citation.path()).or_default().push(index);
    }
    let mut absent = vec![false; paths.len()];
    let mut unchecked = 0;
    let mut budget = 16 * files::MAX_GREP_FILE;
    for (path, indices) in grouped {
        let rel = relative(path)?;
        match base.metadata(&rel) {
            Ok(_) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
                ) =>
            {
                for index in indices {
                    absent[index] = true;
                }
                continue;
            }
            Err(error) => return Err(io_error(path, &error)),
        }
        let mut names = std::collections::HashMap::<&str, Vec<usize>>::new();
        for index in indices {
            if let Citation::Symbol { name, .. } = &paths[index] {
                names.entry(name).or_default().push(index);
            }
        }
        if names.is_empty() {
            continue;
        }
        let Some(text) = citation_text(&base, &rel, &mut budget) else {
            unchecked += names.values().map(Vec::len).sum::<usize>();
            continue;
        };
        // Any occurrence, even in a comment, is reason to keep the citation.
        for word in text.split(|c: char| c != '_' && !c.is_alphanumeric()) {
            names.remove(word);
            if names.is_empty() {
                break;
            }
        }
        for index in names.into_values().flatten() {
            absent[index] = true;
        }
    }
    let missing = paths
        .iter()
        .zip(absent)
        .filter(|(_, gone)| *gone)
        .map(|(path, _)| path.clone())
        .collect();
    Ok(files::Reply::Missing { missing, unchecked })
}

fn citation_text(base: &Dir, path: &Path, budget: &mut u64) -> Option<String> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.custom_flags(nix::libc::O_NONBLOCK);
    }
    let mut file = base.open_with(path, &options).ok()?.into_std();
    let meta = file.metadata().ok()?;
    let limit = files::MAX_GREP_FILE.min(*budget);
    if !meta.is_file() || meta.len() > limit {
        return None;
    }
    let before = meta.modified().ok()?;
    let mut bytes = Vec::new();
    let read = (&mut file).take(limit + 1).read_to_end(&mut bytes);
    *budget = budget.saturating_sub(bytes.len() as u64);
    read.ok()?;
    let after = file.metadata().ok()?;
    if bytes.len() as u64 != meta.len()
        || meta.len() != after.len()
        || after.modified().ok()? != before
        || bytes.contains(&0)
    {
        return None;
    }
    String::from_utf8(bytes).ok()
}

/// The entries of `dir` under `root`, folders first, then by name, with git's ignored ones marked.
pub fn list(root: &Path, dir: &str) -> Result<(Vec<Entry>, bool), RpcError> {
    let rel = relative(dir)?;
    let base = open_root(root)?;
    let read = base.read_dir(&rel).map_err(|e| io_error(dir, &e))?;
    let kept = not_ignored(root, &rel);
    let mut entries = Vec::new();
    let mut truncated = false;
    for entry in read {
        let Ok(entry) = entry else { continue };
        let Ok(name) = entry.file_name().into_string() else {
            // A name that isn't UTF-8 can't be named back on the wire.
            continue;
        };
        if name == ".git" {
            continue;
        }
        if entries.len() >= MAX_ENTRIES {
            truncated = true;
            break;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let (kind, size) = if file_type.is_symlink() {
            // Followed only while it stays inside the folder.
            match base.metadata(rel.join(&name)) {
                Ok(meta) if meta.is_dir() => (EntryKind::Dir, 0),
                Ok(meta) => (EntryKind::File, meta.len()),
                Err(_) => (EntryKind::Link, 0),
            }
        } else if file_type.is_dir() {
            (EntryKind::Dir, 0)
        } else {
            (EntryKind::File, entry.metadata().map(|m| m.len()).unwrap_or(0))
        };
        let ignored = kept.as_ref().is_some_and(|kept| !kept.contains(&name));
        entries.push(Entry {
            name,
            kind,
            size,
            ignored,
        });
    }
    entries.sort_by(|a, b| {
        (a.kind != EntryKind::Dir)
            .cmp(&(b.kind != EntryKind::Dir))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok((entries, truncated))
}

/// The names in `rel` that git's ignore rules (and `.ignore` files) keep, or `None` when they
/// can't be read. Only names: the listing itself comes from the capability.
fn not_ignored(root: &Path, rel: &Path) -> Option<HashSet<String>> {
    let dir = root.join(rel);
    let mut kept = HashSet::new();
    let walk = ignore::WalkBuilder::new(&dir)
        .max_depth(Some(1))
        .hidden(false)
        .parents(true)
        .follow_links(false)
        .build();
    for entry in walk {
        let entry = entry.ok()?;
        if entry.depth() == 1
            && let Some(name) = entry.file_name().to_str()
        {
            kept.insert(name.to_owned());
        }
    }
    Some(kept)
}

pub fn hash_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for byte in digest {
        use std::fmt::Write as _;
        let _ = write!(out, "{byte:02x}");
    }
    out
}

/// The MIME type of an image the app draws, by extension.
fn image_mime(path: &Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        _ => return None,
    })
}

/// Whether `bytes` read as text: UTF-8 with no NUL in its start.
pub(crate) fn is_text(bytes: &[u8]) -> bool {
    !bytes[..bytes.len().min(SNIFF)].contains(&0) && std::str::from_utf8(bytes).is_ok()
}

/// About how many bytes `text` takes as a JSON string: control characters become `\u00XX`.
fn json_len(text: &str) -> u64 {
    text.bytes()
        .map(|b| match b {
            b'"' | b'\\' | b'\n' | b'\r' | b'\t' => 2,
            0..=0x1f => 6,
            _ => 1,
        })
        .sum()
}

/// Reads at most `limit + 1` bytes of an open file.
fn read_capped(file: std::fs::File, limit: u64) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub fn read(root: &Path, path: &str) -> Result<FileContent, RpcError> {
    let rel = relative(path)?;
    let base = open_root(root)?;
    let file = base.open(&rel).map_err(|e| io_error(path, &e))?.into_std();
    // The handle's own metadata: what was opened, not what the path names now.
    let meta = file.metadata().map_err(|e| io_error(path, &e))?;
    if !meta.is_file() {
        return Err(RpcError::bad_request(format!("{path} is not a file")));
    }
    let size = meta.len();
    let content = |hash: String, body: Body| FileContent {
        path: path.trim_matches('/').to_owned(),
        size,
        hash,
        body,
    };
    if let Some(mime) = image_mime(&rel) {
        if size > MAX_IMAGE {
            return Ok(content(String::new(), Body::TooLarge { limit: MAX_IMAGE }));
        }
        let bytes = read_capped(file, MAX_IMAGE).map_err(|e| io_error(path, &e))?;
        if bytes.len() as u64 > MAX_IMAGE {
            return Ok(content(String::new(), Body::TooLarge { limit: MAX_IMAGE }));
        }
        use base64::Engine as _;
        let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
        return Ok(FileContent {
            size: bytes.len() as u64,
            ..content(
                hash_hex(&bytes),
                Body::Image {
                    mime: mime.to_owned(),
                    base64: encoded,
                },
            )
        });
    }
    if size > MAX_TEXT {
        return Ok(content(String::new(), Body::TooLarge { limit: MAX_TEXT }));
    }
    let bytes = read_capped(file, MAX_TEXT).map_err(|e| io_error(path, &e))?;
    if bytes.len() as u64 > MAX_TEXT {
        return Ok(content(String::new(), Body::TooLarge { limit: MAX_TEXT }));
    }
    let hash = hash_hex(&bytes);
    let size = bytes.len() as u64;
    if !is_text(&bytes) {
        return Ok(FileContent {
            size,
            ..content(hash, Body::Binary)
        });
    }
    let text = String::from_utf8(bytes).unwrap_or_default();
    // A reply must fit a frame; escapes can grow text a lot.
    if json_len(&text) > 3 * MAX_TEXT {
        return Ok(content(hash, Body::TooLarge { limit: MAX_TEXT }));
    }
    Ok(FileContent {
        size,
        ..content(hash, Body::Text { text })
    })
}

/// The message a stale save gets.
pub const STALE: &str =
    "This file changed on disk since you opened it, so your edit wasn't saved. Reload it to see the change.";

/// Saves `text` over `path` if its bytes still hash to `base`. Callers hold the path's write lock.
pub fn write(root: &Path, path: &str, text: &str, base: &str) -> Result<(String, u64), RpcError> {
    if text.len() > MAX_SAVE {
        return Err(RpcError::bad_request(format!(
            "this edit is over the {} KB that can be saved here",
            MAX_SAVE / 1024
        )));
    }
    let rel = relative(path)?;
    if rel == Path::new(".") {
        return Err(RpcError::bad_request("name a file to save"));
    }
    let dir = open_root(root)?;
    let file = dir.open(&rel).map_err(|e| io_error(path, &e))?.into_std();
    let meta = file.metadata().map_err(|e| io_error(path, &e))?;
    if !meta.is_file() {
        return Err(RpcError::bad_request(format!("{path} is not a file")));
    }
    if meta.len() > MAX_TEXT {
        return Err(RpcError::new(ErrorCode::Conflict, STALE));
    }
    let current = read_capped(file, MAX_TEXT).map_err(|e| io_error(path, &e))?;
    if hash_hex(&current) != base {
        return Err(RpcError::new(ErrorCode::Conflict, STALE));
    }
    let bytes = text.as_bytes();
    let linked = dir
        .symlink_metadata(&rel)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false);
    if linked {
        // Replacing a symlink with a file would break it: write through it, in place.
        let mut file = dir
            .open_with(&rel, OpenOptions::new().write(true).truncate(true))
            .map_err(|e| io_error(path, &e))?;
        file.write_all(bytes).map_err(|e| io_error(path, &e))?;
        file.sync_all().map_err(|e| io_error(path, &e))?;
    } else {
        // A temporary file beside it, renamed over it: a crash leaves the old file or the new.
        let name = rel
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| RpcError::bad_request(format!("{path} has no file name")))?;
        let parent = rel.parent().unwrap_or(Path::new(""));
        let temp = parent.join(format!(".{name}.ftll-{}", uuid::Uuid::new_v4().simple()));
        let written = (|| -> std::io::Result<()> {
            let mut out = dir.open_with(&temp, OpenOptions::new().write(true).create_new(true))?;
            out.write_all(bytes)?;
            out.sync_all()?;
            dir.set_permissions(&temp, cap_std::fs::Permissions::from_std(meta.permissions()))?;
            dir.rename(&temp, &dir, &rel)
        })();
        if let Err(error) = written {
            let _ = dir.remove_file(&temp);
            return Err(io_error(path, &error));
        }
    }
    Ok((hash_hex(bytes), bytes.len() as u64))
}

/// The absolute path of `path`, checked to be inside the folder: for handing to an editor.
pub fn resolve_inside(root: &Path, path: &str) -> Result<PathBuf, RpcError> {
    let rel = relative(path)?;
    let dir = open_root(root)?;
    // Reaching it through the capability proves it leads nowhere outside.
    dir.metadata(&rel).map_err(|e| io_error(path, &e))?;
    let full = std::fs::canonicalize(root.join(&rel)).map_err(|e| io_error(path, &e))?;
    if !full.starts_with(root) {
        return Err(io_error(
            path,
            &std::io::Error::from(std::io::ErrorKind::PermissionDenied),
        ));
    }
    Ok(full)
}
