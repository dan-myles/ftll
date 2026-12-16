//! A message's attachments checked and resolved on this machine before the backend gets them.
//!
//! - [`check`]: the text and the bytes the client sent are within the limits.
//! - [`resolve`]: paths become what the backend gets. A path names something in the project: a
//!   relative path, or an absolute one under the project folder however it is spelled (through a
//!   symlink to the folder, or in another case on a case-insensitive disk), matched by file
//!   identity. Everything is then opened through a [`Dir`] on the project folder, which refuses
//!   any path that leads outside it (`..`, absolute paths, symlinks out), so a file is read from
//!   where it was checked. Files go as bytes, read once and never past the message's byte budget.
//!   Folders don't go at all: the prompt names them by their project-relative path, and the agent
//!   reads them with its own tools under the thread's permissions.
//!
//! [`resolve`] touches the disk: call it through [`resolve_off_thread`] from async code.

use std::io::Read;
use std::path::{Path, PathBuf};

use bytes::Bytes;
use cap_std::ambient_authority;
use cap_std::fs::Dir;
use ftll_backend::PromptFile;
use ftll_protocol::composer::{
    MAX_ATTACHMENT_BYTES, MAX_ATTACHMENTS, MAX_MESSAGE_BYTES, MAX_PROMPT_CHARS, mime_for,
};
use ftll_protocol::{Attachment, AttachmentKind, AttachmentMeta, ErrorCode, RpcError};
use serde::{Deserialize, Serialize};

fn megabytes(bytes: usize) -> usize {
    bytes / (1024 * 1024)
}

fn inline_bytes(attachments: &[Attachment]) -> usize {
    attachments
        .iter()
        .map(|a| match a {
            Attachment::Inline { data, .. } => data.len(),
            Attachment::Path { .. } | Attachment::Skill { .. } => 0,
        })
        .sum()
}

/// Rejects a message the agent can't take: empty, too long, too many attachments, or too many
/// bytes, one by one or in all.
pub fn check(text: &str, attachments: &[Attachment]) -> Result<(), RpcError> {
    if text.trim().is_empty() && attachments.is_empty() {
        return Err(RpcError::bad_request("the message is empty"));
    }
    let chars = text.chars().count();
    if chars > MAX_PROMPT_CHARS {
        return Err(RpcError::bad_request(format!(
            "the message has {chars} characters; the limit is {MAX_PROMPT_CHARS}. Attach long text as a file."
        )));
    }
    if attachments.len() > MAX_ATTACHMENTS {
        return Err(RpcError::bad_request(format!(
            "a message can carry at most {MAX_ATTACHMENTS} attachments"
        )));
    }
    for attachment in attachments {
        if let Attachment::Inline { name, data, .. } = attachment
            && data.len() > MAX_ATTACHMENT_BYTES
        {
            return Err(RpcError::bad_request(format!(
                "{name} is {} MB; one attachment can be at most {} MB",
                megabytes(data.len()),
                megabytes(MAX_ATTACHMENT_BYTES)
            )));
        }
    }
    let total = inline_bytes(attachments);
    if total > MAX_MESSAGE_BYTES {
        return Err(over_total(total));
    }
    Ok(())
}

fn over_total(bytes: usize) -> RpcError {
    RpcError::bad_request(format!(
        "the attachments come to over {} MB; a message can carry at most {} MB",
        megabytes(bytes),
        megabytes(MAX_MESSAGE_BYTES)
    ))
}

/// What a message carries once its paths are resolved: files as bytes, and the folders it names.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resolved {
    /// Inline attachments only.
    pub files: Vec<Attachment>,
    /// Project-relative folders, `/`-separated.
    pub folders: Vec<String>,
}

impl Resolved {
    /// What the transcript shows of the message's attachments: each file at the position its bytes
    /// are kept, then the folders.
    pub fn metas(&self) -> Vec<AttachmentMeta> {
        let folders = self.folders.iter().map(|folder| AttachmentMeta {
            name: format!("{folder}/"),
            kind: AttachmentKind::Path,
            size: None,
            mime: None,
        });
        self.files.iter().map(Attachment::meta).chain(folders).collect()
    }

    /// The message's text with the folders it names, for the agent to read itself.
    pub fn prompt_text(&self, text: &str) -> String {
        if self.folders.is_empty() {
            return text.to_owned();
        }
        let named: Vec<String> = self.folders.iter().map(|f| format!("`{f}/`")).collect();
        format!(
            "{text}\n\nFolders in the project to look at: {}",
            named.join(", ")
        )
    }
}

#[cfg(unix)]
fn same_file(a: &std::fs::Metadata, b: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    a.dev() == b.dev() && a.ino() == b.ino()
}

#[cfg(not(unix))]
fn same_file(_: &std::fs::Metadata, _: &std::fs::Metadata) -> bool {
    false
}

/// `path` relative to the project folder `root`: as given when relative, and for an absolute
/// path, the part under whichever of its folders is the project folder itself, found by file
/// identity so a symlinked or differently cased spelling of the project still counts.
fn relative(root: &Path, path: &str) -> Result<PathBuf, RpcError> {
    let given = Path::new(path);
    if !given.is_absolute() {
        return Ok(given.to_path_buf());
    }
    let outside = || RpcError::bad_request(format!("{path} is outside the project"));
    let target = given
        .canonicalize()
        .map_err(|_| RpcError::bad_request(format!("{path} doesn't exist")))?;
    let root_canonical = root.canonicalize().map_err(|_| outside())?;
    if let Ok(inside) = target.strip_prefix(&root_canonical) {
        return Ok(inside.to_path_buf());
    }
    let root_identity = std::fs::metadata(&root_canonical).map_err(|_| outside())?;
    for folder in target.ancestors().skip(1) {
        if std::fs::metadata(folder).is_ok_and(|m| same_file(&m, &root_identity)) {
            let inside = target.strip_prefix(folder).map_err(|_| outside())?;
            return Ok(inside.to_path_buf());
        }
    }
    Err(outside())
}

fn open_error(path: &str, error: &std::io::Error) -> RpcError {
    match error.kind() {
        std::io::ErrorKind::NotFound => RpcError::bad_request(format!("{path} doesn't exist in the project")),
        // cap-std's answer to a path, or a symlink on it, that leads out of the folder.
        std::io::ErrorKind::PermissionDenied => {
            RpcError::bad_request(format!("{path} is outside the project"))
        }
        _ => RpcError::bad_request(format!("{path} can't be read: {error}")),
    }
}

/// Each path resolved inside the project: files read into bytes, folders named. Blocking.
pub fn resolve(root: &str, attachments: &[Attachment]) -> Result<Resolved, RpcError> {
    let mut resolved = Resolved::default();
    // `$` skills (U6): a skill goes as it is, like bytes.
    if attachments.iter().all(|a| !matches!(a, Attachment::Path { .. })) {
        resolved.files = attachments.to_vec();
        return Ok(resolved);
    }
    let root_path = Path::new(root);
    let project = Dir::open_ambient_dir(root_path, ambient_authority())
        .map_err(|e| RpcError::bad_request(format!("the project folder {root} can't be opened: {e}")))?;
    let mut budget = MAX_MESSAGE_BYTES.saturating_sub(inline_bytes(attachments));
    for attachment in attachments {
        let Attachment::Path { path } = attachment else {
            resolved.files.push(attachment.clone());
            continue;
        };
        let rel = relative(root_path, path)?;
        // Opened once, through the project; what is read is what was opened.
        let file = project.open(&rel).map_err(|e| open_error(path, &e))?;
        let metadata = file.metadata().map_err(|e| open_error(path, &e))?;
        if metadata.is_dir() {
            let inside = project.canonicalize(&rel).map_err(|e| open_error(path, &e))?;
            let inside = inside.to_string_lossy().replace('\\', "/");
            resolved
                .folders
                .push(if inside.is_empty() { ".".into() } else { inside });
            continue;
        }
        let limit = MAX_ATTACHMENT_BYTES.min(budget);
        let mut data = Vec::new();
        file.take(limit as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|e| open_error(path, &e))?;
        if data.len() > limit {
            return Err(if limit < MAX_ATTACHMENT_BYTES {
                over_total(MAX_MESSAGE_BYTES + 1)
            } else {
                RpcError::bad_request(format!(
                    "{path} is over {} MB; one attachment can be at most that",
                    megabytes(MAX_ATTACHMENT_BYTES)
                ))
            });
        }
        budget -= data.len();
        let name = rel.to_string_lossy().replace('\\', "/");
        let mime = mime_for(&name, &data).to_owned();
        resolved.files.push(Attachment::Inline {
            name,
            mime,
            data: Bytes::from(data),
        });
    }
    Ok(resolved)
}

/// [`resolve`] on the blocking pool, so a slow disk never stalls an async worker. A message with
/// no paths touches no disk and stays on the caller's task: most messages, and the simulation's,
/// whose virtual clock a blocking task's real time would otherwise move.
pub async fn resolve_off_thread(root: String, attachments: Vec<Attachment>) -> Result<Resolved, RpcError> {
    if attachments.iter().all(|a| !matches!(a, Attachment::Path { .. })) {
        return resolve(&root, &attachments);
    }
    tokio::task::spawn_blocking(move || resolve(&root, &attachments))
        .await
        .map_err(|e| RpcError::new(ErrorCode::Internal, format!("resolving attachments: {e}")))?
}

/// Resolved files in the backend's terms. The bytes are shared, not copied.
pub fn prompt_files(files: &[Attachment]) -> Vec<PromptFile> {
    files
        .iter()
        .filter_map(|a| match a {
            Attachment::Inline { name, mime, data } => {
                let name = name.rsplit(['/', '\\']).next().unwrap_or(name).to_owned();
                Some(PromptFile::Bytes {
                    name,
                    mime: mime.clone(),
                    data: data.clone(),
                })
            }
            Attachment::Path { .. } | Attachment::Skill { .. } => None,
        })
        .collect()
}

// `$` skills (U6)
/// The skills a message loads, by id.
pub fn prompt_skills(files: &[Attachment]) -> Vec<String> {
    files
        .iter()
        .filter_map(|a| match a {
            Attachment::Skill { id, .. } => Some(id.clone()),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(p: &str) -> Attachment {
        Attachment::Path { path: p.into() }
    }

    fn inline(name: &str, data: &[u8]) -> Attachment {
        Attachment::Inline {
            name: name.into(),
            mime: "text/plain".into(),
            data: Bytes::copy_from_slice(data),
        }
    }

    #[test]
    fn a_file_in_the_project_is_read_into_bytes() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("src")).unwrap();
        std::fs::write(root.path().join("src/notes.txt"), "secret").unwrap();
        let resolved = resolve(root.path().to_str().unwrap(), &[path("src/notes.txt")]).unwrap();
        assert_eq!(resolved.files, [inline("src/notes.txt", b"secret")]);
        let absolute = root.path().join("src/notes.txt");
        assert!(resolve(root.path().to_str().unwrap(), &[path(absolute.to_str().unwrap())]).is_ok());
        let missing = resolve(root.path().to_str().unwrap(), &[path("gone.txt")]);
        assert_eq!(missing.unwrap_err().code, ErrorCode::BadRequest);
    }

    /// Regression: paths had to exist but could be anywhere.
    #[test]
    fn paths_outside_the_project_are_refused_however_they_get_there() {
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret.txt"), "private").unwrap();
        let root = tempfile::tempdir().unwrap();
        let root_str = root.path().to_str().unwrap();
        let refused = |attachment: Attachment| {
            let error = resolve(root_str, &[attachment]).unwrap_err();
            assert_eq!(error.code, ErrorCode::BadRequest);
            error.message
        };
        let absolute = outside.path().join("secret.txt");
        assert!(refused(path(absolute.to_str().unwrap())).contains("outside the project"));
        assert!(refused(path("../secret.txt")).contains("outside the project"));
        assert!(refused(path(outside.path().to_str().unwrap())).contains("outside the project"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&absolute, root.path().join("link.txt")).unwrap();
            assert!(refused(path("link.txt")).contains("outside the project"));
            std::os::unix::fs::symlink(outside.path(), root.path().join("away")).unwrap();
            assert!(refused(path("away/secret.txt")).contains("outside the project"));
            assert!(refused(path("away")).contains("outside the project"));
        }
    }

    /// Regression: a project reached through a symlink, or spelled in another
    /// case, was outside itself.
    #[cfg(unix)]
    #[test]
    fn the_project_counts_however_its_path_is_spelled() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("ProjectCase");
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(root.join("notes.txt"), "notes").unwrap();
        let canonical = root.canonicalize().unwrap();
        let canonical = canonical.to_str().unwrap();
        let alias = dir.path().join("alias");
        std::os::unix::fs::symlink(&root, &alias).unwrap();
        let through_alias = resolve(canonical, &[path(alias.join("notes.txt").to_str().unwrap())]).unwrap();
        assert_eq!(through_alias.files, [inline("notes.txt", b"notes")]);
        let folder = resolve(canonical, &[path(alias.join("docs").to_str().unwrap())]).unwrap();
        assert_eq!(folder.folders, ["docs"]);
        let other_case = dir.path().join("projectcase").join("notes.txt");
        if other_case.exists() {
            let resolved = resolve(canonical, &[path(other_case.to_str().unwrap())]).unwrap();
            assert_eq!(
                resolved.files.len(),
                1,
                "a case-insensitive disk's other spelling is the project"
            );
        }
        // A link inside a folder to a sibling in the project is fine; the folder isn't sent.
        std::os::unix::fs::symlink("../notes.txt", root.join("docs/notes")).unwrap();
        assert_eq!(resolve(canonical, &[path("docs")]).unwrap().folders, ["docs"]);
    }

    /// The re-review's decision: a folder isn't attached; the prompt names it for the agent.
    #[test]
    fn folders_are_named_in_the_prompt_not_attached() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join("docs/deep")).unwrap();
        let resolved = resolve(root.path().to_str().unwrap(), &[path("docs"), path("docs/deep")]).unwrap();
        assert!(resolved.files.is_empty());
        assert_eq!(resolved.folders, ["docs", "docs/deep"]);
        assert_eq!(
            resolved.prompt_text("look"),
            "look\n\nFolders in the project to look at: `docs/`, `docs/deep/`"
        );
        assert!(prompt_files(&resolved.files).is_empty());
    }

    /// Regression: only each attachment's own size was limited.
    #[test]
    fn counts_and_total_bytes_are_limited_too() {
        let file = |n: usize| Attachment::Inline {
            name: format!("{n}.bin"),
            mime: "application/octet-stream".into(),
            data: Bytes::from(vec![0; 15 * 1024 * 1024]),
        };
        let four: Vec<Attachment> = (0..4).map(file).collect();
        assert!(check("x", &four[..3]).is_ok());
        assert!(check("x", &four).unwrap_err().message.contains("at most 50 MB"));
        let many: Vec<Attachment> = (0..=MAX_ATTACHMENTS).map(|n| path(&n.to_string())).collect();
        assert!(check("x", &many).is_err());
        let big = Attachment::Inline {
            name: "big.bin".into(),
            mime: "application/octet-stream".into(),
            data: Bytes::from(vec![0; MAX_ATTACHMENT_BYTES + 1]),
        };
        assert!(check("x", &[big]).is_err());
    }

    /// Regression: files were read whole before the total was checked.
    #[test]
    fn reading_stops_at_the_messages_remaining_budget() {
        let root = tempfile::tempdir().unwrap();
        let mib = 1024 * 1024;
        for n in 0..3 {
            std::fs::write(root.path().join(format!("{n}.bin")), vec![0u8; 18 * mib]).unwrap();
        }
        let paths: Vec<Attachment> = (0..3).map(|n| path(&format!("{n}.bin"))).collect();
        let error = resolve(root.path().to_str().unwrap(), &paths).unwrap_err();
        assert!(error.message.contains("at most 50 MB"), "{}", error.message);
        // An inline attachment uses up budget before any file is read.
        let mut with_inline = vec![Attachment::Inline {
            name: "pasted.bin".into(),
            mime: "application/octet-stream".into(),
            data: Bytes::from(vec![0; 20 * mib]),
        }];
        with_inline.extend(paths[..2].iter().cloned());
        assert!(resolve(root.path().to_str().unwrap(), &with_inline).is_err());
        std::fs::write(root.path().join("big.bin"), vec![0u8; MAX_ATTACHMENT_BYTES + 1]).unwrap();
        assert!(resolve(root.path().to_str().unwrap(), &[path("big.bin")]).is_err());
    }

    #[test]
    fn text_must_say_something_and_fit() {
        assert!(check("  ", &[]).is_err());
        assert!(
            check("", &[path("a")]).is_ok(),
            "an attachment alone is a message"
        );
        assert!(check(&"x".repeat(MAX_PROMPT_CHARS + 1), &[]).is_err());
    }
}
