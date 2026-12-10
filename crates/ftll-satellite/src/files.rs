//! Workspace file search: every path in a project that git wouldn't ignore, fuzzy-matched.
//!
//! Each project's path list is walked once and kept. Searches that arrive during the first walk
//! wait for that walk instead of starting their own. A search older than [`FRESH_FOR`] answers from
//! the list it has and walks again in the background, so typing never waits on a walk after the
//! first one. Symlinks are left out, so a result never leads outside the project.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ftll_protocol::FileMatch;
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

/// How long a walk's paths count as current.
const FRESH_FOR: Duration = Duration::from_secs(10);
/// At most this many paths are kept per project, so a huge tree can't eat the daemon's memory.
const MAX_PATHS: usize = 200_000;
pub const MAX_RESULTS: u32 = 100;

struct Listing {
    walked: Instant,
    /// `(relative path, is a directory)`, `/`-separated.
    paths: Arc<Vec<(String, bool)>>,
    refreshing: bool,
}

#[derive(Default)]
pub struct FileIndex {
    projects: Arc<Mutex<HashMap<String, Listing>>>,
    /// Held while a project's first walk runs.
    first_walks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// First walks done, for tests.
    cold_walks: std::sync::atomic::AtomicUsize,
}

/// Every path under `root` that `.gitignore`, `.ignore` and git's excludes don't hide, hidden
/// files skipped.
pub fn walk(root: &str) -> Vec<(String, bool)> {
    let mut paths = Vec::new();
    for entry in ignore::WalkBuilder::new(root).build().flatten() {
        if entry.depth() == 0 || entry.path_is_symlink() {
            continue;
        }
        let Ok(relative) = entry.path().strip_prefix(root) else {
            continue;
        };
        let directory = entry.file_type().is_some_and(|t| t.is_dir());
        let relative = relative.to_string_lossy().replace('\\', "/");
        paths.push((relative, directory));
        if paths.len() >= MAX_PATHS {
            break;
        }
    }
    paths
}

/// The best `limit` of `paths` for `query`, best first. An empty query lists files in walk order.
pub fn rank(paths: &[(String, bool)], query: &str, limit: u32) -> Vec<FileMatch> {
    let limit = limit.clamp(1, MAX_RESULTS) as usize;
    let query = query.trim();
    if query.is_empty() {
        return paths
            .iter()
            .filter(|(_, directory)| !directory)
            .take(limit)
            .map(|(path, directory)| FileMatch {
                path: path.clone(),
                directory: *directory,
                positions: Vec::new(),
            })
            .collect();
    }
    let pattern = Pattern::parse(query, CaseMatching::Smart, Normalization::Smart);
    let mut matcher = Matcher::new(Config::DEFAULT.match_paths());
    let mut buffer = Vec::new();
    let mut scored: Vec<(u32, usize)> = paths
        .iter()
        .enumerate()
        .filter_map(|(at, (path, _))| {
            let score = pattern.score(Utf32Str::new(path, &mut buffer), &mut matcher)?;
            Some((score, at))
        })
        .collect();
    // Best score first; among equals, shorter paths, then walk order.
    scored.sort_unstable_by(|a, b| {
        b.0.cmp(&a.0)
            .then(paths[a.1].0.len().cmp(&paths[b.1].0.len()))
            .then(a.1.cmp(&b.1))
    });
    scored
        .into_iter()
        .take(limit)
        .map(|(_, at)| {
            let (path, directory) = &paths[at];
            let mut positions = Vec::new();
            pattern.indices(Utf32Str::new(path, &mut buffer), &mut matcher, &mut positions);
            positions.sort_unstable();
            positions.dedup();
            FileMatch {
                path: path.clone(),
                directory: *directory,
                positions,
            }
        })
        .collect()
}

impl FileIndex {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Listing>> {
        self.projects.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn paths(&self, root: &str) -> Arc<Vec<(String, bool)>> {
        let stale = {
            let mut projects = self.lock();
            match projects.get_mut(root) {
                Some(listing) if listing.walked.elapsed() < FRESH_FOR => return listing.paths.clone(),
                Some(listing) => {
                    let refresh = !listing.refreshing;
                    listing.refreshing = true;
                    Some((listing.paths.clone(), refresh))
                }
                None => None,
            }
        };
        match stale {
            Some((paths, refresh)) => {
                if refresh {
                    let projects = self.projects.clone();
                    let root = root.to_owned();
                    tokio::task::spawn_blocking(move || {
                        let paths = Arc::new(walk(&root));
                        let mut projects = projects.lock().unwrap_or_else(PoisonError::into_inner);
                        projects.insert(
                            root,
                            Listing {
                                walked: Instant::now(),
                                paths,
                                refreshing: false,
                            },
                        );
                    });
                }
                paths
            }
            None => {
                let first = {
                    let mut walks = self.first_walks.lock().unwrap_or_else(PoisonError::into_inner);
                    walks.entry(root.to_owned()).or_default().clone()
                };
                let _walking = first.lock().await;
                if let Some(listing) = self.lock().get(root) {
                    return listing.paths.clone();
                }
                self.cold_walks.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let owned = root.to_owned();
                let paths = Arc::new(
                    tokio::task::spawn_blocking(move || walk(&owned))
                        .await
                        .unwrap_or_default(),
                );
                self.lock().insert(
                    root.to_owned(),
                    Listing {
                        walked: Instant::now(),
                        paths: paths.clone(),
                        refreshing: false,
                    },
                );
                paths
            }
        }
    }

    /// The best matches for `query` under the project folder `root`.
    pub async fn search(&self, root: &str, query: &str, limit: u32) -> Vec<FileMatch> {
        let paths = self.paths(root).await;
        let query = query.to_owned();
        tokio::task::spawn_blocking(move || rank(&paths, &query, limit))
            .await
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(list: &[&str]) -> Vec<(String, bool)> {
        list.iter()
            .map(|p| (p.trim_end_matches('/').to_owned(), p.ends_with('/')))
            .collect()
    }

    #[test]
    fn the_closest_file_ranks_first_with_its_matched_letters() {
        let paths = paths(&[
            "apps/daemon/src/store/mod.rs",
            "apps/daemon/src/orchestrator.rs",
            "docs/ARCHITECTURE.md",
            "apps/daemon/src/",
        ]);
        let found = rank(&paths, "orch", 10);
        assert_eq!(found[0].path, "apps/daemon/src/orchestrator.rs");
        let matched: String = found[0]
            .positions
            .iter()
            .map(|&at| found[0].path.chars().nth(at as usize).unwrap())
            .collect();
        assert_eq!(matched.to_lowercase(), "orch");
        assert!(found.iter().all(|m| m.path != "apps/daemon/src/store/mod.rs"));
    }

    #[test]
    fn folders_match_too_and_an_empty_query_lists_files() {
        let paths = paths(&["src/", "src/main.rs", "README.md"]);
        assert!(
            rank(&paths, "src", 10)
                .iter()
                .any(|m| m.directory && m.path == "src")
        );
        let listed: Vec<String> = rank(&paths, "", 10).into_iter().map(|m| m.path).collect();
        assert_eq!(listed, ["src/main.rs", "README.md"]);
    }

    /// Regression (review of #5): every search before the first walk finished walked again.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn searches_during_the_first_walk_share_it() {
        let root = tempfile::tempdir().unwrap();
        for n in 0..2_000 {
            std::fs::write(root.path().join(format!("file-{n}.rs")), "").unwrap();
        }
        let index = Arc::new(FileIndex::default());
        let root_str = root.path().to_str().unwrap().to_owned();
        let searches: Vec<_> = (0..8)
            .map(|_| {
                let (index, root) = (index.clone(), root_str.clone());
                tokio::spawn(async move { index.search(&root, "file", 5).await })
            })
            .collect();
        for search in searches {
            assert_eq!(search.await.unwrap().len(), 5);
        }
        assert_eq!(
            index.cold_walks.load(std::sync::atomic::Ordering::Relaxed),
            1,
            "one walk served all eight"
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_left_out() {
        let outside = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("real.rs"), "").unwrap();
        std::os::unix::fs::symlink(outside.path(), root.path().join("escape")).unwrap();
        let walked = walk(root.path().to_str().unwrap());
        let names: Vec<&str> = walked.iter().map(|(p, _)| p.as_str()).collect();
        assert_eq!(names, ["real.rs"]);
    }

    #[test]
    fn a_walk_skips_what_git_ignores() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(root.path().join(".git")).unwrap();
        std::fs::create_dir_all(root.path().join("target/debug")).unwrap();
        std::fs::create_dir_all(root.path().join("src")).unwrap();
        std::fs::write(root.path().join(".gitignore"), "target/\n").unwrap();
        std::fs::write(root.path().join("target/debug/big.bin"), "x").unwrap();
        std::fs::write(root.path().join("src/lib.rs"), "x").unwrap();
        let walked = walk(root.path().to_str().unwrap());
        let names: Vec<&str> = walked.iter().map(|(p, _)| p.as_str()).collect();
        assert!(names.contains(&"src/lib.rs"), "got {names:?}");
        assert!(!names.iter().any(|p| p.starts_with("target")), "got {names:?}");
    }
}
