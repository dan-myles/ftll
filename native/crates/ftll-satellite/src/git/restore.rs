//! Putting a thread's files back as they were before one of its turns, from its checkpoints.
//!
//! - **The plan** (`git.restore_plan`) captures the files now (a tree, as a checkpoint does) and
//!   compares it with the checkpoint before the turn: every file that differs is listed, with
//!   what the restore does to it. A file that differs between the thread's last checkpoint and
//!   now holds work no turn made (the user's, since the last turn ended) and is marked `yours`,
//!   listed first, and counted, so the confirmation says it plainly.
//! - **The restore** (`git.restore`) names the plan's `now`. Under the repository's lock, with no
//!   agent working in that checkout, the files are captured again: if they changed since the
//!   plan, it is refused. Otherwise the files as they are now are kept under
//!   `refs/ftll/restores/<thread>/<n>` and recorded (`git_restores`, keyed by request) before
//!   any file changes, then each differing file is put back (`git restore --source --worktree`,
//!   never the index or HEAD) or removed, and the transcript gets a notice naming the ref. A
//!   restore cut short by a crash is finished by sending the same request again.
//! - **Undo** (`git.restore_undo`) names that ref: the files go back to the versions it saved,
//!   leaving later edits outside the restored paths alone. Replaced versions are saved, so the
//!   undo can be undone in turn. A restore is undone once.

use std::path::{Component, Path};

use ftll_backend::Backend;
use ftll_protocol::git::FileChange;
use ftll_protocol::repo::{MAX_RESTORE_FILES, RESTORE_REFS, RestoreFile, RestorePlan, Restored};
use ftll_protocol::{
    ErrorCode, Event, ItemStatus, RequestId, RpcError, RunId, ThreadId, TurnItem, TurnItemBody,
};
use rusqlite::{OptionalExtension, params};

use super::checkpoint::{capture, checkpoints};
use super::group::Set;
use super::run::{self, git};
use super::workspace::Target;
use super::{conflict, git_error};
use crate::orchestrator::{Orchestrator, internal};
use crate::store::{Batch, now};

/// Paths one `git restore` names at most.
const CHUNK: usize = 200;

/// What differs from `from` to `to`, as git names it: `A` (only in `to`), `D` (only in `from`),
/// `M`.
async fn changes(dir: &Path, from: &str, to: &str) -> Result<Vec<(char, String)>, RpcError> {
    let out = git(
        dir,
        ["diff", "--name-status", "--no-renames", "-z", from, to, "--"],
    )
    .deadline(run::WRITE)
    .output()
    .await
    .map_err(git_error)?;
    let mut parts = out.split('\0');
    let mut found = Vec::new();
    while let Some(status) = parts.next() {
        let Some(letter) = status.chars().next() else {
            continue;
        };
        let Some(path) = parts.next() else { break };
        found.push((letter, path.to_owned()));
    }
    Ok(found)
}

/// A path from git, under `dir`: relative, with no `..` and no root.
fn confined(dir: &Path, path: &str) -> Option<std::path::PathBuf> {
    let rel = Path::new(path);
    rel.components()
        .all(|c| matches!(c, Component::Normal(_)))
        .then(|| dir.join(rel))
}

/// Where a restore puts the files.
enum Goal {
    /// Before a turn, if the files are still as the plan (`expect`) saw them.
    Before {
        expect: String,
        paths: Option<Vec<String>>,
    },
    /// Back to what an earlier restore saved under `kept`.
    Undo { kept: String },
}

struct Turns {
    /// The checkpoint before the turn: what the files go back to.
    to: String,
    /// The thread's newest checkpoint: the end of its last turn.
    last: String,
    later: u32,
}

impl<B: Backend> Orchestrator<B> {
    async fn restore_turns(&self, target: &Target, run: &RunId) -> Result<Turns, RpcError> {
        let thread = target.thread.clone();
        let rows = self
            .read(move |store| checkpoints(store, &thread))
            .await
            .map_err(internal)?;
        let at = rows
            .iter()
            .position(|c| c.run.as_ref() == Some(run))
            .ok_or_else(|| {
                RpcError::new(
                    ErrorCode::NotFound,
                    "FTLL has no checkpoint for this turn yet. Wait for it to end.",
                )
            })?;
        let to = at.checked_sub(1).map(|i| rows[i].tree.clone()).ok_or_else(|| {
            RpcError::new(
                ErrorCode::NotFound,
                "FTLL has no checkpoint from before this turn",
            )
        })?;
        let later = rows[at + 1..].iter().filter(|c| c.run.is_some()).count() as u32;
        let last = rows.last().map(|c| c.tree.clone()).unwrap_or_default();
        Ok(Turns { to, last, later })
    }

    async fn plan(&self, set: &Set, run: &RunId) -> Result<(RestorePlan, String), RpcError> {
        let turns = self.restore_turns(&set.members[0], run).await?;
        let now = set.capture().await?;
        let (before, last, current) = (
            set.decode(&turns.to)?,
            set.decode(&turns.last)?,
            set.decode(&now)?,
        );
        let mut files = Vec::new();
        for (i, target) in set.members.iter().enumerate() {
            let theirs: std::collections::HashSet<_> = changes(&target.dir, &last[i], &current[i])
                .await?
                .into_iter()
                .map(|(_, p)| p)
                .collect();
            let folder = set.folder(target);
            for (letter, path) in changes(&target.dir, &current[i], &before[i]).await? {
                files.push(RestoreFile {
                    yours: theirs.contains(&path),
                    change: match letter {
                        'A' => FileChange::Added,
                        'D' => FileChange::Deleted,
                        'T' => FileChange::Mode,
                        _ => FileChange::Modified,
                    },
                    path: if folder.is_empty() {
                        path
                    } else {
                        format!("{folder}/{path}")
                    },
                });
            }
        }
        files.sort_by(|a, b| (!a.yours, &a.path).cmp(&(!b.yours, &b.path)));
        let yours = files.iter().filter(|f| f.yours).count() as u32;
        let more = files.len().saturating_sub(MAX_RESTORE_FILES) as u32;
        files.truncate(MAX_RESTORE_FILES);
        let plan = RestorePlan {
            run: run.clone(),
            now,
            files,
            more,
            yours,
            later_turns: turns.later,
        };
        Ok((plan, turns.to))
    }

    /// `git.restore_plan`.
    pub(crate) async fn restore_plan(&self, thread: ThreadId, run: RunId) -> Result<RestorePlan, RpcError> {
        let set = self.git_set(&thread).await?;
        let _held = set.lock(&self.git).await;
        Ok(self.plan(&set, &run).await?.0)
    }

    /// `git.restore`.
    pub(crate) async fn restore(
        &self,
        request: &RequestId,
        thread: ThreadId,
        run: RunId,
        expect: String,
        paths: Option<Vec<String>>,
    ) -> Result<Restored, RpcError> {
        self.restore_to(request, thread, run, Goal::Before { expect, paths })
            .await
    }

    /// `git.restore_undo`.
    pub(crate) async fn restore_undo(
        &self,
        request: &RequestId,
        thread: ThreadId,
        kept: String,
    ) -> Result<Restored, RpcError> {
        let (id, wanted) = (thread.clone(), kept.clone());
        let run = self
            .read(move |store| {
                store
                    .conn()
                    .query_row(
                        "SELECT run FROM git_restores WHERE thread = ?1 AND kept = ?2 AND done = 1",
                        [id.as_str(), wanted.as_str()],
                        |row| row.get::<_, String>(0),
                    )
                    .optional()
            })
            .await
            .map_err(failed)?
            .ok_or_else(|| {
                RpcError::new(ErrorCode::NotFound, "No restore of this thread saved those files")
            })?;
        self.restore_to(request, thread, RunId(run), Goal::Undo { kept })
            .await
    }

    /// Puts the thread's files where `goal` says, saving the versions it replaces first; see the
    /// module docs.
    async fn restore_to(
        &self,
        request: &RequestId,
        thread: ThreadId,
        run: RunId,
        goal: Goal,
    ) -> Result<Restored, RpcError> {
        let _gate = self.enter_thread(&thread).await;
        self.transfer.refuse(&thread)?;
        let set = self.git_set(&thread).await?;
        let _held = set.lock(&self.git).await;
        self.git_checkout_free(&set.members[0]).await?;
        let key = request.as_str().to_owned();
        let begun = self
            .read(move |store| {
                store
                    .conn()
                    .query_row(
                        "SELECT kept, now, tree FROM git_restores WHERE request = ?1",
                        [key],
                        |row| {
                            Ok((
                                row.get::<_, String>(0)?,
                                row.get::<_, String>(1)?,
                                row.get::<_, String>(2)?,
                            ))
                        },
                    )
                    .optional()
            })
            .await
            .map_err(failed)?;
        let undoes = match &goal {
            Goal::Undo { kept } => Some(kept.clone()),
            Goal::Before { .. } => None,
        };
        let (kept, now, to) = match begun {
            // Cut short: finish what it began.
            Some(begun) => begun,
            None => {
                let (now, to) = match &goal {
                    Goal::Before { expect, paths } => {
                        let (plan, to) = self.plan(&set, &run).await?;
                        if &plan.now != expect {
                            return Err(conflict(
                                "The files changed since you reviewed this restore. Review it again.",
                            ));
                        }
                        let to = match paths {
                            Some(paths) => super::selection::restore(&set, &plan, &to, paths).await?,
                            None => to,
                        };
                        (plan.now, to)
                    }
                    Goal::Undo { kept } => {
                        let wanted = kept.clone();
                        let (undone, applied): (i64, String) = self
                            .read(move |store| {
                                store.conn().query_row(
                                    "SELECT undone, tree FROM git_restores WHERE kept = ?1",
                                    [wanted],
                                    |row| Ok((row.get(0)?, row.get(1)?)),
                                )
                            })
                            .await
                            .map_err(failed)?;
                        if undone == 1 {
                            return Err(conflict("This restore was already undone"));
                        }
                        let mut trees = Vec::new();
                        for target in &set.members {
                            let tree = git(&target.dir, ["rev-parse", "--verify", "--quiet", kept.as_str()])
                                .output()
                                .await
                                .map_err(|_| {
                                    RpcError::new(
                                        ErrorCode::NotFound,
                                        format!("{kept} is gone from a repository"),
                                    )
                                })?;
                            trees.push(tree.trim().to_owned());
                        }
                        let now = set.capture().await?;
                        if now != applied {
                            let current = set.decode(&now)?;
                            let after = set.decode(&applied)?;
                            for (i, target) in set.members.iter().enumerate() {
                                let dir = &target.dir;
                                let files = changes(dir, &after[i], &trees[i]).await?;
                                let paths: Vec<_> = files.iter().map(|(_, p)| p.as_str()).collect();
                                trees[i] = if paths.is_empty() {
                                    current[i].clone()
                                } else {
                                    super::selection::selected_tree(dir, &current[i], &trees[i], &paths)
                                        .await?
                                };
                            }
                        }
                        (now, set.encode(&trees)?)
                    }
                };
                let thread_id = thread.clone();
                let n: i64 = self
                    .read(move |store| {
                        store.conn().query_row(
                            "SELECT COUNT(*) FROM git_restores WHERE thread = ?1",
                            [thread_id.as_str()],
                            |row| row.get::<_, i64>(0),
                        )
                    })
                    .await
                    .map_err(failed)?
                    + 1;
                let kept = format!("{RESTORE_REFS}{}/{n}", ref_safe(thread.as_str()));
                // The versions replaced are saved before any file changes.
                set.pin(&kept, &now).await?;
                // A selective restore can create a tree that no checkpoint holds.
                // Undo needs both sides of the change, even after Git collects loose objects.
                set.pin(&format!("{kept}-applied"), &to).await?;
                let row = (
                    request.as_str().to_owned(),
                    thread.clone(),
                    run.clone(),
                    kept.clone(),
                    now.clone(),
                    to.clone(),
                    undoes.clone(),
                );
                self.with(move |inner, _| {
                    let (request, thread, run, kept, now, to, undoes) = row;
                    inner.store.conn().execute(
                        "INSERT INTO git_restores (request, thread, run, kept, now, tree, files, done, undoes, at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, 0, ?7, ?8)",
                        params![
                            request,
                            thread.as_str(),
                            run.as_str(),
                            kept,
                            now,
                            to,
                            undoes,
                            crate::store::now()
                        ],
                    )
                })
                .await
                .map_err(failed)?;
                (kept, now, to)
            }
        };
        let files = if set.members.len() == 1 {
            self.put_back(&set.members[0], &now, &to).await?
        } else {
            let files = self.exchange_group(&set, &now, &to).await?;
            #[cfg(feature = "test-seams")]
            if self
                .git
                .halt_after_exchange
                .swap(false, std::sync::atomic::Ordering::SeqCst)
            {
                return Err(RpcError::new(ErrorCode::Internal, "Interrupted after exchange"));
            }
            files
        };
        set.refresh(&self.git);
        let (key, thread_id, kept2) = (request.as_str().to_owned(), thread.clone(), kept.clone());
        self.with(move |inner, live| {
            let conn = inner.store.conn();
            let done: i64 = conn
                .query_row("SELECT done FROM git_restores WHERE request = ?1", [&key], |row| row.get(0))
                .map_err(failed)?;
            if done == 1 {
                return Ok(());
            }
            conn.execute(
                "UPDATE git_restores SET done = 1, files = ?2 WHERE request = ?1",
                params![key, files as i64],
            )
            .map_err(failed)?;
            if let Some(undone) = &undoes {
                conn.execute("UPDATE git_restores SET undone = 1 WHERE kept = ?1", [undone])
                    .map_err(failed)?;
            }
            let n = |count: usize| format!("{count} {}", if count == 1 { "file" } else { "files" });
            let message = match &undoes {
                None => format!(
                    "Restored {} to before that turn. Your versions from before the restore are saved at {kept2}; Undo restore puts them back.",
                    n(files)
                ),
                Some(_) => format!(
                    "Undid the restore: {} back as they were. The restored versions are saved at {kept2}; Undo restore puts them back.",
                    n(files)
                ),
            };
            let at = now_ms();
            let notice = TurnItem {
                id: crate::threads::new_item_id(),
                thread: thread_id.clone(),
                run: None,
                ordinal: inner.next_ordinal(&thread_id)?,
                status: ItemStatus::Completed,
                body: TurnItemBody::SystemNotice { message },
                parent: None,
                started_at: Some(at),
                ended_at: Some(at),
            };
            inner.commit(
                live,
                Batch {
                    events: vec![Event::ItemUpserted { item: notice }],
                    ..Batch::default()
                },
            )?;
            Ok::<(), RpcError>(())
        })
        .await?;
        Ok(Restored {
            files: files as u32,
            kept,
        })
    }

    /// Only the root exchange publishes changes. A retry after the exchange
    /// sees the target trees and completes the journal without swapping again.
    async fn exchange_group(&self, set: &Set, from: &str, to: &str) -> Result<usize, RpcError> {
        let before = set.decode(from)?;
        let after = set.decode(to)?;
        let current = set.capture().await?;
        if current == to {
            let mut count = 0;
            for (i, target) in set.members.iter().enumerate() {
                count += changes(&target.dir, &before[i], &after[i]).await?.len();
            }
            return Ok(count);
        }
        if current != from {
            return Err(conflict("Files changed while restoring. Review them again."));
        }
        let root = set.root.clone();
        let pending = tokio::task::spawn_blocking(move || stage(&root))
            .await
            .map_err(failed)??;
        let mut count = 0;
        let result = async {
            for (i, target) in set.members.iter().enumerate() {
                let scratch = Target {
                    dir: pending.path().join(set.folder(target)),
                    ..target.clone()
                };
                // A worktree configured with relative links, or replaced since
                // planning, must still resolve to precisely the same repository.
                if super::workspace::common_dir(&scratch.dir).await?.as_ref() != Some(&target.common)
                    || capture(&scratch.dir).await? != before[i]
                {
                    return Err(conflict("A worktree changed during restore preparation"));
                }
                count += self.put_back(&scratch, &before[i], &after[i]).await?;
                if capture(&scratch.dir).await? != after[i] {
                    return Err(conflict("Could not prepare every file for restore"));
                }
            }
            if set.capture().await? != from {
                return Err(conflict("Files changed while restoring. Review them again."));
            }
            Ok(())
        }
        .await;
        let root = set.root.clone();
        tokio::task::spawn_blocking(move || {
            result?;
            exchange(&root, pending.path())?;
            // The temporary directory now owns only the pre-restore copy.
            drop(pending);
            Ok(count)
        })
        .await
        .map_err(failed)?
    }

    /// Makes the files in `target` what `to` holds, where they differ from `from`.
    async fn put_back(&self, target: &Target, from: &str, to: &str) -> Result<usize, RpcError> {
        let found = changes(&target.dir, from, to).await?;
        let (gone, back): (Vec<_>, Vec<_>) = found.into_iter().partition(|(letter, _)| *letter == 'D');
        for chunk in back.chunks(CHUNK) {
            let source = format!("--source={to}");
            let mut args = vec!["restore".to_owned(), source, "--worktree".into(), "--".into()];
            args.extend(chunk.iter().map(|(_, path)| path.clone()));
            git(&target.dir, args)
                .env("GIT_LITERAL_PATHSPECS", "1")
                .deadline(run::WRITE)
                .output()
                .await
                .map_err(git_error)?;
        }
        let dir = target.dir.clone();
        let paths: Vec<String> = gone.iter().map(|(_, p)| p.clone()).collect();
        tokio::task::spawn_blocking(move || {
            for path in paths {
                let Some(file) = confined(&dir, &path) else {
                    continue;
                };
                // The file itself, never what a symlink there points at.
                if file.symlink_metadata().is_ok_and(|m| !m.is_dir()) {
                    let _ = std::fs::remove_file(&file);
                }
                // Folders it leaves empty go too, up to the workspace.
                let mut parent = file.parent();
                while let Some(folder) = parent {
                    if folder == dir || std::fs::remove_dir(folder).is_err() {
                        break;
                    }
                    parent = folder.parent();
                }
            }
        })
        .await
        .map_err(failed)?;
        Ok(back.len() + gone.len())
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn stage(root: &Path) -> Result<tempfile::TempDir, RpcError> {
    use cap_std::fs::Dir;
    fn copy(src: &Dir, dest: &Dir, depth: usize) -> std::io::Result<()> {
        if depth > 256 {
            return Err(std::io::Error::other("Workspace nesting exceeds 256 folders"));
        }
        for entry in src.entries()? {
            let item = entry?;
            let name = item.file_name();
            let kind = item.file_type()?;
            if kind.is_symlink() {
                dest.symlink_contents(src.read_link_contents(&name)?, &name)?;
            } else if kind.is_dir() {
                dest.create_dir(&name)?;
                copy(&src.open_dir(&name)?, &dest.open_dir(&name)?, depth + 1)?;
                dest.set_permissions(&name, src.symlink_metadata(&name)?.permissions())?;
            } else if kind.is_file() {
                src.copy(&name, dest, &name)?;
            } else {
                return Err(std::io::Error::other(
                    "Close sockets or special files in the workspace before restoring",
                ));
            }
        }
        Ok(())
    }
    let pending = tempfile::Builder::new()
        .prefix(".restore-")
        .tempdir_in(root.parent().ok_or_else(|| conflict("No worktree parent"))?)
        .map_err(failed)?;
    let open = |p: &Path| Dir::open_ambient_dir(p, cap_std::ambient_authority()).map_err(failed);
    copy(&open(root)?, &open(pending.path())?, 0).map_err(failed)?;
    Ok(pending)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn exchange(root: &Path, pending: &Path) -> Result<(), RpcError> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    renameat_with(CWD, pending, CWD, root, RenameFlags::EXCHANGE).map_err(|e| {
        conflict(format!(
            "Could not exchange the worktree folders atomically ({e})"
        ))
    })
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn stage(_: &Path) -> Result<tempfile::TempDir, RpcError> {
    Err(RpcError::new(
        ErrorCode::Unsupported,
        "Atomic directory exchange is unavailable on this machine",
    ))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn exchange(_: &Path, _: &Path) -> Result<(), RpcError> {
    unreachable!("staging already refused")
}

fn now_ms() -> ftll_protocol::Millis {
    now()
}

fn ref_safe(id: &str) -> String {
    id.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn failed(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_relative_paths_stay_under_the_workspace() {
        let dir = Path::new("/w");
        assert_eq!(confined(dir, "src/a.rs"), Some("/w/src/a.rs".into()));
        assert_eq!(confined(dir, "../etc/passwd"), None);
        assert_eq!(confined(dir, "/etc/passwd"), None);
        assert_eq!(confined(dir, "a/./b"), Some("/w/a/b".into()));
    }
}
