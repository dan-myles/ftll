//! New and publish (N1): a project from nothing, and a project's repository made on GitHub.
//!
//! - `project.create` makes `parent/<slug>`, runs `git init` on `main`, writes a README and makes
//!   the first commit, then adds the folder as a project. A try that died halfway (the folder
//!   made, or the repository started) is finished by the next one: a folder holding nothing but
//!   what a create writes counts as its own. Any other folder there is refused, never written
//!   into.
//! - `git.publish` asks the machine's forge (`gh`) for a new repository with the folder as its
//!   source and `origin` as its remote, then pushes the branch with git. A publish that made the
//!   repository but died before the push is finished by the next one: `origin` is there and the
//!   branch tracks nothing yet, so it pushes. A branch that already tracks a remote is published.
//!   Both run under the repository's lock, so two publishes can't make two repositories.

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
        project: ProjectId,
        name: Option<String>,
        private: bool,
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
            return Err(conflict(format!(
                "This project is already published at {}",
                origin.unwrap_or_default()
            )));
        }
        // Ask before creating anything on the forge. A resumed publish checks again.
        let has_commits = git(&root, ["rev-parse", "--verify", "--quiet", "HEAD"])
            .output()
            .await
            .is_ok();
        if has_commits {
            let plan = publish_hooks(&root, &project.id).await?;
            if let Some(hooks) = plan.request(self, approved_hooks.as_ref()).await? {
                return Ok(ftll_protocol::Reply::PushHooks { hooks });
            }
        }
        let forge = self.git.forge();
        let url = match &origin {
            // An earlier publish made it and died before the push.
            Some(url) => web_url(url),
            None => forge
                .publish(&root, &name, private)
                .await
                .map_err(crate::git::pr::forge_error)?,
        };
        if has_commits {
            let plan = publish_hooks(&root, &project.id).await?;
            if plan.request(self, approved_hooks.as_ref()).await?.is_some() {
                return Err(conflict(
                    "Push hooks changed. Review them before publishing again.",
                ));
            }
            plan.run(
                &root,
                vec!["push", "--quiet", "--set-upstream", "origin", "HEAD"],
                approved_hooks.as_ref(),
            )
            .await?;
        }
        self.git.watch.refresh(&root);
        Ok(ftll_protocol::Reply::Repo(repo::Reply::Published { url }))
    }
}

async fn publish_hooks(root: &Path, project: &ProjectId) -> Result<crate::git::hooks::Plan, RpcError> {
    let branch = git(root, ["symbolic-ref", "--short", "HEAD"])
        .output()
        .await
        .map_err(git_error)?;
    crate::git::hooks::inspect(root, project, None, format!("origin/{}", branch.trim_end())).await
}

impl<B: Backend> Orchestrator<B> {
    /// `git.publish_owners`: the sign-in and its organizations, or why there are none.
    pub(crate) async fn publish_owners(&self) -> repo::Reply {
        use ftll_protocol::git::Forge as State;
        let forge = self.git.forge();
        let (login, why) = match forge.status().await {
            State::Ready { login } => (login, None),
            State::Missing => (
                None,
                Some(
                    "Publishing needs the GitHub CLI. Install gh on this machine, then run gh auth login."
                        .to_owned(),
                ),
            ),
            State::CommanderSignedOut => (None, State::CommanderSignedOut.why().map(str::to_owned)),
            State::SignedOut | State::Unknown | State::GlabMissing | State::GlabSignedOut => (
                None,
                Some("Publishing needs GitHub sign-in. Run gh auth login on this machine.".to_owned()),
            ),
        };
        // The organizations are a choice beside the login; without them it still publishes.
        let orgs = match &why {
            None => forge.orgs(repo::MAX_OWNERS).await.unwrap_or_default(),
            Some(_) => Vec::new(),
        };
        repo::Reply::PublishOwners { login, orgs, why }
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

/// A remote's web address: `git@github.com:o/r.git` and `https://github.com/o/r.git` are
/// `https://github.com/o/r`.
fn web_url(remote: &str) -> String {
    let remote = remote.trim().trim_end_matches(".git");
    match remote.strip_prefix("git@").and_then(|r| r.split_once(':')) {
        Some((host, path)) => format!("https://{host}/{path}"),
        None => remote.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remotes_read_as_web_addresses() {
        assert_eq!(web_url("git@github.com:o/app.git"), "https://github.com/o/app");
        assert_eq!(
            web_url("https://github.com/o/app.git\n"),
            "https://github.com/o/app"
        );
    }
}
