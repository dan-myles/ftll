//! Workspace files: the tree, the viewer's reads, small saves, file and content search, and
//! "Open in" an editor, all inside a thread's checkout or a project's folder on this machine.
//!
//! A request names a [`Scope`]; its folder is the thread's worktree (or its project's folder),
//! resolved through symlinks and refused when it no longer resolves to itself. Every path in it
//! goes through [`fsops`], which opens the folder as a capability and never leaves it. Nothing
//! here blocks an async worker: file work runs on the blocking pool.
//!
//! - [`index`]: one index per folder, walked once, kept current from file events.
//! - [`grep`]: content search over an index, streamed and stopped with its subscription.
//! - [`editors`]: the editors installed here, and opening a file in one.

pub mod editors;
pub mod fsops;
pub mod grep;
pub mod index;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ftll_backend::Backend;
use ftll_protocol::files::{self, Command, MAX_FOUND, Reply, Scope};
use ftll_protocol::{ErrorCode, Reply as AnyReply, RpcError};

use crate::orchestrator::{Orchestrator, internal, not_found};

/// The most folders indexed at once; the one used longest ago goes first.
const MAX_INDEXES: usize = 8;
/// An index nobody searched for this long is dropped (and its watcher with it).
const IDLE: Duration = Duration::from_secs(15 * 60);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How much the index and content search may take on.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// The most paths one folder's index holds.
    pub max_paths: usize,
    /// How long one content search may run.
    pub grep_budget: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_paths: index::MAX_PATHS,
            grep_budget: Duration::from_millis(files::GREP_BUDGET_MS),
        }
    }
}

/// This machine's file indexes, save locks and running searches.
#[derive(Default)]
pub struct Files {
    limits: Mutex<Limits>,
    indexes: Mutex<HashMap<PathBuf, Arc<index::Index>>>,
    /// One lock per file being saved, so two saves of it check and write one at a time.
    saves: Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>,
    /// Content searches' workers, for tests.
    pub greps: Arc<grep::Gauge>,
}

impl Files {
    /// Changes the limits for indexes started and searches run after this.
    pub fn set_limits(&self, limits: Limits) {
        *lock(&self.limits) = limits;
    }

    pub fn limits(&self) -> Limits {
        *lock(&self.limits)
    }

    /// The index of folder `root` (canonical), started on first use.
    pub fn index(&self, root: &Path) -> Arc<index::Index> {
        let mut indexes = lock(&self.indexes);
        indexes.retain(|_, index| lock(&index.used).elapsed() < IDLE);
        if let Some(index) = indexes.get(root) {
            return index.clone();
        }
        if indexes.len() >= MAX_INDEXES
            && let Some(oldest) = indexes
                .iter()
                .min_by_key(|(_, index)| *lock(&index.used))
                .map(|(root, _)| root.clone())
        {
            indexes.remove(&oldest);
        }
        let index = index::Index::start(root.to_owned(), self.limits().max_paths);
        indexes.insert(root.to_owned(), index.clone());
        index
    }

    fn save_lock(&self, file: PathBuf) -> Arc<tokio::sync::Mutex<()>> {
        let mut saves = lock(&self.saves);
        saves.retain(|_, l| Arc::strong_count(l) > 1);
        saves.entry(file).or_default().clone()
    }
}

/// Reads keep no receipt and run again when repeated.
pub fn is_read(command: &ftll_protocol::Command) -> bool {
    matches!(command, ftll_protocol::Command::Files(command) if !command.changes())
}

async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, RpcError> + Send + 'static,
) -> Result<T, RpcError> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|_| RpcError::new(ErrorCode::Internal, "the file work stopped unexpectedly"))?
}

impl<B: Backend> Orchestrator<B> {
    /// The folder `scope` works in, symlinks resolved.
    pub async fn files_root(&self, scope: &Scope) -> Result<PathBuf, RpcError> {
        let scope = scope.clone();
        let (recorded, worktree) = self
            .read(move |store| -> crate::store::Result<Option<(String, bool)>> {
                match &scope {
                    Scope::Thread(thread) => {
                        let Some(thread) = store.thread(thread)? else {
                            return Ok(None);
                        };
                        if let Some(workspace) = &thread.workspace {
                            return Ok(Some((workspace.path.clone(), true)));
                        }
                        Ok(store.project(&thread.project)?.map(|p| (p.path, false)))
                    }
                    Scope::Project(project) => Ok(store.project(project)?.map(|p| (p.path, false))),
                }
            })
            .await
            .map_err(internal)?
            .ok_or_else(|| not_found("thread or project"))?;
        let canonical = tokio::fs::canonicalize(&recorded)
            .await
            .map_err(|_| RpcError::new(ErrorCode::NotFound, format!("The folder {recorded} is gone")))?;
        // A worktree is recorded resolved; one that resolves elsewhere now had a symlink swapped in.
        if worktree && canonical != Path::new(&recorded) {
            return Err(RpcError::new(
                ErrorCode::BadRequest,
                format!("{recorded} no longer resolves to itself; FTLL won't read there"),
            ));
        }
        Ok(canonical)
    }

    pub(crate) async fn files_command(&self, command: Command) -> Result<AnyReply, RpcError> {
        let root = self.files_root(command.scope()).await?;
        let reply = match command {
            Command::List { dir, .. } => {
                let shown = dir.trim_matches('/').to_owned();
                let (entries, truncated) = blocking(move || fsops::list(&root, &dir)).await?;
                Reply::Entries {
                    dir: shown,
                    entries,
                    truncated,
                }
            }
            Command::Read { path, .. } => Reply::Content {
                file: blocking(move || fsops::read(&root, &path)).await?,
            },
            Command::Write { path, text, base, .. } => {
                let key = root.join(fsops::relative(&path)?);
                let save = self.files.save_lock(key);
                let _held = save.lock().await;
                let (hash, size) = blocking(move || fsops::write(&root, &path, &text, &base)).await?;
                Reply::Written { hash, size }
            }
            Command::Find { query, limit, .. } => {
                let index = self.files.index(&root);
                let snapshot = index.snapshot().await;
                let limit = limit.clamp(1, MAX_FOUND) as usize;
                let indexed = snapshot.items.len() as u32;
                let complete = snapshot.complete;
                let matches = blocking(move || Ok(index::Index::rank(&snapshot, &query, limit))).await?;
                Reply::Found {
                    matches,
                    indexed,
                    complete,
                }
            }
            // Dreaming: code drift (N3/S5)
            Command::Exist { paths, .. } => Reply::Missing {
                missing: blocking(move || fsops::missing(&root, &paths)).await?,
            },
            Command::Editors { .. } => Reply::Editors {
                editors: blocking(|| Ok(editors::installed())).await?,
            },
            Command::Open {
                path, editor, line, ..
            } => {
                let file = blocking(move || fsops::resolve_inside(&root, &path)).await?;
                editors::open(editor, file, line).await?;
                return Ok(AnyReply::Accepted);
            }
        };
        Ok(AnyReply::Workspace(reply))
    }

    /// The best `limit` paths for `query` in folder `root` (canonical), from its index: for the
    /// composer's `@` mentions, which share Go to file's index.
    pub(crate) async fn files_find_in(
        &self,
        root: &Path,
        query: String,
        limit: usize,
    ) -> Result<Vec<files::FileMatch>, RpcError> {
        let snapshot = self.files.index(root).snapshot().await;
        blocking(move || Ok(index::Index::rank(&snapshot, &query, limit))).await
    }

    /// Starts content search `query` in `scope`: the regex and the files to read, or why not.
    pub(crate) async fn grep_start(
        &self,
        scope: &Scope,
        query: &files::GrepQuery,
    ) -> Result<(PathBuf, Arc<index::Snapshot>, regex::bytes::Regex), RpcError> {
        let regex = grep::compile(query)?;
        let root = self.files_root(scope).await?;
        let snapshot = self.files.index(&root).snapshot().await;
        Ok((root, snapshot, regex))
    }
}
