//! Where `ftll up` keeps its data: the commander in `<parent>/commander`, this machine's satellite
//! in `<parent>/satellite` (`<parent>` is `~/.ftll`, or `FTLL_DATA_DIR`).
//!
//! Before the commander, `ftll up` ran the satellite alone on `<parent>` itself. [`adopt`] moves
//! that satellite into `<parent>/satellite`, in place, the first time the new `ftll up` runs:
//!
//! - The database (`ftlld.sqlite`) is renamed, after its write-ahead log is folded into it, so the
//!   one file moved is whole. A crash before the rename leaves the old layout, which the next run
//!   adopts; after it, the new one.
//! - Blobs (content-addressed) and the `opencode serve` pid record move with it.
//! - Scratch folders and worktrees stay where they are: threads, OpenCode sessions and git
//!   itself name them by absolute path, and those paths keep working.

use std::fs::File;
use std::io;
use std::path::Path;

use crate::config::{BLOBS, DATABASE, LOCK, OPENCODE_PIDFILE};

/// `ftll up`'s satellite, under the parent data folder.
pub const SATELLITE: &str = "satellite";

/// What [`adopt`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Adopted {
    /// No satellite in the old place: nothing to move.
    Nothing,
    /// The old satellite moved into `satellite/`.
    Moved,
    /// Both places hold a satellite. Neither is touched; the new one is used.
    Both,
}

/// Moves a satellite from `parent` (the layout before the commander) into `parent/satellite`.
/// Refused while another `ftll` holds the old layout's lock.
pub fn adopt(parent: &Path) -> io::Result<Adopted> {
    let old = parent.join(DATABASE);
    if !old.exists() {
        return Ok(Adopted::Nothing);
    }
    let dir = parent.join(SATELLITE);
    if dir.join(DATABASE).exists() {
        tracing::warn!(
            old = %old.display(),
            new = %dir.display(),
            "a satellite database is in both the old and the new place; using the new one"
        );
        return Ok(Adopted::Both);
    }
    // An `ftll up` from before the commander may be running on the old layout.
    let lock = File::create(parent.join(LOCK))?;
    lock.try_lock().map_err(|_| {
        io::Error::other(format!(
            "another ftll is using {}; stop it first",
            parent.display()
        ))
    })?;
    {
        // Fold the write-ahead log into the database, so the one file renamed holds everything.
        let conn = rusqlite::Connection::open(&old).map_err(io::Error::other)?;
        conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))
            .map_err(io::Error::other)?;
    }
    std::fs::create_dir_all(&dir)?;
    std::fs::rename(&old, dir.join(DATABASE))?;
    for side in ["-wal", "-shm"] {
        let from = parent.join(format!("{DATABASE}{side}"));
        if from.exists() {
            std::fs::rename(&from, dir.join(format!("{DATABASE}{side}")))?;
        }
    }
    for moved in [BLOBS, OPENCODE_PIDFILE] {
        let from = parent.join(moved);
        if from.exists() && !dir.join(moved).exists() {
            std::fs::rename(&from, dir.join(moved))?;
        }
    }
    drop(lock);
    let _ = std::fs::remove_file(parent.join(LOCK));
    tracing::info!(from = %parent.display(), to = %dir.display(), "moved this machine's satellite data");
    Ok(Adopted::Moved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Batch, Store};
    use ftll_protocol::{Event, Seq};

    fn project(path: &str) -> Event {
        Event::ProjectAdded {
            project: crate::projects::new_project(path.into(), 1),
        }
    }

    /// Copies every file of the old layout, as a crash would leave it while a store is open.
    fn copy_dir(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for entry in std::fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_dir(&entry.path(), &target);
            } else {
                std::fs::copy(entry.path(), target).unwrap();
            }
        }
    }

    #[test]
    fn the_old_layout_moves_into_satellite_with_its_log_and_leaves_paths_that_are_named() {
        let root = tempfile::tempdir().unwrap();
        let live = root.path().join("live");
        std::fs::create_dir_all(live.join("blobs")).unwrap();
        std::fs::write(live.join("blobs").join("ab"), b"blob").unwrap();
        std::fs::create_dir_all(live.join("scratch").join("one")).unwrap();
        std::fs::create_dir_all(live.join("worktrees").join("p")).unwrap();
        let mut store = Store::open(&live.join(DATABASE)).unwrap();
        store
            .append(Batch {
                events: vec![project("/a"), project("/b")],
                ..Batch::default()
            })
            .unwrap();
        let log = store.log().clone();
        let events = store.log_after(Seq(0), usize::MAX).unwrap();
        // Copied while the store is open: the last writes may sit in the write-ahead log only.
        let parent = root.path().join("ftll");
        copy_dir(&live, &parent);
        drop(store);

        assert_eq!(adopt(&parent).unwrap(), Adopted::Moved);
        let dir = parent.join(SATELLITE);
        assert!(!parent.join(DATABASE).exists());
        assert!(!parent.join(format!("{DATABASE}-wal")).exists());
        assert_eq!(std::fs::read(dir.join("blobs").join("ab")).unwrap(), b"blob");
        assert!(
            parent.join("scratch").join("one").is_dir(),
            "scratch folders stay"
        );
        assert!(parent.join("worktrees").join("p").is_dir(), "worktrees stay");
        let moved = Store::open(&dir.join(DATABASE)).unwrap();
        assert_eq!(
            moved.log(),
            &log,
            "the same log, so cursors and the mirror carry on"
        );
        assert_eq!(moved.log_after(Seq(0), usize::MAX).unwrap(), events);
        drop(moved);

        // Again: nothing left to move.
        assert_eq!(adopt(&parent).unwrap(), Adopted::Nothing);
    }

    #[test]
    fn a_running_old_ftll_holds_its_layout_and_both_places_leave_both_alone() {
        let root = tempfile::tempdir().unwrap();
        let parent = root.path();
        drop(Store::open(&parent.join(DATABASE)).unwrap());
        let held = File::create(parent.join(LOCK)).unwrap();
        held.try_lock().unwrap();
        assert!(adopt(parent).is_err());
        assert!(parent.join(DATABASE).exists());
        drop(held);

        std::fs::create_dir_all(parent.join(SATELLITE)).unwrap();
        drop(Store::open(&parent.join(SATELLITE).join(DATABASE)).unwrap());
        assert_eq!(adopt(parent).unwrap(), Adopted::Both);
        assert!(parent.join(DATABASE).exists());
    }
}
