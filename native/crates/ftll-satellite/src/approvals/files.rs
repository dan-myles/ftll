//! Agent questions (U6): files the user attaches to an answer. OpenCode's form answers are words
//! only, so the machine keeps each file in its data folder and the answer names its path, as T3
//! Code does (`docs/user/question-attachments.md`).
//!
//! A file's place is fixed by its thread, its request, its question and its bytes, so the same
//! answer sent again names the same paths and is accepted as a repeat, and a different answer can
//! never change a file an answer already named. Files go with their thread.

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use ftll_protocol::composer::{MAX_ATTACHMENTS, MAX_MESSAGE_BYTES};
use ftll_protocol::{Answers, ApprovalId, Attachment, ErrorCode, Question, RpcError, ThreadId};
use sha2::{Digest, Sha256};

/// Files by question key, as `question.respond` carries them.
pub type Files = BTreeMap<String, Vec<Attachment>>;

/// The longest file name kept, in bytes; longer ones are cut at a character boundary.
const MAX_NAME_BYTES: usize = 96;

/// Refuses files for questions it didn't ask or that take no words of the user's own, paths
/// instead of bytes, and more than a message's attachments may carry.
pub fn check(questions: &[Question], files: &Files) -> Result<(), RpcError> {
    let (mut count, mut bytes) = (0usize, 0usize);
    for (key, attached) in files {
        let Some(question) = questions.iter().find(|q| q.key == *key) else {
            return Err(RpcError::bad_request(format!(
                "files name a question it didn't ask: {key}"
            )));
        };
        if !question.custom && !attached.is_empty() {
            return Err(RpcError::bad_request(format!(
                "\"{}\" takes one of its options, not files",
                question.header
            )));
        }
        for file in attached {
            let Attachment::Inline { data, .. } = file else {
                return Err(RpcError::bad_request(
                    "attach a file's bytes; a path on the machine goes in the answer's words",
                ));
            };
            count += 1;
            bytes += data.len();
        }
    }
    if count > MAX_ATTACHMENTS {
        return Err(RpcError::bad_request(format!(
            "an answer can carry at most {MAX_ATTACHMENTS} files"
        )));
    }
    if bytes > MAX_MESSAGE_BYTES {
        return Err(RpcError::bad_request(format!(
            "an answer's files can come to at most {} MB",
            MAX_MESSAGE_BYTES / (1024 * 1024)
        )));
    }
    Ok(())
}

/// A path component made of `raw`: no separators, controls or leading dots, never empty.
fn component(raw: &str) -> String {
    let mut out: String = raw
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '\0' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    while out.starts_with('.') {
        out.remove(0);
    }
    if out.len() > MAX_NAME_BYTES {
        let mut end = MAX_NAME_BYTES;
        while !out.is_char_boundary(end) {
            end -= 1;
        }
        out.truncate(end);
    }
    if out.trim().is_empty() { "file".into() } else { out }
}

/// The folder a thread's answer files live under.
pub fn thread_dir(root: &Path, thread: &ThreadId) -> PathBuf {
    root.join(component(&thread.0))
}

/// Writes `data` to `path` whole or not at all: a reader sees the old file, or none, or this one.
fn write_atomically(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if path.exists() {
        // Its name holds a hash of its bytes, so it is already this file.
        return Ok(());
    }
    let dir = path.parent().expect("a file under a folder");
    std::fs::create_dir_all(dir)?;
    let mut temp = tempfile_in(dir)?;
    temp.1.write_all(data)?;
    temp.1.sync_all()?;
    std::fs::rename(&temp.0, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&temp.0);
    })
}

fn tempfile_in(dir: &Path) -> std::io::Result<(PathBuf, std::fs::File)> {
    let path = dir.join(format!(".part-{}", uuid::Uuid::new_v4()));
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    Ok((path, file))
}

/// Saves `files` for request `request` of `thread` under `root`, and returns the paths each
/// question's files were kept at. Blocking: run it off the async workers.
pub fn save(
    root: &Path,
    thread: &ThreadId,
    request: &ApprovalId,
    questions: &[Question],
    files: &Files,
) -> Result<BTreeMap<String, Vec<String>>, RpcError> {
    let base = thread_dir(root, thread).join(component(&request.0));
    let mut saved = BTreeMap::new();
    for (key, attached) in files {
        let at = questions.iter().position(|q| q.key == *key).unwrap_or_default();
        let mut paths = Vec::new();
        for file in attached {
            let Attachment::Inline { name, data, .. } = file else {
                continue;
            };
            let digest = Sha256::digest(data);
            let short: String = digest[..6].iter().map(|b| format!("{b:02x}")).collect();
            let path = base
                .join(format!("q{at}"))
                .join(short)
                .join(component(name.rsplit(['/', '\\']).next().unwrap_or(name)));
            write_atomically(&path, data).map_err(|error| {
                tracing::error!(%error, path = %path.display(), "saving an answer's file failed");
                RpcError::new(ErrorCode::Internal, format!("couldn't keep {name}: {error}"))
            })?;
            paths.push(path.display().to_string());
        }
        if !paths.is_empty() {
            saved.insert(key.clone(), paths);
        }
    }
    Ok(saved)
}

/// Adds the saved files' paths to each question's answer, as one value the agent reads.
pub fn name_in(answers: &mut Answers, saved: BTreeMap<String, Vec<String>>) {
    for (key, paths) in saved {
        let label = if paths.len() == 1 {
            "Attached file"
        } else {
            "Attached files"
        };
        answers
            .entry(key)
            .or_default()
            .push(format!("{label}: {}", paths.join(", ")));
    }
}

/// Removes a thread's answer files. Blocking.
pub fn remove_thread(root: &Path, thread: &ThreadId) {
    let dir = thread_dir(root, thread);
    match std::fs::remove_dir_all(&dir) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => tracing::warn!(%error, dir = %dir.display(), "couldn't remove a thread's answer files"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn question(key: &str, custom: bool) -> Question {
        Question {
            key: key.into(),
            header: key.into(),
            question: "?".into(),
            options: Vec::new(),
            multiple: false,
            custom,
            required: false,
        }
    }

    fn inline(name: &str, data: &[u8]) -> Attachment {
        Attachment::Inline {
            name: name.into(),
            mime: "text/plain".into(),
            data: data.to_vec().into(),
        }
    }

    /// The same bytes land at the same path, different bytes elsewhere, and names can't escape.
    #[test]
    fn files_are_kept_by_their_bytes_and_stay_in_their_folder() {
        let root = tempfile::tempdir().unwrap();
        let questions = [question("why", true), question("pick", false)];
        let (thread, request) = (ThreadId("t/../x".into()), ApprovalId("r1".into()));
        let files = Files::from([("why".into(), vec![inline("../../etc/passwd", b"one")])]);
        check(&questions, &files).unwrap();
        let first = save(root.path(), &thread, &request, &questions, &files).unwrap();
        let again = save(root.path(), &thread, &request, &questions, &files).unwrap();
        assert_eq!(first, again, "a repeat names the same paths");
        let path = PathBuf::from(&first["why"][0]);
        assert!(path.starts_with(root.path()) && path.ends_with("passwd"));
        assert!(!path.components().any(|c| c.as_os_str() == ".."));
        assert_eq!(std::fs::read(&path).unwrap(), b"one");
        let other = Files::from([("why".into(), vec![inline("../../etc/passwd", b"two")])]);
        let moved = save(root.path(), &thread, &request, &questions, &other).unwrap();
        assert_ne!(moved, first);
        assert_eq!(
            std::fs::read(&path).unwrap(),
            b"one",
            "an answer's file never changes"
        );

        let mut answers = Answers::from([("why".into(), vec!["see this".into()])]);
        name_in(&mut answers, first);
        assert!(answers["why"][1].starts_with("Attached file: /"));

        let refused = Files::from([("pick".into(), vec![inline("a", b"a")])]);
        assert!(
            check(&questions, &refused).is_err(),
            "options-only questions take no files"
        );
        let path_only = Files::from([("why".into(), vec![Attachment::Path { path: "/etc".into() }])]);
        assert!(check(&questions, &path_only).is_err());

        remove_thread(root.path(), &thread);
        assert!(!path.exists());
    }
}
