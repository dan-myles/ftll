//! The file index: every path in one folder that git's ignore rules keep, for file search and as
//! the list content search reads.
//!
//! A folder is walked once, bounded by [`MAX_PATHS`] and [`WALK_BUDGET`], on the blocking pool;
//! searches that arrive during that walk wait for it. After that a watcher (FSEvents, inotify)
//! keeps it current: a burst of changes is gathered for [`SETTLE`], then each touched folder is
//! listed again one level deep (a new folder is walked), so a change costs what it touched. A
//! named loss rebuilds just that subtree. An unscoped loss or more than [`MAX_RESCANS`] folders
//! walks the whole folder again in the background. Without a watcher, a search older than [`FRESH_FOR`]
//! walks again in the background. On macOS a search also checks a small batch of directory
//! timestamps for changes that FSEvents never reported. Idle indexes do no polling.
//!
//! Searching scores every path with nucleo's fuzzy matcher, after a cheap filter (a bit per letter,
//! digit and separator a path holds) drops paths missing a letter of the query, across threads
//! for a large folder.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, Instant};

#[cfg(target_os = "macos")]
mod stamps;

use ftll_protocol::files::FileMatch;
use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

/// At most this many paths (files and folders) per folder.
pub const MAX_PATHS: usize = 200_000;
/// How long one walk may take.
pub const WALK_BUDGET: Duration = Duration::from_secs(20);
/// How long a burst of changes settles before it is applied.
const SETTLE: Duration = Duration::from_millis(100);
/// A burst touching more folders than this walks everything again.
const MAX_RESCANS: usize = 512;
/// Without a watcher, how long a walk counts as current.
const FRESH_FOR: Duration = Duration::from_secs(10);
/// Below this many candidates a search runs on one thread.
const PARALLEL_FROM: usize = 16_384;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One indexed path.
#[derive(Debug, Clone)]
pub struct Item {
    /// Relative, `/`-separated.
    pub path: Box<str>,
    pub dir: bool,
    /// Which of [`mask_bit`]'s characters it holds.
    mask: u64,
}

/// The index as one search reads it.
#[derive(Debug, Default)]
pub struct Snapshot {
    /// Sorted by path.
    pub items: Vec<Item>,
    /// Every path was walked: none were left out for the caps.
    pub complete: bool,
}

impl Snapshot {
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.items.iter().filter(|i| !i.dir).map(|i| &*i.path)
    }
}

/// The filter's bit for a character, if it has one: letters (either case), digits, and `_-./`.
fn mask_bit(c: char) -> Option<u32> {
    let c = c.to_ascii_lowercase();
    Some(match c {
        'a'..='z' => c as u32 - 'a' as u32,
        '0'..='9' => 26 + c as u32 - '0' as u32,
        '_' => 36,
        '-' => 37,
        '.' => 38,
        '/' => 39,
        _ => return None,
    })
}

fn mask_of(text: &str) -> u64 {
    text.chars()
        .filter_map(mask_bit)
        .fold(0, |mask, bit| mask | (1u64 << bit))
}

fn item(path: String, dir: bool) -> Item {
    Item {
        mask: mask_of(&path),
        path: path.into_boxed_str(),
        dir,
    }
}

/// The paths of one walk: `(relative path, is a folder)`, and whether it walked everything.
pub struct Walked {
    #[cfg(target_os = "macos")]
    stamps: stamps::Stamps,
    pub paths: Vec<(String, bool)>,
    pub complete: bool,
}

/// Walks `dir` (relative to `root`; `""` for all of it) as git sees it: ignored paths, `.git`
/// and symlinks left out, hidden files kept. Bounded by `room` paths and [`WALK_BUDGET`].
pub fn walk(root: &Path, dir: &str, room: usize) -> Walked {
    let start = root.join(dir);
    let deadline = Instant::now() + WALK_BUDGET;
    let found = Mutex::new(Vec::new());
    let full = AtomicBool::new(false);
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().min(4));
    let mut builder = ignore::WalkBuilder::new(&start);
    #[cfg(target_os = "macos")]
    let stamps = stamps::observe(&mut builder, root, dir, room);
    #[cfg(not(target_os = "macos"))]
    builder.filter_entry(|entry| entry.file_name() != ".git");
    builder
        .hidden(false)
        .follow_links(false)
        .parents(true)
        .threads(threads)
        .build_parallel()
        .run(|| {
            Box::new(|entry| {
                use ignore::WalkState;
                if full.load(Ordering::Relaxed) {
                    return WalkState::Quit;
                }
                let Ok(entry) = entry else {
                    return WalkState::Continue;
                };
                if entry.depth() == 0 || entry.path_is_symlink() {
                    return WalkState::Continue;
                }
                let Ok(relative) = entry.path().strip_prefix(root) else {
                    return WalkState::Continue;
                };
                let Some(relative) = relative.to_str() else {
                    return WalkState::Continue;
                };
                let directory = entry.file_type().is_some_and(|t| t.is_dir());
                let mut found = lock(&found);
                if found.len() >= room || Instant::now() > deadline {
                    full.store(true, Ordering::Relaxed);
                    return WalkState::Quit;
                }
                found.push((relative.replace('\\', "/"), directory));
                WalkState::Continue
            })
        });

    Walked {
        #[cfg(target_os = "macos")]
        stamps: std::mem::take(&mut *lock(&stamps)),
        paths: found.into_inner().unwrap_or_else(PoisonError::into_inner),
        complete: !full.load(Ordering::Relaxed),
    }
}

/// The folder's paths, as changes are applied to them.
#[derive(Default)]
struct Tree {
    #[cfg(target_os = "macos")]
    stamps: stamps::Stamps,
    paths: BTreeMap<String, bool>,
    complete: bool,
    /// The most paths it holds.
    max: usize,
}

impl Tree {
    fn snapshot(&self) -> Snapshot {
        Snapshot {
            items: self
                .paths
                .iter()
                .map(|(path, dir)| item(path.clone(), *dir))
                .collect(),
            complete: self.complete,
        }
    }

    /// Drops `path` and, for a folder, everything under it.
    fn remove(&mut self, path: &str) {
        if self.paths.remove(path) == Some(true) {
            #[cfg(target_os = "macos")]
            self.stamps.remove(path);
            let prefix = format!("{path}/");
            let under: Vec<String> = self
                .paths
                .range(prefix.clone()..)
                .take_while(|(p, _)| p.starts_with(&prefix))
                .map(|(p, _)| p.clone())
                .collect();
            for p in under {
                #[cfg(target_os = "macos")]
                self.stamps.remove(&p);
                self.paths.remove(&p);
            }
        }
    }

    /// The paths directly in folder `dir` (`""` is the root).
    fn children(&self, dir: &str) -> Vec<(String, bool)> {
        let prefix = if dir.is_empty() {
            String::new()
        } else {
            format!("{dir}/")
        };
        self.paths
            .range(prefix.clone()..)
            .take_while(|(p, _)| p.starts_with(&prefix))
            .filter(|(p, _)| !p[prefix.len()..].contains('/'))
            .map(|(p, d)| (p.clone(), *d))
            .collect()
    }

    /// Lists folder `dir` again and applies what changed in it: gone paths dropped, new files
    /// added, new folders walked.
    fn rescan(&mut self, root: &Path, dir: &str) {
        if !dir.is_empty() && self.paths.get(dir) != Some(&true) {
            return;
        }
        let full = root.join(dir);
        if !full.is_dir() || full.canonicalize().ok().as_deref() != Some(full.as_path()) {
            if dir.is_empty() {
                self.paths.clear();
                #[cfg(target_os = "macos")]
                {
                    self.stamps = stamps::Stamps::default();
                    self.stamps.record(&full, dir);
                }
                return;
            }
            self.remove(dir);
            return;
        }
        #[cfg(target_os = "macos")]
        self.stamps.record(&full, dir);
        let now = walk_one(root, dir);
        let had = self.children(dir);
        let now_set: BTreeSet<&(String, bool)> = now.iter().collect();
        for old in &had {
            if !now_set.contains(old) {
                self.remove(&old.0);
            }
        }
        let had_set: BTreeSet<&(String, bool)> = had.iter().collect();
        for new in &now {
            if had_set.contains(new) {
                continue;
            }
            let room = self.max.saturating_sub(self.paths.len());
            if room == 0 {
                self.complete = false;
                return;
            }
            self.paths.insert(new.0.clone(), new.1);
            if new.1 {
                let walked = walk(root, &new.0, room - 1);
                #[cfg(target_os = "macos")]
                self.stamps.extend(walked.stamps);
                self.complete &= walked.complete;
                self.paths.extend(walked.paths);
            }
        }
    }
}

/// `dir`'s own entries, as a walk would find them.
fn walk_one(root: &Path, dir: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    for entry in ignore::WalkBuilder::new(root.join(dir))
        .max_depth(Some(1))
        .hidden(false)
        .follow_links(false)
        .parents(true)
        .filter_entry(|entry| entry.file_name() != ".git")
        .build()
        .flatten()
    {
        if entry.depth() == 0 || entry.path_is_symlink() {
            continue;
        }
        let Ok(relative) = entry.path().strip_prefix(root) else {
            continue;
        };
        let Some(relative) = relative.to_str() else {
            continue;
        };
        out.push((
            relative.replace('\\', "/"),
            entry.file_type().is_some_and(|t| t.is_dir()),
        ));
    }
    out
}

/// One folder's index.
pub struct Index {
    pub root: PathBuf,
    max: usize,
    tree: Mutex<Tree>,
    snapshot: RwLock<Arc<Snapshot>>,
    /// Bumped after each change is applied; tests wait on it.
    changes: tokio::sync::watch::Sender<u64>,
    /// Set once the first walk is in.
    ready: tokio::sync::watch::Sender<bool>,
    /// Walks of the whole folder, for tests.
    pub walks: AtomicUsize,
    walked: Mutex<Instant>,
    walking: AtomicBool,
    watched: AtomicBool,
    pub(super) used: Mutex<Instant>,
    watcher: Mutex<Option<notify::RecommendedWatcher>>,
}

impl Index {
    /// An index of `root` (canonical) holding at most `max` paths, walked on the blocking pool
    /// now and watched after.
    pub fn start(root: PathBuf, max: usize) -> Arc<Index> {
        let index = Self::new(root, max);
        let first = index.clone();
        tokio::task::spawn_blocking(move || {
            // inotify's recursive watch adds one per folder: blocking work, so it runs here.
            first.watch();
            first.rewalk();
            first.ready.send_replace(true);
        });
        index
    }

    fn new(root: PathBuf, max: usize) -> Arc<Self> {
        Arc::new(Index {
            root,
            max,
            tree: Mutex::default(),
            snapshot: RwLock::new(Arc::default()),
            changes: tokio::sync::watch::channel(0).0,
            ready: tokio::sync::watch::channel(false).0,
            walks: AtomicUsize::new(0),
            walked: Mutex::new(Instant::now()),
            walking: AtomicBool::new(true),
            watched: AtomicBool::new(false),
            used: Mutex::new(Instant::now()),
            watcher: Mutex::new(None),
        })
    }

    /// The index now, once its first walk is in.
    pub async fn snapshot(self: &Arc<Self>) -> Arc<Snapshot> {
        *lock(&self.used) = Instant::now();
        let mut ready = self.ready.subscribe();
        let _ = ready.wait_for(|ready| *ready).await;
        if !self.watched.load(Ordering::Relaxed) && lock(&self.walked).elapsed() > FRESH_FOR {
            self.rewalk_in_background();
        }
        #[cfg(target_os = "macos")]
        {
            let index = self.clone();
            let _ = tokio::task::spawn_blocking(move || index.reconcile()).await;
        }
        self.current()
    }

    pub fn current(&self) -> Arc<Snapshot> {
        self.snapshot
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Bumped after each applied change.
    pub fn changes(&self) -> tokio::sync::watch::Receiver<u64> {
        self.changes.subscribe()
    }

    fn publish(&self, tree: &Tree) {
        let snapshot = Arc::new(tree.snapshot());
        *self.snapshot.write().unwrap_or_else(PoisonError::into_inner) = snapshot;
        self.changes.send_modify(|n| *n += 1);
    }

    /// Walks everything again. Blocks.
    fn rewalk(&self) {
        self.walking.store(true, Ordering::SeqCst);
        self.walks.fetch_add(1, Ordering::Relaxed);
        let walked = walk(&self.root, "", self.max);
        let mut tree = lock(&self.tree);
        #[cfg(target_os = "macos")]
        {
            tree.stamps = walked.stamps;
        }
        tree.max = self.max;
        tree.paths = walked.paths.into_iter().collect();
        tree.complete = walked.complete;
        self.publish(&tree);
        *lock(&self.walked) = Instant::now();
        self.walking.store(false, Ordering::SeqCst);
    }

    fn rewalk_in_background(self: &Arc<Self>) {
        if self.walking.swap(true, Ordering::SeqCst) {
            return;
        }
        let this = self.clone();
        tokio::task::spawn_blocking(move || this.rewalk());
    }

    /// Starts the watcher, which feeds [`Index::settle`]. Without one, searches walk again when
    /// the last walk is stale.
    fn watch(self: &Arc<Self>) {
        use notify::Watcher;
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            let _ = tx.send(event);
        });
        let Ok(mut watcher) = watcher else { return };
        if watcher
            .watch(&self.root, notify::RecursiveMode::Recursive)
            .is_err()
        {
            return;
        }
        self.watched.store(true, Ordering::Relaxed);
        *lock(&self.watcher) = Some(watcher);
        tokio::spawn(settle(Arc::downgrade(self), rx));
    }

    /// Lists each touched folder and rebuilds any subtrees named in a loss event. Blocks.
    fn apply(&self, paths: BTreeSet<PathBuf>, lost: BTreeSet<PathBuf>) {
        let mut dirs = BTreeSet::new();
        let mut subtrees = BTreeSet::new();
        for path in paths.union(&lost) {
            let Ok(relative) = path.strip_prefix(&self.root) else {
                continue;
            };
            let Some(relative) = relative.to_str() else {
                continue;
            };
            let relative = relative.replace('\\', "/");
            if relative.split('/').any(|part| part == ".git") {
                continue;
            }
            if lost.contains(path) {
                if relative.is_empty() {
                    self.rewalk();
                    return;
                }
                subtrees.insert(relative.clone());
            }
            // The folder it sits in changed; so did it, if it is a folder.
            let parent = relative.rsplit_once('/').map_or("", |(p, _)| p).to_owned();
            dirs.insert(parent);
            if !relative.is_empty() {
                dirs.insert(relative);
            }
        }
        if dirs.is_empty() {
            return;
        }
        if dirs.len() > MAX_RESCANS {
            self.rewalk();
            return;
        }
        let mut tree = lock(&self.tree);
        // Forget only the named subtrees. Listing their parents admits them again
        // through the usual ignore rules and walks them once if they still exist.
        for dir in subtrees {
            tree.remove(&dir);
        }
        for dir in &dirs {
            tree.rescan(&self.root, dir);
        }
        self.publish(&tree);
    }

    #[cfg(target_os = "macos")]
    fn reconcile(&self) {
        // Keep searches responsive during an in-flight walk or event burst. The
        // next search will check the same batch if this one could not acquire it.
        let mut tree = match self.tree.try_lock() {
            Ok(tree) => tree,
            Err(std::sync::TryLockError::Poisoned(error)) => error.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return,
        };
        let changed = tree.stamps.changed(&self.root);
        if !changed.is_empty() {
            for dir in changed {
                tree.rescan(&self.root, &dir);
            }
            self.publish(&tree);
        }
    }

    /// The best `limit` paths for `query`, best first; an empty query lists files in path order.
    pub fn rank(snapshot: &Snapshot, query: &str, limit: usize) -> Vec<FileMatch> {
        rank(&snapshot.items, query, limit)
    }
}

/// Gathers the watcher's events into bursts and applies each, until the index is gone.
async fn settle(
    index: std::sync::Weak<Index>,
    mut events: tokio::sync::mpsc::UnboundedReceiver<notify::Result<notify::Event>>,
) {
    while let Some(first) = events.recv().await {
        let mut paths = BTreeSet::new();
        let mut lost = BTreeSet::new();
        let mut lost_root = false;
        let mut take = |event: notify::Result<notify::Event>, paths: &mut BTreeSet<PathBuf>| match event {
            Ok(event) => {
                // notify maps MustScanSubDirs (including UserDropped and KernelDropped)
                // to Rescan. Its SinceNow stream has no history to replay.
                if event.need_rescan() || event.info() == Some("root changed") {
                    lost_root |= event.paths.is_empty();
                    lost.extend(event.paths);
                    return;
                }
                // Reads and opens change nothing.
                if !matches!(event.kind, notify::EventKind::Access(_)) {
                    paths.extend(event.paths);
                }
            }
            Err(_) => lost_root = true,
        };
        take(first, &mut paths);
        let until = tokio::time::Instant::now() + SETTLE;
        loop {
            tokio::select! {
                event = events.recv() => match event {
                    Some(event) => take(event, &mut paths),
                    None => break,
                },
                () = tokio::time::sleep_until(until) => break,
            }
        }
        let Some(index) = index.upgrade() else { return };
        // The first walk applies everything; changes during it are in it or come after.
        let mut ready = index.ready.subscribe();
        let _ = ready.wait_for(|ready| *ready).await;
        let applied = tokio::task::spawn_blocking(move || {
            if lost_root {
                index.rewalk();
            } else {
                index.apply(paths, lost);
            }
        })
        .await;
        if applied.is_err() {
            return;
        }
    }
}

/// The best `limit` of `items` for `query`, best first.
pub fn rank(items: &[Item], query: &str, limit: usize) -> Vec<FileMatch> {
    let query = query.trim();
    if query.is_empty() {
        return items
            .iter()
            .filter(|i| !i.dir)
            .take(limit)
            .map(|i| FileMatch {
                path: i.path.to_string(),
                directory: false,
                positions: Vec::new(),
            })
            .collect();
    }
    let pattern = Pattern::new(query, CaseMatching::Smart, Normalization::Smart, AtomKind::Fuzzy);
    let need = mask_of(&query.replace(char::is_whitespace, ""));
    let score_range = |range: &[Item], offset: usize| {
        let mut matcher = Matcher::new(Config::DEFAULT.match_paths());
        let mut buffer = Vec::new();
        let mut scored = Vec::new();
        for (at, item) in range.iter().enumerate() {
            if item.mask & need != need {
                continue;
            }
            if let Some(score) = pattern.score(Utf32Str::new(&item.path, &mut buffer), &mut matcher) {
                scored.push((score, offset + at));
            }
        }
        scored
    };
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(8));
    let mut scored: Vec<(u32, usize)> = if items.len() < PARALLEL_FROM || threads < 2 {
        score_range(items, 0)
    } else {
        let chunk = items.len().div_ceil(threads);
        std::thread::scope(|scope| {
            let parts: Vec<_> = items
                .chunks(chunk)
                .enumerate()
                .map(|(n, part)| {
                    let score_range = &score_range;
                    scope.spawn(move || score_range(part, n * chunk))
                })
                .collect();
            parts
                .into_iter()
                .flat_map(|part| part.join().unwrap_or_default())
                .collect()
        })
    };
    // Best score first; among equals, shorter paths, then path order.
    let order = |a: &(u32, usize), b: &(u32, usize)| {
        b.0.cmp(&a.0)
            .then(items[a.1].path.len().cmp(&items[b.1].path.len()))
            .then(a.1.cmp(&b.1))
    };
    if scored.len() > limit && limit > 0 {
        scored.select_nth_unstable_by(limit - 1, order);
        scored.truncate(limit);
    }
    scored.sort_unstable_by(order);
    let mut matcher = Matcher::new(Config::DEFAULT.match_paths());
    let mut buffer = Vec::new();
    scored
        .into_iter()
        .take(limit)
        .map(|(_, at)| {
            let item = &items[at];
            let mut positions = Vec::new();
            pattern.indices(
                Utf32Str::new(&item.path, &mut buffer),
                &mut matcher,
                &mut positions,
            );
            positions.sort_unstable();
            positions.dedup();
            FileMatch {
                path: item.path.to_string(),
                directory: item.dir,
                positions,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn search_repairs_silent_changes_even_after_an_unrelated_event() {
        let place = tempfile::tempdir().unwrap();
        let root = place.path().canonicalize().unwrap();
        std::fs::create_dir(root.join("src")).unwrap();
        std::fs::write(root.join("src/old"), "").unwrap();
        // Use the real walk and search, without starting a watcher.
        let index = Index::new(root.clone(), MAX_PATHS);
        index.rewalk();
        index.watched.store(true, Ordering::Relaxed);
        index.ready.send_replace(true);
        std::fs::rename(root.join("src/old"), root.join("src/new")).unwrap();
        std::fs::create_dir_all(root.join("docs/deep")).unwrap();
        std::fs::write(root.join("docs/deep/notes"), "").unwrap();
        index.apply(BTreeSet::from([root.join("docs")]), BTreeSet::new());
        assert_eq!(
            index.snapshot().await.files().collect::<Vec<_>>(),
            ["docs/deep/notes", "src/new"]
        );
        std::fs::remove_file(root.join("docs/deep/notes")).unwrap();
        index.apply(BTreeSet::new(), BTreeSet::from([root.join("docs")]));
        assert_eq!(index.current().files().collect::<Vec<_>>(), ["src/new"]);
        assert_eq!(index.walks.load(Ordering::Relaxed), 1);
    }

    fn items(list: &[&str]) -> Vec<Item> {
        list.iter()
            .map(|p| item(p.trim_end_matches('/').to_owned(), p.ends_with('/')))
            .collect()
    }

    #[test]
    fn the_closest_file_ranks_first_with_its_matched_letters() {
        let items = items(&[
            "apps/daemon/src/store/mod.rs",
            "apps/daemon/src/orchestrator.rs",
            "docs/ARCHITECTURE.md",
            "apps/daemon/src/",
        ]);
        let found = rank(&items, "orch", 10);
        assert_eq!(found[0].path, "apps/daemon/src/orchestrator.rs");
        let matched: String = found[0]
            .positions
            .iter()
            .map(|&at| found[0].path.chars().nth(at as usize).unwrap())
            .collect();
        assert_eq!(matched.to_lowercase(), "orch");
        assert!(found.iter().all(|m| m.path != "apps/daemon/src/store/mod.rs"));
        let listed: Vec<String> = rank(&items, "", 10).into_iter().map(|m| m.path).collect();
        assert_eq!(listed.len(), 3, "an empty query lists files only");
    }
}
