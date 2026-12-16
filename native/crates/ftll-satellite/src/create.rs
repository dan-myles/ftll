//! New and publish (N1): a project from nothing, and a project's repository made on GitHub.
//!
//! - `project.create` makes `parent/<slug>`, runs `git init` on `main`, writes a README and makes
//!   the first commit, then adds the folder as a project. A try that died halfway (the folder
//!   made, or the repository started) is finished by the next one: a folder holding nothing but
//!   what a create writes counts as its own. Any other folder there is refused, never written
//!   into.
//! - `git.publish` holds the checkout lock while the Construct creates the repository
//!   and publishes the reviewed branch. A retry can resume a confirmed creation.

use std::path::{Path, PathBuf};

use ftll_backend::Backend;
use ftll_protocol::repo::{self, MAX_PROJECT_NAME};
use ftll_protocol::{ErrorCode, Project, ProjectId, RpcError};

use crate::git::run::{self, GitError, git};
use crate::git::{git_error, workspace::common_dir};
use crate::orchestrator::{Orchestrator, internal, not_found};

/// What a create writes, and so all a folder from an earlier try may hold.
const OURS: [&str; 2] = [".git", "README.md"];
/// The first commit's message.
const FIRST_COMMIT: &str = "Initial commit";

fn conflict(message: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::Conflict, message)
}

fn io(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

/// Whether `folder` may become the new project: missing, empty, or holding only what a create
/// writes.
async fn ours_or_free(folder: &Path) -> Result<bool, RpcError> {
    let folder = folder.to_owned();
    tokio::task::spawn_blocking(move || match std::fs::symlink_metadata(&folder) {
        Err(_) => Ok(true),
        Ok(meta) if !meta.is_dir() => Ok(false),
        Ok(_) => {
            let entries = std::fs::read_dir(&folder).map_err(io)?;
            for entry in entries {
                let name = entry.map_err(io)?.file_name();
                if !OURS.iter().any(|ours| name == *ours) {
                    return Ok(false);
                }
            }
            Ok(true)
        }
    })
    .await
    .map_err(io)?
}

impl<B: Backend> Orchestrator<B> {
    /// `project.create`.
    pub(crate) async fn project_create(
        &self,
        name: String,
        parent: Option<String>,
    ) -> Result<(Project, Option<String>), RpcError> {
        let name = name.trim().to_owned();
        if name.is_empty() || name.chars().count() > MAX_PROJECT_NAME {
            return Err(RpcError::bad_request(format!(
                "A project's name is 1 to {MAX_PROJECT_NAME} characters"
            )));
        }
        let slug = repo::project_slug(&name)
            .ok_or_else(|| RpcError::bad_request("Use letters or digits in the project's name"))?;
        let parent = match parent.map(|p| p.trim().to_owned()).filter(|p| !p.is_empty()) {
            Some(parent) if Path::new(&parent).is_absolute() => PathBuf::from(parent),
            Some(_) => return Err(RpcError::bad_request("The folder must be an absolute path")),
            None => self
                .clone_parent()
                .ok_or_else(|| RpcError::bad_request("Name a folder to make the project in"))?,
        };
        let folder = parent.join(&slug);
        // Two creates of one folder take turns; the second finds the first's work and finishes.
        let lock = self.git.repo_lock(&folder);
        let _held = lock.lock().await;
        if !ours_or_free(&folder).await? {
            return Err(conflict(format!(
                "{} is already there. Pick another name or folder",
                folder.display()
            )));
        }
        tokio::fs::create_dir_all(&folder)
            .await
            .map_err(|error| conflict(format!("Couldn't make {}: {error}", folder.display())))?;
        let folder = tokio::fs::canonicalize(&folder).await.map_err(io)?;
        if common_dir(&folder).await?.as_deref() != Some(folder.join(".git").as_path()) {
            git(&folder, ["init", "--quiet", "--initial-branch=main"])
                .deadline(run::WRITE)
                .output()
                .await
                .map_err(git_error)?;
        }
        let readme = folder.join("README.md");
        if tokio::fs::symlink_metadata(&readme).await.is_err() {
            tokio::fs::write(&readme, format!("# {name}\n"))
                .await
                .map_err(|error| conflict(format!("Couldn't write the README: {error}")))?;
        }
        let note = first_commit(&folder).await?;
        let id = self.add_cloned(&folder).await?;
        let project = self
            .read(move |store| store.project(&id))
            .await
            .map_err(internal)?
            .ok_or_else(|| not_found("the new project"))?;
        self.git.watch.refresh(&folder);
        Ok((project, note))
    }

    /// `git.publish`: the repository's web address.
    pub(crate) async fn git_publish(
        &self,
        request: ftll_protocol::RequestId,
        project: ProjectId,
        name: Option<String>,
        approved_hooks: Option<ftll_protocol::git::HookApproval>,
    ) -> crate::store::Outcome {
        let id = project.clone();
        let project = self
            .read(move |store| store.project(&id))
            .await
            .map_err(internal)?
            .ok_or_else(|| not_found(format!("project {project}")))?;
        let root = tokio::fs::canonicalize(&project.path)
            .await
            .map_err(|_| not_found(format!("The folder {} is gone", project.path)))?;
        let common = common_dir(&root)
            .await?
            .ok_or_else(|| conflict("This folder isn't a git repository yet. Initialize git first"))?;
        let name = match name.map(|n| n.trim().to_owned()).filter(|n| !n.is_empty()) {
            Some(name) => name,
            None => root
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .ok_or_else(|| RpcError::bad_request("Name the repository"))?,
        };
        let valid = name.len() <= MAX_PROJECT_NAME
            && name.split('/').count() <= 2
            && name.split('/').all(|part| {
                !part.is_empty()
                    && !part.starts_with('-')
                    && part
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
            });
        if !valid {
            return Err(RpcError::bad_request(
                "A repository name is `name` or `owner/name`: letters, digits, `.`, `_` and `-`",
            ));
        }
        let lock = self.git.repo_lock(&common);
        let _held = lock.lock().await;
        let tracked = git(
            &root,
            ["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"],
        )
        .output()
        .await
        .is_ok();
        let origin = remote_url(&root).await?;
        if tracked && origin.is_some() {
            return Err(conflict("This project is already published."));
        }
        self.publish_folder(
            request,
            &project.id,
            &root,
            &common,
            origin,
            approved_hooks.as_ref(),
        )
        .await
    }
}

/// The first commit, in the user's own name; a note instead when git has none for them.
async fn first_commit(folder: &Path) -> Result<Option<String>, RpcError> {
    if git(folder, ["rev-parse", "--verify", "--quiet", "HEAD"])
        .output()
        .await
        .is_ok()
    {
        return Ok(None);
    }
    git(folder, ["add", "README.md"])
        .deadline(run::WRITE)
        .output()
        .await
        .map_err(git_error)?;
    match git(folder, ["commit", "--quiet", "-m", FIRST_COMMIT])
        .deadline(run::WRITE)
        .output()
        .await
    {
        Ok(_) => Ok(None),
        Err(GitError::Failed { stderr, .. })
            if stderr.contains("user.email") || stderr.contains("user.name") || stderr.contains("Author identity") =>
        {
            Ok(Some(
                "Git has no name and email for you on this machine, so there's no first commit yet. Set them with git config --global user.name and user.email.".into(),
            ))
        }
        Err(error) => Err(git_error(error)),
    }
}

/// `origin`'s URL, when there is an `origin`.
async fn remote_url(root: &Path) -> Result<Option<String>, RpcError> {
    match git(root, ["remote", "get-url", "origin"]).output().await {
        Ok(url) => Ok(Some(url.trim().to_owned())),
        Err(GitError::Failed { .. }) => Ok(None),
        Err(error) => Err(git_error(error)),
    }
}
