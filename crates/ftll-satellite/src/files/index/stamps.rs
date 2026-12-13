//! FSEvents can go silent under unrelated filesystem churn, even without a drop flag.
//! Check the root and rotate through a fixed number of subfolders on each search.

use std::collections::BTreeMap;
use std::ops::Bound::{Excluded, Unbounded};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use super::lock;

const BATCH: usize = 32;

#[derive(Default)]
pub(super) struct Stamps {
    dirs: BTreeMap<String, Option<SystemTime>>,
    after: String,
}

fn modified(path: &Path) -> Option<SystemTime> {
    let meta = path.symlink_metadata().ok()?;
    if meta.is_dir() { meta.modified().ok() } else { None }
}

impl Stamps {
    pub(super) fn record(&mut self, path: &Path, dir: &str) {
        self.dirs.insert(dir.to_owned(), modified(path));
    }

    pub(super) fn remove(&mut self, dir: &str) {
        self.dirs.remove(dir);
    }

    pub(super) fn extend(&mut self, other: Self) {
        self.dirs.extend(other.dirs);
    }

    pub(super) fn changed(&mut self, root: &Path) -> Vec<String> {
        let mut changed = Vec::new();
        if self.dirs.get("").is_some_and(|old| *old != modified(root)) {
            changed.push(String::new());
        }
        let mut batch = self.dirs.range::<String, _>((Excluded(&self.after), Unbounded));
        let mut last = None;
        for (dir, old) in batch.by_ref().take(BATCH - 1) {
            let current = modified(&root.join(dir));
            if *old != current {
                changed.push(dir.clone());
            }
            last = Some(dir);
        }
        self.after = if batch.next().is_some() {
            last.cloned().unwrap_or_default()
        } else {
            String::new()
        };
        changed
    }
}

/// Record before enumeration. The parallel walk's visitor runs *after* it has read a
/// directory, so sampling in the visitor could absorb a change missing from that listing.
pub(super) fn observe(
    builder: &mut ignore::WalkBuilder,
    root: &Path,
    dir: &str,
    room: usize,
) -> Arc<Mutex<Stamps>> {
    let stamps = Arc::new(Mutex::new(Stamps::default()));
    lock(&stamps).record(&root.join(dir), dir);
    let seen = stamps.clone();
    let root = root.to_owned();
    builder.filter_entry(move |entry| {
        if entry.file_name() == ".git" {
            return false;
        }
        if entry.file_type().is_some_and(|kind| kind.is_dir())
            && let Ok(path) = entry.path().strip_prefix(&root)
            && let Some(dir) = path.to_str()
        {
            let stamp = modified(entry.path());
            let mut seen = lock(&seen);
            if seen.dirs.len() <= room {
                seen.dirs.insert(dir.to_owned(), stamp);
            }
        }
        true
    });
    stamps
}
