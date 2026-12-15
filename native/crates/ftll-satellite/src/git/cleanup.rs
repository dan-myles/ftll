//! Cleanup rules (N3): with `worktrees.cleanup_archived_days` set (0, the default, is off), the
//! worktree of a thread archived that many days goes, and comes back when it's wanted.
//!
//! - **What goes.** A thread's own worktree, once the thread has been archived the given days, is
//!   idle, shares its worktree with no other thread, and has nothing to lose: no uncommitted or
//!   untracked files, and its branch is pushed (nothing ahead of its upstream) or already in the
//!   base branch. Its branch always stays. A detached worktree, or one git doesn't list as the
//!   project's, is left alone.
//! - **Order.** The thread is marked parked (with its branch) before `git worktree remove`, and
//!   the mark is taken back if the removal fails. A crash between the two leaves a parked thread
//!   whose folder is still there, which unparking only unmarks: nothing is lost either way.
//! - **Coming back.** Unarchiving the thread, or any command that gives it work, makes the
//!   worktree again at the same path from the kept branch, under the repository's lock, before
//!   the command runs. A thread whose branch is gone says so.
//! - The pass runs hourly and under each repository's lock, re-reading the thread there.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use ftll_backend::Backend;
use ftll_protocol::sidebar::Shelf;
use ftll_protocol::{Command, ErrorCode, Event, Millis, RpcError, Thread, ThreadId};

use super::run::{self, git};
use super::workspace::{busy, common_dir};
use super::{git_error, ops, parse};
use crate::orchestrator::{Orchestrator, internal};
use crate::store::{Batch, now};

/// The setting's key.
pub const SETTING: &str = "worktrees.cleanup_archived_days";
/// How often the pass runs.
pub const EVERY: Duration = Duration::from_secs(60 * 60);
const DAY: Millis = 24 * 60 * 60 * 1000;

/// Whether `command` gives `thread` work, so a parked worktree must come back first. Archiving,
/// deleting, renaming and reading a thread (its diff, its status) don't: looking at an archived
/// thread leaves its worktree cleaned up.
pub fn wants_checkout(command: &Command) -> Option<&ThreadId> {
    match command {
        Command::ThreadShelve { thread, shelf } if *shelf != Shelf::Archived => Some(thread),
        Command::ThreadRestore { thread, place, .. } if place.shelf != Shelf::Archived => Some(thread),
        Command::MessageSend { thread, .. }
        | Command::ThreadResume { thread, .. }
        | Command::SlashCommandRun { thread, .. }
        | Command::ThreadCompact { thread }
        | Command::QueueSendNow { thread, .. }
        | Command::DeliveryRetry { thread, .. }
        | Command::GitAction { thread, .. }
        | Command::GitSwitch { thread, .. }
        | Command::GitBranchCreate { thread, .. } => Some(thread),
        _ => None,
    }
}

/// Whether nothing in the worktree at `dir` would be lost by removing it, and its branch: no
/// changes or untracked files, on a branch that is pushed or already in `base`.
pub(super) async fn removable(dir: &Path) -> Result<Option<String>, RpcError> {
    let out = git(
        dir,
        ["status", "--porcelain=v2", "-z", "--untracked-files=normal"],
    )
    .output()
    .await
    .map_err(git_error)?;
    let s = parse::status(&out);
    if s.tracked_changes() + s.untracked > 0 {
        return Ok(None);
    }
    let Ok(branch) = git(dir, ["symbolic-ref", "--quiet", "--short", "HEAD"])
        .output()
        .await
    else {
        // Detached: no branch would keep its commits.
        return Ok(None);
    };
    let branch = branch.trim().to_owned();
    if branch.is_empty() {
        return Ok(None);
    }
    // Pushed: an upstream with nothing of ours ahead of it.
    if let Ok(ahead) = git(dir, ["rev-list", "--count", "@{upstream}..HEAD"])
        .output()
        .await
        && ahead.trim() == "0"
    {
        return Ok(Some(branch));
    }
    // Or already in the base branch.
    if let Some(base) = ops::base(dir).await
        && git(dir, ["merge-base", "--is-ancestor", "HEAD", base.as_str()])
            .output()
            .await
            .is_ok()
    {
        return Ok(Some(branch));
    }
    Ok(None)
}

impl<B: Backend> Orchestrator<B> {
    /// Days a thread stays archived before its worktree may go, for its project; `None` is off.
    fn cleanup_days(&self, thread: &Thread) -> Option<i64> {
        let days = self
            .settings
            .get()
            .get(SETTING, Some(&thread.project))
            .as_i64()
            .unwrap_or(0);
        (days > 0).then_some(days)
    }

    pub(super) async fn park(&self, thread: ThreadId, branch: Option<String>) -> Result<(), RpcError> {
        self.with(move |inner, live| {
            if inner.store.thread(&thread).map_err(internal)?.is_none() {
                return Ok(());
            }
            inner.commit(
                live,
                Batch {
                    events: vec![Event::ThreadWorktreeParked { thread, branch }],
                    ..Batch::default()
                },
            )?;
            Ok(())
        })
        .await
    }

    /// One pass at `at`: removes every worktree the rule lets go. Returns the threads parked.
    pub async fn cleanup_pass(self: &Arc<Self>, at: Millis) -> Vec<ThreadId> {
        let Ok(threads) = self.read(|store| store.threads()).await else {
            return Vec::new();
        };
        let mut parked = Vec::new();
        for thread in &threads {
            let Some(days) = self.cleanup_days(thread) else {
                continue;
            };
            let Some(workspace) = thread.workspace.as_deref() else {
                continue;
            };
            if !workspace.worktree {
                continue;
            }
            let since = thread.sidebar.placed_at.unwrap_or(thread.updated_at);
            // Another thread working in the same worktree keeps it.
            let shared = threads
                .iter()
                .any(|t| t.id != thread.id && t.workspace.as_ref().is_some_and(|w| w.path == workspace.path));
            let eligible = thread.sidebar.shelf == Shelf::Archived
                && at - since >= days.saturating_mul(DAY)
                && !busy(thread.status)
                && !shared;
            // A thread parked by a pass that stopped before the removal (a crash) is settled
            // either way: the removal finishes, or the mark goes.
            if !workspace.repositories.is_empty() {
                if (eligible || workspace.parked.is_some())
                    && matches!(self.retire_group(thread, workspace, None).await, Ok(true))
                {
                    parked.push(thread.id.clone());
                }
                continue;
            }
            let half_parked =
                workspace.parked.is_some() && tokio::fs::try_exists(&workspace.path).await.unwrap_or(false);
            if !half_parked && (workspace.parked.is_some() || !eligible) {
                continue;
            }
            match self.park_one(&thread.id, eligible).await {
                Ok(true) => parked.push(thread.id.clone()),
                Ok(false) => {}
                Err(error) => {
                    tracing::warn!(thread = %thread.id, error = %error.message, "cleanup left a worktree")
                }
            }
        }
        parked
    }

    /// Removes `thread`'s worktree if the rule still lets it go (`eligible`, and nothing to lose),
    /// under its repository's lock. A thread already parked whose folder is still there (a pass
    /// stopped between the two steps) has its removal finished, or its mark dropped when the
    /// worktree may no longer go.
    async fn park_one(&self, thread: &ThreadId, eligible: bool) -> Result<bool, RpcError> {
        let id = thread.clone();
        let Some((found, project)) = self
            .read(move |store| -> crate::store::Result<_> {
                let Some(t) = store.thread(&id)? else {
                    return Ok(None);
                };
                Ok(store.project(&t.project)?.map(|p| (t, p)))
            })
            .await
            .map_err(internal)?
        else {
            return Ok(false);
        };
        let Some(workspace) = found.workspace.as_deref() else {
            return Ok(false);
        };
        let root = tokio::fs::canonicalize(&project.path).await.map_err(|_| {
            RpcError::new(
                ErrorCode::NotFound,
                format!("The folder {} is gone", project.path),
            )
        })?;
        let Some(common) = common_dir(&root).await? else {
            return Ok(false);
        };
        let repo = self.git.repo_lock(&common);
        let _held = repo.lock().await;
        // Re-read under the lock: the thread may have been unarchived or given work meanwhile.
        let id = thread.clone();
        let Some(now_found) = self
            .read(move |store| store.thread(&id))
            .await
            .map_err(internal)?
        else {
            return Ok(false);
        };
        if now_found.workspace != found.workspace {
            return Ok(false);
        }
        let path = Path::new(&workspace.path);
        if !tokio::fs::try_exists(path).await.unwrap_or(false) {
            return Ok(false);
        }
        let already = workspace.parked.is_some();
        let still = eligible && now_found.sidebar.shelf == Shelf::Archived && !busy(now_found.status);
        let listed = super::workspace::list(&project, None).await?;
        let ours = listed.iter().any(|w| !w.main && Path::new(&w.path) == path);
        let branch = if still && ours {
            removable(path).await?
        } else {
            None
        };
        let Some(branch) = branch else {
            if already {
                // The worktree stays: so must the thread's view of it.
                self.park(thread.clone(), None).await?;
            }
            return Ok(false);
        };
        if !already {
            self.park(thread.clone(), Some(branch)).await?;
        }
        // Test seam: stop here, as a satellite killed between the two steps would.
        #[cfg(feature = "test-seams")]
        if self.git.halt_after_park.load(std::sync::atomic::Ordering::SeqCst) {
            return Ok(false);
        }
        let removed = git(&root, ["worktree", "remove", "--", workspace.path.as_str()])
            .deadline(run::WRITE)
            .output()
            .await;
        if let Err(error) = removed {
            // Take the mark back: the worktree is still there.
            self.park(thread.clone(), None).await?;
            return Err(git_error(error));
        }
        Ok(true)
    }

    /// Makes `thread`'s parked worktree again from its kept branch, if it is parked.
    pub(crate) async fn unpark(&self, thread: &ThreadId) -> Result<(), RpcError> {
        let id = thread.clone();
        let Some((found, project)) = self
            .read(move |store| -> crate::store::Result<_> {
                let Some(t) = store.thread(&id)? else {
                    return Ok(None);
                };
                Ok(store.project(&t.project)?.map(|p| (t, p)))
            })
            .await
            .map_err(internal)?
        else {
            return Ok(());
        };
        let Some(workspace) = found.workspace.as_deref() else {
            return Ok(());
        };
        if !workspace.repositories.is_empty() && workspace.parked.is_some() {
            return self.reopen_group(&found, workspace).await;
        }
        if workspace.parked.is_none() {
            return Ok(());
        }
        let root = tokio::fs::canonicalize(&project.path).await.map_err(|_| {
            RpcError::new(
                ErrorCode::NotFound,
                format!("The folder {} is gone", project.path),
            )
        })?;
        let Some(common) = common_dir(&root).await? else {
            return Err(RpcError::new(
                ErrorCode::Conflict,
                format!("{} is no longer a git repository", project.name),
            ));
        };
        let repo = self.git.repo_lock(&common);
        let _held = repo.lock().await;
        // Re-read under the lock: another command may have brought it back already.
        let id = thread.clone();
        let Some(again) = self
            .read(move |store| store.thread(&id))
            .await
            .map_err(internal)?
        else {
            return Ok(());
        };
        let Some(branch) = again.workspace.as_deref().and_then(|w| w.parked.clone()) else {
            return Ok(());
        };
        let path = workspace.path.clone();
        if !tokio::fs::try_exists(&path).await.unwrap_or(false) {
            let reference = format!("refs/heads/{branch}");
            if git(&root, ["rev-parse", "--verify", "--quiet", reference.as_str()])
                .output()
                .await
                .is_err()
            {
                return Err(RpcError::new(
                    ErrorCode::Conflict,
                    format!("This thread's worktree was cleaned up, and its branch {branch} is gone"),
                ));
            }
            git(&root, ["worktree", "prune"])
                .output()
                .await
                .map_err(git_error)?;
            git(&root, ["worktree", "add", "--", path.as_str(), branch.as_str()])
                .deadline(run::WRITE)
                .output()
                .await
                .map_err(git_error)?;
        }
        self.park(thread.clone(), None).await?;
        self.git.watch.refresh(Path::new(&path));
        Ok(())
    }

    /// Runs [`Self::cleanup_pass`] every [`EVERY`].
    pub async fn keep_cleanup(self: Arc<Self>) {
        let mut ticks = tokio::time::interval(EVERY);
        loop {
            ticks.tick().await;
            self.cleanup_pass(now()).await;
        }
    }
}
