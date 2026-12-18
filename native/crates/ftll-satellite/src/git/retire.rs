//! Retire a whole thread root in one rename. Git's per-repository administrative
//! links are repaired and removed only after the live path is gone.
use std::path::{Path, PathBuf};

use ftll_backend::Backend;
use ftll_protocol::git::{DIRTY_WORKTREE, Workspace};
use ftll_protocol::sidebar::Shelf;
use ftll_protocol::{Project, RpcError, Thread};
use tokio::fs;

use super::group::{directories, group_home, lock_all, verify};
use super::run::{self, git};
use super::workspace::{busy, common_dir};
use super::{conflict, git_error};
use crate::orchestrator::{Orchestrator, internal};

fn io(e: impl std::fmt::Display) -> RpcError {
    conflict(format!("Could not prepare all worktrees ({e})"))
}

/// Only member worktrees and their direct ancestors are managed. Even a file at
/// the root, outside both repositories, must block automatic retirement.
pub(crate) async fn managed(ws: &Workspace) -> Result<(), RpcError> {
    let root = Path::new(&ws.path);
    let members: Vec<_> = ws.repositories.iter().map(|m| root.join(&m.folder)).collect();
    let mut todo = vec![root.to_owned()];
    while let Some(dir) = todo.pop() {
        let mut entries = fs::read_dir(&dir).await.map_err(io)?;
        while let Some(entry) = entries.next_entry().await.map_err(io)? {
            let path = entry.path();
            if !entry.file_type().await.map_err(io)?.is_dir() || !members.iter().any(|p| p.starts_with(&path))
            {
                return Err(conflict("There are files outside the thread's repositories"));
            }
            if !members.contains(&path) {
                todo.push(path);
            }
        }
    }
    Ok(())
}

async fn repair(project: &Project, path: &Path, common: &Path) -> Result<(), RpcError> {
    if fs::canonicalize(path).await.map_err(io)? != path || common_dir(path).await?.as_deref() != Some(common)
    {
        return Err(RpcError::bad_request(
            "Unexpected repository at a parked worktree",
        ));
    }
    git(
        Path::new(&project.path),
        ["worktree", "repair", "--", &path.to_string_lossy()],
    )
    .deadline(run::WRITE)
    .output()
    .await
    .map_err(git_error)?;
    verify(path, common).await
}

struct Folders {
    root: PathBuf,
    retired: PathBuf,
    opening: PathBuf,
    projects: Vec<Project>,
    commons: Vec<PathBuf>,
}

pub(crate) async fn finish_retirement(
    ws: &Workspace,
    retired: &Path,
    projects: &[Project],
    commons: &[PathBuf],
) -> Result<(), RpcError> {
    if !fs::try_exists(retired).await.map_err(io)? {
        return Ok(());
    }
    for (i, member) in ws.repositories.iter().enumerate() {
        let path = retired.join(&member.folder);
        if fs::try_exists(&path).await.map_err(io)? {
            repair(&projects[i], &path, &commons[i]).await?;
            git(
                Path::new(&projects[i].path),
                ["worktree", "remove", "--force", "--", &path.to_string_lossy()],
            )
            .deadline(run::WRITE)
            .output()
            .await
            .map_err(git_error)?;
        }
        let mut parent = path.parent();
        while let Some(dir) = parent {
            if dir == retired || fs::remove_dir(dir).await.is_err() {
                break;
            }
            parent = dir.parent();
        }
    }
    fs::remove_dir(retired).await.map_err(io)
}
impl<B: Backend> Orchestrator<B> {
    async fn group_folders(&self, thread: &Thread, ws: &Workspace) -> Result<Folders, RpcError> {
        let root = PathBuf::from(&ws.path);
        let home = group_home(&self.git).await?;
        let tag = root
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| RpcError::bad_request("Invalid group folder"))?;
        if root.parent() != Some(&home) || tag.len() != 64 || !tag.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(RpcError::bad_request(
                "This thread does not own that worktree root",
            ));
        }
        let projects = self.projects_for(&thread.project, &ws.repositories).await?;
        let mut commons = Vec::new();
        for project in &projects {
            let dir = common_dir(Path::new(&project.path))
                .await?
                .ok_or_else(|| RpcError::bad_request("Missing repository"))?;
            if commons.contains(&dir) {
                return Err(RpcError::bad_request("Two projects use the same repository"));
            }
            commons.push(dir);
        }
        Ok(Folders {
            retired: home.join(format!(".retired-{tag}")),
            opening: home.join(format!(".opening-{tag}")),
            root,
            projects,
            commons,
        })
    }

    /// With no explicit removal request, every branch has to be recoverable.
    pub(crate) async fn retire_group(
        &self,
        thread: &Thread,
        ws: &Workspace,
        explicit: Option<bool>,
    ) -> Result<bool, RpcError> {
        let _gate = self.enter_thread(&thread.id).await;
        let dirs = self.group_folders(thread, ws).await?;
        let _locks = lock_all(&self.git, dirs.commons.iter().map(PathBuf::as_path)).await;
        let id = thread.id.clone();
        let (current, shared, queued) = self
            .read(move |store| -> crate::store::Result<_> {
                let current = store.thread(&id)?;
                let shared = current
                    .as_ref()
                    .and_then(|t| t.workspace.as_ref())
                    .is_some_and(|root| {
                        // Another thread may share the root through a fork.
                        store.threads().map_or(true, |all| {
                            all.iter().any(|t| {
                                t.id != id && t.workspace.as_ref().is_some_and(|w| w.path == root.path)
                            })
                        })
                    });
                Ok((current, shared, !store.queue(&id)?.is_empty()))
            })
            .await
            .map_err(internal)?;
        let Some(current) = current else {
            return Err(conflict("The thread is gone"));
        };
        if current.workspace != thread.workspace
            || shared
            || busy(current.status)
            || queued
            || !self.terminals.list(&thread.id).is_empty()
        {
            return Err(conflict("A thread or terminal is still using these worktrees"));
        }
        if explicit.is_none() {
            self.transfer.refuse(&thread.id)?;
            if current.sidebar.shelf != Shelf::Archived
                || current.sidebar.placed_at != thread.sidebar.placed_at
            {
                return Ok(false);
            }
        }
        if !fs::try_exists(&dirs.root).await.map_err(io)? {
            finish_retirement(ws, &dirs.retired, &dirs.projects, &dirs.commons).await?;
            return Ok(false);
        }
        let mut active = ws.clone();
        active.parked = None;
        let set = self.group_targets(&thread.id, &thread.project, &active).await?;
        managed(ws).await?;
        if explicit == Some(true) {
            self.transfer.check_release(&thread.id, &set).await?;
        }
        let mut branches = Vec::new();
        for target in &set.members {
            if explicit != Some(true) {
                let dirty = git(
                    &target.dir,
                    [
                        "status",
                        "--porcelain",
                        "-z",
                        "--ignored",
                        "--untracked-files=normal",
                    ],
                )
                .output()
                .await
                .map_err(git_error)?;
                if !dirty.is_empty() {
                    if ws.parked.is_some() {
                        self.park(thread.id.clone(), None).await?;
                    }
                    return Err(conflict(DIRTY_WORKTREE));
                }
            }
            if explicit.is_none() {
                let Some(branch) = super::cleanup::removable(&target.dir).await? else {
                    if ws.parked.is_some() {
                        self.park(thread.id.clone(), None).await?;
                    }
                    return Ok(false);
                };
                branches.push(branch);
            }
        }
        if explicit.is_none() {
            self.park(
                thread.id.clone(),
                Some(serde_json::to_string(&branches).map_err(io)?),
            )
            .await?;
            #[cfg(feature = "test-seams")]
            if self.git.halt_after_park.load(std::sync::atomic::Ordering::SeqCst) {
                return Ok(false);
            }
        }
        if let Err(e) = fs::rename(&dirs.root, &dirs.retired).await {
            if explicit.is_none() {
                self.park(thread.id.clone(), None).await?;
            }
            return Err(io(e));
        }
        finish_retirement(ws, &dirs.retired, &dirs.projects, &dirs.commons).await?;
        Ok(true)
    }

    pub(crate) async fn reopen_group(&self, thread: &Thread, ws: &Workspace) -> Result<(), RpcError> {
        let _gate = self.enter_thread(&thread.id).await;
        let dirs = self.group_folders(thread, ws).await?;
        let _locks = lock_all(&self.git, dirs.commons.iter().map(PathBuf::as_path)).await;
        let id = thread.id.clone();
        let current = self
            .read(move |store| store.thread(&id))
            .await
            .map_err(internal)?;
        if current
            .as_ref()
            .and_then(|t| t.workspace.as_deref())
            .is_some_and(|w| w.path == ws.path && w.parked.is_none())
        {
            return Ok(());
        }
        if current.as_ref().and_then(|t| t.workspace.as_deref()) != Some(ws) {
            return Err(conflict("This thread's worktrees changed. Try again."));
        }
        let branches: Vec<String> =
            serde_json::from_str(ws.parked.as_deref().unwrap_or_default()).map_err(io)?;
        if branches.len() != ws.repositories.len() {
            return Err(RpcError::bad_request("Incomplete branch set"));
        }
        finish_retirement(ws, &dirs.retired, &dirs.projects, &dirs.commons).await?;
        if !fs::try_exists(&dirs.root).await.map_err(io)? {
            for (project, branch) in dirs.projects.iter().zip(&branches) {
                let dir = Path::new(&project.path);
                super::workspace::check_branch(dir, branch).await?;
                git(
                    dir,
                    [
                        "rev-parse",
                        "--verify",
                        &format!("refs/heads/{branch}^{{commit}}"),
                    ],
                )
                .output()
                .await
                .map_err(git_error)?;
            }
            for (i, member) in ws.repositories.iter().enumerate() {
                let path = dirs.opening.join(&member.folder);
                let home = dirs
                    .root
                    .parent()
                    .ok_or_else(|| RpcError::bad_request("Missing worktree root"))?;
                directories(home, path.parent().unwrap().strip_prefix(home).map_err(io)?).await?;
                if !fs::try_exists(&path).await.map_err(io)? {
                    git(
                        Path::new(&dirs.projects[i].path),
                        [
                            "-c",
                            "core.hooksPath=/dev/null",
                            "worktree",
                            "add",
                            "--",
                            &path.to_string_lossy(),
                            &branches[i],
                        ],
                    )
                    .deadline(run::WRITE)
                    .output()
                    .await
                    .map_err(git_error)?;
                }
                verify(&path, &dirs.commons[i]).await?;
            }
            fs::rename(&dirs.opening, &dirs.root).await.map_err(io)?;
        }
        for (i, member) in ws.repositories.iter().enumerate() {
            let path = dirs.root.join(&member.folder);
            repair(&dirs.projects[i], &path, &dirs.commons[i]).await?;
            self.git.watch.refresh(&path);
        }
        self.park(thread.id.clone(), None).await
    }
}
