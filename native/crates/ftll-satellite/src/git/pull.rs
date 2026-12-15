//! Pulling and starting a repository.
//!
//! - `git.pull` fast-forwards the thread's branch from its upstream, under the repository's lock,
//!   refused while an agent works in that checkout. It never merges or rebases: a branch that
//!   can't fast-forward is refused with why.
//! - `git.init` makes a project's folder a repository.
//! - With the `git.auto_pull` setting (off by default), a project's default branch is
//!   fast-forwarded when the satellite first takes its settings and before a worktree is made
//!   from it, as T3 Code does at start: only when the project's folder is on its default branch,
//!   it has an upstream, no commits of its own ahead of it, no changes to tracked files, and no
//!   agent works there.

use std::path::Path;

use ftll_backend::Backend;
use ftll_protocol::repo::Pulled;
use ftll_protocol::{ErrorCode, Project, ProjectId, RpcError, ThreadId};

use super::run::{self, git};
use super::workspace::{busy, common_dir};
use super::{conflict, git_error, parse};
use crate::orchestrator::{Orchestrator, internal, not_found};

async fn head(dir: &Path) -> Result<String, RpcError> {
    git(dir, ["rev-parse", "HEAD"])
        .output()
        .await
        .map(|s| s.trim().to_owned())
        .map_err(git_error)
}

async fn status(dir: &Path) -> Result<parse::Status, RpcError> {
    let out = git(
        dir,
        [
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=no",
        ],
    )
    .output()
    .await
    .map_err(git_error)?;
    Ok(parse::status(&out))
}

/// The remote's default branch (`origin/HEAD`), else `main` or `master` if the remote has one.
async fn default_branch(dir: &Path) -> Option<String> {
    if let Ok(name) = git(
        dir,
        ["symbolic-ref", "--quiet", "--short", "refs/remotes/origin/HEAD"],
    )
    .output()
    .await
    {
        return name.trim().strip_prefix("origin/").map(str::to_owned);
    }
    for name in ["main", "master"] {
        let full = format!("refs/remotes/origin/{name}");
        if git(dir, ["rev-parse", "--verify", "--quiet", full.as_str()])
            .output()
            .await
            .is_ok()
        {
            return Some(name.to_owned());
        }
    }
    None
}

fn pull_error(error: super::GitError) -> RpcError {
    let failed = git_error(error);
    if failed.message.contains("fast-forward") || failed.message.contains("diverg") {
        return conflict(
            "This branch and its upstream have both moved on, so it can't fast-forward. Merge or rebase it in a terminal.",
        );
    }
    failed
}

impl<B: Backend> Orchestrator<B> {
    /// `git.pull`.
    pub(crate) async fn git_pull(&self, thread: ThreadId) -> Result<Pulled, RpcError> {
        let target = self.git_target(&thread).await?;
        let repo = self.git.repo_lock(&target.common);
        let _held = repo.lock().await;
        self.git_checkout_free(&target).await?;
        let now = status(&target.dir).await?;
        let branch = now.branch.clone().ok_or_else(|| {
            conflict("This checkout is on no branch (a detached HEAD), so there is nothing to pull")
        })?;
        if now.upstream.is_none() {
            return Err(conflict(format!(
                "{branch} has no upstream to pull from. Push it first, or set one in a terminal."
            )));
        }
        let before = head(&target.dir).await?;
        let pulled = git(&target.dir, ["pull", "--ff-only", "--no-rebase", "--quiet"])
            .env("GIT_TERMINAL_PROMPT", "0")
            .deadline(super::actions::SLOW)
            .output()
            .await
            .map_err(pull_error);
        self.git.watch.refresh(&target.dir);
        pulled?;
        let after = head(&target.dir).await?;
        Ok(Pulled {
            branch,
            before,
            after,
        })
    }

    /// `git.init`.
    pub(crate) async fn git_init(&self, project: ProjectId, remote: Option<String>) -> Result<(), RpcError> {
        // Repos, not folders (G1): only a remote that names a repository.
        if let Some(url) = &remote
            && ftll_protocol::repos::RepoKey::parse(url).is_none()
        {
            return Err(RpcError::new(
                ErrorCode::BadRequest,
                format!("{url} isn't a git remote FTLL knows how to name"),
            ));
        }
        let id = project.clone();
        let project = self
            .read(move |store| store.project(&id))
            .await
            .map_err(internal)?
            .ok_or_else(|| not_found(format!("project {project}")))?;
        let root = tokio::fs::canonicalize(&project.path).await.map_err(|_| {
            RpcError::new(
                ErrorCode::NotFound,
                format!("The folder {} is gone", project.path),
            )
        })?;
        if common_dir(&root).await?.is_none() {
            git(&root, ["init", "--quiet"])
                .deadline(run::WRITE)
                .output()
                .await
                .map_err(git_error)?;
        }
        if let Some(url) = remote {
            let has = git(&root, ["config", "--get", "remote.origin.url"])
                .output()
                .await
                .is_ok();
            if !has {
                git(&root, ["remote", "add", "origin", url.as_str()])
                    .deadline(run::WRITE)
                    .output()
                    .await
                    .map_err(git_error)?;
            }
        }
        self.git.watch.refresh(&root);
        // Repos, not folders (G1): the project is a repository now; say so.
        self.reinspect(&project.id).await
    }

    // Repos, not folders (G1)
    /// Looks at `project`'s folder again and records what it is, as git goes.
    pub(crate) async fn reinspect(&self, project: &ProjectId) -> Result<(), RpcError> {
        let id = project.clone();
        let Some(before) = self
            .read(move |store| store.project(&id))
            .await
            .map_err(internal)?
        else {
            return Ok(());
        };
        let path = before.path.clone();
        let seen = tokio::task::spawn_blocking(move || crate::projects::inspect(&path))
            .await
            .unwrap_or_default();
        let mut after = before.clone();
        crate::projects::apply(&mut after, &seen, true);
        if after == before {
            return Ok(());
        }
        self.with(move |inner, live| {
            inner.commit(
                live,
                crate::store::Batch {
                    events: vec![ftll_protocol::Event::ProjectUpdated { project: after }],
                    ..Default::default()
                },
            )
        })
        .await?;
        Ok(())
    }

    /// Whether `project` keeps its default branch up to date.
    pub(crate) fn auto_pull_on(&self, project: &ProjectId) -> bool {
        self.settings
            .get()
            .get("git.auto_pull", Some(project))
            .as_bool()
            .unwrap_or(false)
    }

    /// Fast-forwards `project`'s default branch when the setting is on and nothing of the user's
    /// is in the way. `Ok(true)` when it moved; `Err` says why it didn't, for the log.
    pub(crate) async fn auto_pull(&self, project: &Project) -> Result<bool, String> {
        if !self.auto_pull_on(&project.id) {
            return Ok(false);
        }
        let root = tokio::fs::canonicalize(&project.path)
            .await
            .map_err(|e| e.to_string())?;
        let Some(common) = common_dir(&root).await.map_err(|e| e.message)? else {
            return Err("not a repository".into());
        };
        let repo = self.git.repo_lock(&common);
        let _held = repo.lock().await;
        // An agent working in the project's own folder: not under it.
        let id = project.id.clone();
        let working = self
            .read(move |store| store.threads())
            .await
            .map_err(|e| e.to_string())?
            .into_iter()
            .any(|t| t.project == id && t.workspace.is_none() && busy(t.status));
        if working {
            return Err("an agent works in its folder".into());
        }
        let now = status(&root).await.map_err(|e| e.message)?;
        let (Some(branch), Some(_)) = (&now.branch, &now.upstream) else {
            return Err("no branch with an upstream".into());
        };
        if default_branch(&root).await.as_deref() != Some(branch.as_str()) {
            return Err("not on its default branch".into());
        }
        git(&root, ["fetch", "--quiet", "--no-tags"])
            .env("GIT_TERMINAL_PROMPT", "0")
            .deadline(super::actions::SLOW)
            .output()
            .await
            .map_err(|e| git_error(e).message)?;
        let now = status(&root).await.map_err(|e| e.message)?;
        if now.ahead > 0 {
            return Err("it has commits of its own".into());
        }
        if now.behind == 0 {
            return Ok(false);
        }
        if now.tracked_changes() > 0 {
            return Err("it has uncommitted changes".into());
        }
        git(&root, ["merge", "--ff-only", "--quiet", "@{u}"])
            .deadline(run::WRITE)
            .output()
            .await
            .map_err(|e| git_error(e).message)?;
        self.git.watch.refresh(&root);
        tracing::info!(project = %project.name, %branch, "fast-forwarded the default branch");
        Ok(true)
    }

    /// Fast-forwards every project that keeps its default branch up to date, one at a time.
    pub(crate) async fn auto_pull_all(&self) {
        let projects = match self.read(|store| store.projects()).await {
            Ok(projects) => projects,
            Err(error) => {
                tracing::warn!(%error, "couldn't list projects to pull");
                return;
            }
        };
        for project in projects {
            if let Err(why) = self.auto_pull(&project).await {
                tracing::debug!(project = %project.name, %why, "didn't pull the default branch");
            }
        }
    }
}
