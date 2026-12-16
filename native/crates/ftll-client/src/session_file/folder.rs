//! A single directory, on request. Keep the parsed messages with the listing so a file
//! replaced after selection cannot change what the person previews or imports.

use std::io::Read;
use std::path::Path;

use cap_std::fs::{Dir, OpenOptions};
use ftll_protocol::composer::MAX_ATTACHMENT_BYTES;

use super::Conversation;

pub type Sessions = tokio::sync::oneshot::Receiver<Result<Batch, String>>;

#[derive(Debug, Default)]
pub struct Batch {
    pub sessions: Vec<Session>,
    /// Some files did not fit the scan limits or could not be read.
    pub partial: bool,
}

#[derive(Debug)]
pub struct Session {
    pub conversation: Conversation,
    pub modified: Option<ftll_protocol::Millis>,
}

// Bound directory work, input bytes (including tool logs) and retained text independently.
// At 256 KiB per imported transcript, 32 previews retain at most 8 MiB of message text.
const ENTRIES: usize = 512;
const SESSIONS: usize = 32;
const TOTAL_BYTES: usize = 32 * 1024 * 1024;

pub(crate) fn list(folder: &Path, cancelled: impl Fn() -> bool) -> Result<Batch, String> {
    if cancelled() {
        return Err("Import cancelled.".into());
    }
    let failed = |e| format!("Could not list the selected folder. {e}");
    let dir = Dir::open_ambient_dir(folder, cap_std::ambient_authority()).map_err(failed)?;
    let mut batch = Batch::default();
    let mut files = Vec::new();
    for (index, entry) in dir.entries().map_err(failed)?.enumerate() {
        if cancelled() {
            return Err("Import cancelled.".into());
        }
        if index == ENTRIES {
            batch.partial = true;
            break;
        }
        let Ok(entry) = entry else {
            batch.partial = true;
            continue;
        };
        let name = entry.file_name();
        let Some(ext) = Path::new(&name).extension().and_then(|ext| ext.to_str()) else {
            continue;
        };
        if !["json", "jsonl", "ndjson", "log"]
            .iter()
            .any(|e| ext.eq_ignore_ascii_case(e))
            || !entry.file_type().is_ok_and(|kind| kind.is_file())
        {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            batch.partial = true;
            continue;
        };
        if !meta.is_file() || meta.len() > MAX_ATTACHMENT_BYTES as u64 {
            batch.partial = true;
            continue;
        }
        let modified = meta.modified().ok().map(|t| t.into_std());
        files.push((std::cmp::Reverse(modified), name, meta));
    }
    files.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        options.custom_flags(nix::libc::O_NONBLOCK | nix::libc::O_NOFOLLOW);
    }
    let mut left = TOTAL_BYTES;
    for (_, name, listed) in files {
        if cancelled() {
            return Err("Import cancelled.".into());
        }
        if batch.sessions.len() == SESSIONS || left == 0 {
            batch.partial = true;
            break;
        }
        if listed.len() > left as u64 {
            batch.partial = true;
            continue;
        }
        let Ok(file) = dir.open_with(&name, &options) else {
            batch.partial = true;
            continue;
        };
        let file = file.into_std();
        let Ok(meta) = file.metadata() else {
            batch.partial = true;
            continue;
        };
        // A later rename or a link substituted under the same name is not the listed export.
        #[cfg(unix)]
        {
            use cap_std::fs::MetadataExt as _;
            use std::os::unix::fs::MetadataExt as _;
            if (listed.dev(), listed.ino()) != (meta.dev(), meta.ino()) {
                batch.partial = true;
                continue;
            }
        }
        if !meta.is_file() || meta.len() != listed.len() {
            batch.partial = true;
            continue;
        }
        let mut data = Vec::new();
        let read = file.take(meta.len() + 1).read_to_end(&mut data);
        left = left.saturating_sub(data.len());
        if read.is_err() || data.len() as u64 != meta.len() {
            batch.partial = true;
            continue;
        }
        let Ok(mut conversation) = super::parse(&data) else {
            continue;
        };
        conversation.path = name
            .to_string_lossy()
            .chars()
            .filter(|c| !c.is_control())
            .collect();
        let modified = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .and_then(|d| i64::try_from(d.as_millis()).ok());
        batch.sessions.push(Session {
            conversation,
            modified,
        });
    }
    Ok(batch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Device, LocalDevice};
    use std::fs;

    #[tokio::test]
    async fn the_device_lists_only_selected_exports_and_keeps_what_was_reviewed() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path().join("sessions");
        fs::create_dir(&folder).unwrap();
        let record = r#"{"type":"user","message":{"role":"user","content":"Original"}}"#;
        let export = folder.join("session.jsonl");
        fs::write(&export, record).unwrap();
        fs::write(folder.join("unrelated.json"), "{}").unwrap();
        fs::write(folder.join("notes.txt"), record).unwrap();
        let nested = folder.join("nested");
        fs::create_dir(&nested).unwrap();
        fs::write(nested.join("hidden.jsonl"), record).unwrap();
        #[cfg(unix)]
        {
            let outside = temp.path().join("outside.jsonl");
            fs::write(&outside, record).unwrap();
            std::os::unix::fs::symlink(&outside, folder.join("link.jsonl")).unwrap();
        }
        fs::File::create(folder.join("oversized.json"))
            .unwrap()
            .set_len(MAX_ATTACHMENT_BYTES as u64 + 1)
            .unwrap();
        let device = LocalDevice::start(None, |_| {}).unwrap();
        let receive = device.sessions(folder.clone()).unwrap();
        let batch = tokio::time::timeout(std::time::Duration::from_secs(60), receive)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        fs::write(&export, record.replace("Original", "Replaced")).unwrap();
        assert!(batch.partial, "a skipped oversized export must be visible");
        assert_eq!(batch.sessions.len(), 1);
        let session = &batch.sessions[0];
        assert_eq!(session.conversation.agent, "Claude Code");
        assert_eq!(session.conversation.messages[0].text, "Original");
        assert_eq!(session.conversation.path, "session.jsonl");
        fs::remove_file(folder.join("oversized.json")).unwrap();
        for n in 0..SESSIONS {
            fs::write(folder.join(format!("{n}.jsonl")), record).unwrap();
        }
        let limited = list(&folder, || false).unwrap();
        assert!(limited.partial);
        assert_eq!(limited.sessions.len(), SESSIONS);
        assert!(list(&folder, || true).is_err());
    }
}
