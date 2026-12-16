//! Git status, pushed. One watcher per workspace folder, shared by every subscription to a
//! thread working there, and gone with the last of them.
//!
//! A watcher reads the status, then waits for a reason to read it again: a file event under the
//! repository's git folders (HEAD, the index, refs, packed refs: a commit, a checkout, a fetch or
//! a rebase, from FTLL, the agent or the user), a turn in it ending, `git.refresh` (the app
//! regained focus), or 30 s passing, as T3 Code does. Bursts within 150 ms are read once, and a
//! status is sent only when it differs from the last.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use ftll_backend::Backend;
use ftll_link::{Link, Payload};
use ftll_protocol::git::{CheckoutStatus, GitStatus};
use ftll_protocol::{Notification, RequestId, StreamItem, ThreadId};
use notify::Watcher;
use tokio::sync::{Notify, watch};
use tokio::task::AbortHandle;

use super::ops;
use super::run::git;
use crate::orchestrator::Orchestrator;

/// A status is read again at least this often.
pub const TICK: Duration = Duration::from_secs(30);
/// Changes this close together are read once.
pub const DEBOUNCE: Duration = Duration::from_millis(150);
/// A backed-up link is tried again after this long.
const BACKED_UP: Duration = Duration::from_millis(20);

/// Every workspace being watched, by folder.
#[derive(Default)]
pub struct Hub {
    entries: Mutex<HashMap<PathBuf, Weak<Entry>>>,
    // A move closes only this thread's subscriptions, even in a shared checkout.
    followers: Mutex<HashMap<ThreadId, watch::Sender<()>>>,
}

/// One workspace's watcher. Dropping the last handle stops it.
pub struct Entry {
    status: watch::Receiver<Option<GitStatus>>,
    wake: Arc<Notify>,
    task: AbortHandle,
}

impl Drop for Entry {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Entry {
    pub fn status(&self) -> watch::Receiver<Option<GitStatus>> {
        self.status.clone()
    }
}

impl Hub {
    fn retirement(&self, thread: &ThreadId) -> watch::Receiver<()> {
        let mut followers = self.followers.lock().unwrap_or_else(PoisonError::into_inner);
        followers.retain(|_, sender| sender.receiver_count() != 0);
        followers.entry(thread.clone()).or_default().subscribe()
    }

    pub(crate) fn retire(&self, thread: &ThreadId) {
        self.followers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(thread);
    }

    /// The watcher for `dir`, started if none is running.
    pub fn subscribe(&self, dir: &Path, worktree: bool, repo: bool) -> Arc<Entry> {
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        entries.retain(|_, e| e.strong_count() > 0);
        if let Some(entry) = entries.get(dir).and_then(Weak::upgrade) {
            return entry;
        }
        let (tx, status) = watch::channel(None);
        let wake = Arc::new(Notify::new());
        let task = tokio::spawn(keep(dir.to_owned(), worktree, repo, tx, wake.clone())).abort_handle();
        let entry = Arc::new(Entry { status, wake, task });
        entries.insert(dir.to_owned(), Arc::downgrade(&entry));
        entry
    }

    /// Reads `dir`'s status again soon, if anyone watches it.
    pub fn refresh(&self, dir: &Path) {
        let entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(entry) = entries.get(dir).and_then(Weak::upgrade) {
            entry.wake.notify_one();
        }
    }

    /// How many workspaces are watched now.
    pub fn watched(&self) -> usize {
        let entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        entries.values().filter(|e| e.strong_count() > 0).count()
    }
}

/// Whether a file event can change the status. Object writes, logs and FTLL's own temporary
/// indexes can't.
fn matters(path: &Path) -> bool {
    let text = path.to_string_lossy();
    !(text.contains("/objects/") || text.contains("/logs/") || text.contains(".ftll-"))
}

async fn keep(
    dir: PathBuf,
    worktree: bool,
    repo: bool,
    tx: watch::Sender<Option<GitStatus>>,
    wake: Arc<Notify>,
) {
    // Held for the life of the task.
    let _watcher = if repo {
        watch_git(&dir, wake.clone()).await
    } else {
        None
    };
    loop {
        let status = ops::status(&dir, worktree).await;
        tx.send_if_modified(|current| {
            let same = current.as_ref().is_some_and(|c| {
                GitStatus { at: 0, ..c.clone() }
                    == GitStatus {
                        at: 0,
                        ..status.clone()
                    }
            });
            if !same {
                *current = Some(status);
            }
            !same
        });
        tokio::select! {
            _ = wake.notified() => {}
            _ = tokio::time::sleep(TICK) => {}
        }
        tokio::time::sleep(DEBOUNCE).await;
    }
}

/// Watches the git folders of the repository at `dir`. `None` if the platform can't.
async fn watch_git(dir: &Path, wake: Arc<Notify>) -> Option<notify::RecommendedWatcher> {
    let out = git(
        dir,
        [
            "rev-parse",
            "--path-format=absolute",
            "--absolute-git-dir",
            "--git-common-dir",
        ],
    )
    .output()
    .await
    .ok()?;
    let mut lines = out.lines();
    let own = PathBuf::from(lines.next()?);
    let common = PathBuf::from(lines.next()?);
    tokio::task::spawn_blocking(move || {
        let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
            if let Ok(event) = event
                && event.paths.iter().any(|p| matters(p))
            {
                wake.notify_one();
            }
        })
        .ok()?;
        watcher.watch(&own, notify::RecursiveMode::NonRecursive).ok()?;
        if common != own {
            let _ = watcher.watch(&common, notify::RecursiveMode::NonRecursive);
        }
        let _ = watcher.watch(&common.join("refs"), notify::RecursiveMode::Recursive);
        Some(watcher)
    })
    .await
    .ok()
    .flatten()
}

/// Sends `thread`'s workspace status on subscription `id` now and whenever it changes, until the
/// link is gone. A thread whose folder can't be resolved sends nothing and waits to be dropped.
pub async fn follow<B: Backend>(
    orchestrator: Arc<Orchestrator<B>>,
    thread: ThreadId,
    id: RequestId,
    link: Link,
) {
    // Register before resolving the checkout so a move during git discovery also
    // cancels the old watcher. Keep the event subscription alive for ThreadDeleted.
    let mut retired = orchestrator.git.watch.retirement(&thread);
    tokio::select! {
        biased;
        _ = retired.changed() => {}
        () = follow_workspace(orchestrator, thread, id, link) => return,
    }
    std::future::pending().await
}

async fn follow_workspace<B: Backend>(
    orchestrator: Arc<Orchestrator<B>>,
    thread: ThreadId,
    id: RequestId,
    link: Link,
) {
    let entry = match orchestrator.git_set(&thread).await {
        Ok(set) if set.members.len() > 1 => {
            let entries: Vec<_> = set
                .members
                .iter()
                .map(|target| orchestrator.git.watch.subscribe(&target.dir, true, true))
                .collect();
            let mut streams: Vec<_> = entries.iter().map(|e| e.status()).collect();
            loop {
                let values: Option<Vec<_>> = streams
                    .iter_mut()
                    .map(|s| s.borrow_and_update().clone())
                    .collect();
                if let Some(values) = values {
                    let mut combined = GitStatus {
                        workspace: set.root.to_string_lossy().into_owned(),
                        repo: true,
                        worktree: true,
                        ..Default::default()
                    };
                    for (member, value) in set.members.iter().zip(values) {
                        combined.checkouts.push(CheckoutStatus {
                            folder: set.folder(member).to_owned(),
                            repo: value.repo,
                            changed: value.changed(),
                            branch: value.branch,
                            head: value.head,
                        });
                        combined.repo &= value.repo;
                        combined.staged += value.staged;
                        combined.unstaged += value.unstaged;
                        combined.untracked += value.untracked;
                        combined.conflicted += value.conflicted;
                        combined.ahead += value.ahead;
                        combined.behind += value.behind;
                        combined.at = combined.at.max(value.at);
                    }
                    if !send(&link, &id, combined).await {
                        return;
                    }
                }
                let waits = streams.iter_mut().map(|rx| Box::pin(rx.changed()));
                if futures_util::future::select_all(waits).await.0.is_err() {
                    return;
                }
            }
        }
        Ok(set) => orchestrator
            .git
            .watch
            .subscribe(&set.members[0].dir, set.members[0].worktree, true),
        Err(_) => match orchestrator.git_workspace_dir(&thread).await {
            // Not a repository (or not any more): say so once, with no watcher on it.
            Some((dir, worktree)) => orchestrator.git.watch.subscribe(&dir, worktree, false),
            None => return std::future::pending().await,
        },
    };
    let mut status = entry.status();
    loop {
        let current = status.borrow_and_update().clone();
        if let Some(current) = current
            && !send(&link, &id, current).await
        {
            return;
        }
        if status.changed().await.is_err() {
            return std::future::pending().await;
        }
    }
}

async fn send(link: &Link, id: &RequestId, status: GitStatus) -> bool {
    let payload = match Payload::json(&Notification::Stream {
        subscription: id.clone(),
        item: StreamItem::Git(status),
    }) {
        Ok(payload) => payload,
        Err(error) => {
            tracing::error!(%error, "could not encode a git status");
            return false;
        }
    };
    link.notify_retry(payload, BACKED_UP).await.is_ok()
}

impl<B: Backend> Orchestrator<B> {
    /// The folder a thread works in, resolved, without checking it is a repository.
    pub(crate) async fn git_workspace_dir(&self, thread: &ThreadId) -> Option<(PathBuf, bool)> {
        let id = thread.clone();
        let (thread, project) = self
            .read(move |store| -> crate::store::Result<_> {
                let Some(thread) = store.thread(&id)? else {
                    return Ok(None);
                };
                Ok(store.project(&thread.project)?.map(|p| (thread, p)))
            })
            .await
            .ok()
            .flatten()?;
        let (path, worktree) = match &thread.workspace {
            Some(w) => (w.path.clone(), true),
            None => (project.path.clone(), false),
        };
        let dir = tokio::fs::canonicalize(&path)
            .await
            .unwrap_or_else(|_| PathBuf::from(path));
        Some((dir, worktree))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn object_writes_and_ftll_indexes_dont_wake_a_watcher() {
        assert!(matters(Path::new("/r/.git/HEAD")));
        assert!(matters(Path::new("/r/.git/refs/heads/main")));
        assert!(!matters(Path::new("/r/.git/objects/ab/cdef")));
        assert!(!matters(Path::new("/r/.git/logs/HEAD")));
        assert!(!matters(Path::new("/r/.git/index.ftll-1234")));
    }
}
