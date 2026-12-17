//! One satellite log's mirror: a [`ftll_store::Store`] of its own under the satellite's
//! [`LogId`], holding the same events at the same sequence numbers and folding them into the same
//! projections, so the commander serves that satellite's threads exactly as the satellite would,
//! also while it is offline.
//!
//! Each mirror keeps two cursors. `last` is the last event mirrored, where its replication feed
//! resumes. `relayed` is the last one whose shell events are already in the commander's own log;
//! it trails `last` only after a crash between the two commits, and opening the commander closes
//! that gap before anything is served.

use std::cell::OnceCell;
use std::path::{Path, PathBuf};

use ftll_protocol::{EventRecord, LogId, MachineId, Millis, Seq, ThreadId};
use rusqlite::OptionalExtension;
use tokio::sync::broadcast;

use crate::{Error, Result};

/// Live events a subscriber may fall behind by before it catches up from the store.
pub const LIVE_BUFFER: usize = 4096;

/// Enough of an offline mirror to route a thread and find decisions without
/// opening the database. Transfer pins are always read from the commander.
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Index {
    pub schema: usize,
    pub last: Seq,
    #[serde(default)]
    pub last_mirrored: Option<Millis>,
    pub threads: Vec<(ThreadId, bool)>,
}

pub struct Mirror {
    store: OnceCell<ftll_store::Store>,
    path: PathBuf,
    log: LogId,
    /// The machine that last registered with this log.
    pub machine: MachineId,
    pub last: Seq,
    pub last_mirrored: Option<Millis>,
    pub relayed: Seq,
    /// Recovery: where an earlier mirror of this log ended, when it was started over
    /// ([`crate::Core::remirror`]). A subscriber's cursor at or before it is the old mirror's.
    pub floor: Seq,
    /// Shell events after `relayed` may be missing from the commander's log: set when a batch
    /// with some is mirrored, cleared when they are relayed.
    pub unrelayed: bool,
    /// Every mirrored event as it commits, for thread subscribers.
    pub live: broadcast::Sender<EventRecord>,
}

impl Mirror {
    pub fn open(dir: &Path, log: &LogId, machine: MachineId, relayed: Seq, floor: Seq) -> Result<Self> {
        let path = path(dir, log)?;
        let store = if relayed == Seq(0) {
            ftll_store::Store::open_mirror(&path, log)?
        } else {
            ftll_store::Store::reopen_mirror(&path, log)?
        };
        let last = store.last_seq()?;
        let last_mirrored = store
            .conn()
            .query_row(
                "SELECT CAST(value AS INTEGER) FROM meta WHERE key = 'last_mirrored'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        // Shell events after `relayed`, if any, were mirrored and never relayed: a crash.
        let unrelayed = relayed < last && !store.events_after(relayed, None)?.is_empty();
        Ok(Self {
            store: OnceCell::from(store),
            path,
            log: log.clone(),
            machine,
            last,
            last_mirrored,
            relayed,
            floor,
            unrelayed,
            live: broadcast::channel(LIVE_BUFFER).0,
        })
    }

    pub(crate) fn resume(
        dir: &Path,
        log: &LogId,
        machine: MachineId,
        relayed: Seq,
        floor: Seq,
        index: &Index,
    ) -> Result<Self> {
        Ok(Self {
            store: OnceCell::new(),
            path: path(dir, log)?,
            log: log.clone(),
            machine,
            last: index.last,
            last_mirrored: index.last_mirrored,
            relayed,
            floor,
            unrelayed: false,
            live: broadcast::channel(LIVE_BUFFER).0,
        })
    }

    /// Open once, under the same core lock as an ingest. A failed open can be retried.
    pub fn store(&self) -> Result<&ftll_store::Store> {
        if let Some(store) = self.store.get() {
            return Ok(store);
        }
        let store = ftll_store::Store::reopen_mirror(&self.path, &self.log)?;
        if store.last_seq()? != self.last {
            return Err(std::io::Error::other(format!("mirror {} changed while offline", self.log)).into());
        }
        Ok(self.store.get_or_init(|| store))
    }

    /// Feeders read only shell events. Once the relay has caught up, everything after
    /// `relayed` is transcript detail. Skip the scan until the cursor needs a checkpoint
    /// to bound the work after a restart. A lagging feeder still reads missed shell events.
    pub(crate) fn feed_batch(&self, from: Seq) -> Result<Option<Vec<EventRecord>>> {
        let checkpoint = self.last.0.saturating_sub(from.0) >= 512;
        if !self.unrelayed && from >= self.relayed {
            return Ok(checkpoint.then(Vec::new));
        }
        let records = self.store()?.events_after(from, None)?;
        Ok((checkpoint || !records.is_empty()).then_some(records))
    }

    pub(crate) fn index(&self) -> Result<Index> {
        let mut statement = self.store()?.conn().prepare(
            "SELECT id, json_extract(json, '$.status') IN ('needs_approval', 'needs_input') FROM threads",
        )?;
        let threads = statement
            .query_map([], |r| Ok((ThreadId(r.get(0)?), r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Index {
            schema: ftll_store::LOG.steps.len(),
            last: self.last,
            last_mirrored: self.last_mirrored,
            threads,
        })
    }

    /// Only once the feed has stopped. Register invalidates the checkpoint
    /// in the transaction that admits the next feed, before it can write.
    pub(crate) fn checkpoint(&self, conn: &rusqlite::Connection) -> Result<()> {
        let json = serde_json::to_string(&self.index()?)?;
        conn.execute(
            "UPDATE mirrors SET resume = ?2 WHERE log = ?1",
            rusqlite::params![self.log.as_str(), json],
        )?;
        Ok(())
    }

    /// Appends the records after `last`, in one transaction, and returns them. Records at or
    /// before it are repeats from a resumed feed and skipped.
    pub fn append(&mut self, records: Vec<EventRecord>, now: Millis) -> Result<Vec<EventRecord>> {
        let mut last = self.last;
        self.store()?;
        let mut append = self.store.get_mut().expect("opened above").begin()?;
        for record in records {
            if record.seq <= last {
                continue;
            }
            last = record.seq;
            append.mirror(record)?;
        }
        if last != self.last {
            append.tx().execute(
                "INSERT OR REPLACE INTO meta (key, value) VALUES ('last_mirrored', ?1)",
                [now],
            )?;
        }
        let mirrored = append.commit()?;
        if !mirrored.is_empty() {
            self.last_mirrored = Some(now);
        }
        self.last = last;
        publish(&self.live, &mirrored);
        Ok(mirrored)
    }
}

/// Shell and thread subscriptions start under the same core lock as the commit.
/// A later subscriber reads this batch from its snapshot or cursor replay.
pub(crate) fn publish(live: &broadcast::Sender<EventRecord>, records: &[EventRecord]) {
    if records.is_empty() || live.receiver_count() == 0 {
        return;
    }
    for record in records {
        let _ = live.send(record.clone());
    }
}

/// Recovery: moves the mirror file at `path` (closed) aside, with its journal, to
/// `<path>.diverged-<at>`: kept, never deleted, so the history only it holds stays readable.
pub fn set_aside(path: &Path, at: ftll_protocol::Millis) -> std::io::Result<()> {
    for suffix in ["", "-wal", "-shm"] {
        let mut from = path.as_os_str().to_owned();
        from.push(suffix);
        let mut to = path.as_os_str().to_owned();
        to.push(format!(".diverged-{at}{suffix}"));
        match std::fs::rename(&from, &to) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

/// Where the mirror of `log` lives under the commander's data folder. A log id comes from a
/// satellite, so only ids that are plainly file names are taken.
pub fn path(dir: &Path, log: &LogId) -> Result<PathBuf> {
    let id = log.as_str();
    let plain = !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-');
    if !plain {
        return Err(Error::BadLog(log.clone()));
    }
    Ok(dir.join(format!("{id}.sqlite")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_log_ids_name_a_mirror_file() {
        let dir = Path::new("/data/mirrors");
        assert_eq!(
            path(dir, &"log_0a-B".into()).unwrap(),
            dir.join("log_0a-B.sqlite")
        );
        for bad in ["", "../x", "a/b", "log.1", &"x".repeat(129)] {
            assert!(path(dir, &LogId(bad.to_owned())).is_err(), "{bad:?}");
        }
    }
}
