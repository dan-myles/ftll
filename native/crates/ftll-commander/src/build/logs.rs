//! The commander's copy of each build's log: the last megabyte or so, from the host's lane.
//!
//! A log is one file, `<build>.<base>.log`, holding the log from byte `base` on. Once it passes
//! [`ROTATE_AT`] its last [`KEEP`] bytes go to a new file named for their base, and the old one
//! is removed after, so a crash between the two leaves both and the newer base wins. The host
//! keeps the whole log.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::Mutex;

/// What the commander keeps of a log.
pub const KEEP: u64 = 1024 * 1024;
/// When a log file is trimmed back to [`KEEP`].
pub const ROTATE_AT: u64 = 2 * KEEP;

pub struct Logs {
    dir: PathBuf,
    /// One writer or trimmer per build at a time.
    turns: std::sync::Mutex<HashMap<String, Arc<Mutex<()>>>>,
}

/// A page of a log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub bytes: Vec<u8>,
    /// Where `bytes` start: `after`, or the oldest byte kept when `after` is older.
    pub from: u64,
    /// The log's length so far.
    pub len: u64,
}

impl Logs {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            turns: std::sync::Mutex::default(),
        }
    }

    fn turn(&self, id: &str) -> Arc<Mutex<()>> {
        self.turns
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(id.to_owned())
            .or_default()
            .clone()
    }

    /// The newest file of `id`'s log, with its base.
    async fn file(&self, id: &str) -> Option<(PathBuf, u64)> {
        let mut entries = tokio::fs::read_dir(&self.dir).await.ok()?;
        let prefix = format!("{id}.");
        let mut best: Option<(PathBuf, u64)> = None;
        while let Ok(Some(entry)) = entries.next_entry().await {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Some(base) = name
                .strip_prefix(&prefix)
                .and_then(|rest| rest.strip_suffix(".log"))
                .and_then(|base| base.parse::<u64>().ok())
            else {
                continue;
            };
            if best.as_ref().is_none_or(|(_, b)| base > *b) {
                best = Some((entry.path(), base));
            }
        }
        best
    }

    /// The log's length so far.
    pub async fn len(&self, id: &str) -> u64 {
        match self.file(id).await {
            Some((path, base)) => base + tokio::fs::metadata(&path).await.map(|m| m.len()).unwrap_or(0),
            None => 0,
        }
    }

    /// Appends `bytes`, returning the log's new length.
    pub async fn append(&self, id: &str, bytes: &[u8]) -> std::io::Result<u64> {
        use tokio::io::AsyncWriteExt;
        let turn = self.turn(id);
        let _held = turn.lock().await;
        tokio::fs::create_dir_all(&self.dir).await?;
        let (path, base) = match self.file(id).await {
            Some(found) => found,
            None => (self.dir.join(format!("{id}.0.log")), 0),
        };
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .await?;
        file.write_all(bytes).await?;
        file.flush().await?;
        let size = file.metadata().await?.len();
        drop(file);
        if size > ROTATE_AT {
            let (old, dir, id) = (path.clone(), self.dir.clone(), id.to_owned());
            tokio::task::spawn_blocking(move || -> std::io::Result<()> {
                use std::io::{Read, Seek};
                let mut file = std::fs::File::open(&old)?;
                file.seek(std::io::SeekFrom::Start(size - KEEP))?;
                let mut tail = Vec::with_capacity(KEEP as usize);
                file.take(KEEP).read_to_end(&mut tail)?;
                let fresh = dir.join(format!("{id}.{}.log", base + size - KEEP));
                let temp = dir.join(format!("{id}.tmp"));
                std::fs::write(&temp, &tail)?;
                std::fs::rename(&temp, &fresh)?;
                std::fs::remove_file(&old)
            })
            .await
            .map_err(std::io::Error::other)??;
        }
        Ok(base + size)
    }

    /// Up to `max` bytes from `after`.
    pub async fn read(&self, id: &str, after: u64, max: u64) -> std::io::Result<Page> {
        use tokio::io::{AsyncReadExt, AsyncSeekExt};
        let turn = self.turn(id);
        let _held = turn.lock().await;
        let Some((path, base)) = self.file(id).await else {
            return Ok(Page {
                bytes: Vec::new(),
                from: 0,
                len: 0,
            });
        };
        let mut file = tokio::fs::File::open(&path).await?;
        let len = base + file.metadata().await?.len();
        let from = after.clamp(base, len);
        file.seek(std::io::SeekFrom::Start(from - base)).await?;
        let mut bytes = Vec::new();
        file.take(max).read_to_end(&mut bytes).await?;
        Ok(Page { bytes, from, len })
    }

    /// Removes `id`'s log.
    pub async fn remove(&self, id: &str) {
        while let Some((path, _)) = self.file(id).await {
            if tokio::fs::remove_file(&path).await.is_err() {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_long_log_keeps_its_last_megabyte_and_its_offsets() {
        let dir = tempfile::tempdir().unwrap();
        let logs = Logs::new(dir.path().to_owned());
        let chunk: Vec<u8> = (0..64 * 1024).map(|i| (i % 251) as u8).collect();
        let mut len = 0;
        for _ in 0..40 {
            len = logs.append("b1", &chunk).await.unwrap();
        }
        assert_eq!(len, 40 * chunk.len() as u64);
        assert_eq!(logs.len("b1").await, len);
        // Old bytes are gone: a read from 0 starts at the oldest byte kept, which is where it was.
        let page = logs.read("b1", 0, 100).await.unwrap();
        assert!(
            page.from >= len - ROTATE_AT && page.from <= len - KEEP,
            "{}",
            page.from
        );
        assert_eq!(page.bytes[0], (page.from % chunk.len() as u64 % 251) as u8);
        let end = logs.read("b1", len - 10, 100).await.unwrap();
        assert_eq!((end.from, end.bytes.len(), end.len), (len - 10, 10, len));
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            1,
            "one file per log"
        );
        logs.remove("b1").await;
        assert_eq!(logs.len("b1").await, 0);
    }
}
