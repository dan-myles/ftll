//! One satellite log's mirror: a [`ftll_store::Store`] of its own under the satellite's
//! [`LogId`], holding the same events at the same sequence numbers and folding them into the same
//! projections, so the commander serves that satellite's threads exactly as the satellite would,
//! also while it is offline.
//!
//! Each mirror keeps two cursors. `last` is the last event mirrored, where its replication feed
//! resumes. `relayed` is the last one whose shell events are already in the commander's own log;
//! it trails `last` only after a crash between the two commits, and opening the commander closes
//! that gap before anything is served.

use std::path::{Path, PathBuf};

use ftll_protocol::{EventRecord, LogId, MachineId, Seq};
use tokio::sync::broadcast;

use crate::{Error, Result};

/// Live events a subscriber may fall behind by before it catches up from the store.
pub const LIVE_BUFFER: usize = 4096;

pub struct Mirror {
    pub store: ftll_store::Store,
    /// The machine that last registered with this log.
    pub machine: MachineId,
    pub last: Seq,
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
        let store = ftll_store::Store::open_mirror(&path(dir, log)?, log)?;
        let last = store.last_seq()?;
        // Shell events after `relayed`, if any, were mirrored and never relayed: a crash.
        let unrelayed = relayed < last && !store.events_after(relayed, None)?.is_empty();
        Ok(Self {
            store,
            machine,
            last,
            relayed,
            floor,
            unrelayed,
            live: broadcast::channel(LIVE_BUFFER).0,
        })
    }

    /// Appends the records after `last`, in one transaction, and returns them. Records at or
    /// before it are repeats from a resumed feed and skipped.
    pub fn append(&mut self, records: Vec<EventRecord>) -> Result<Vec<EventRecord>> {
        let mut last = self.last;
        let mut append = self.store.begin()?;
        for record in records {
            if record.seq <= last {
                continue;
            }
            last = record.seq;
            append.mirror(record)?;
        }
        let mirrored = append.commit()?;
        self.last = last;
        for record in &mirrored {
            // No subscribers is fine.
            let _ = self.live.send(record.clone());
        }
        Ok(mirrored)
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
