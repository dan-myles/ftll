//! FTLL clones and existing GitHub folders push through the Construct.
//! Keep the repository lock from hook review through the tracking update.
//! Worktrees share their repository's common git directory.

use ftll_backend::Backend;
use ftll_link::{Link, LinkError};
use ftll_protocol::git::{GitActionDone, GitStatus, HookApproval};
use ftll_protocol::machine::Uplink;
use ftll_protocol::repos::{Publish, RepoKey, branch_ok};
use ftll_protocol::{ErrorCode, Reply, RequestId, RpcError};

use super::{Target, actions::SLOW, conflict, forge::Detail, git_error, hooks::Plan, run::git};
use crate::orchestrator::{Orchestrator, internal};

pub(super) struct Managed {
    request: RequestId,
    link: Link,
    origin: String,
}

impl super::Git {
    pub(crate) async fn managed_link(&self, common: &std::path::Path) -> Result<Option<Link>, RpcError> {
        let Some((root, _)) = super::lock(&self.managed).clone() else {
            return Ok(None);
        };
        let root = match tokio::fs::canonicalize(&root).await {
            Ok(root) => root,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(conflict(e.to_string())),
        };
        if !common.starts_with(root) {
            return Ok(None);
        }
        self.construct_link().map(Some)
    }

    pub(super) fn construct_link(&self) -> Result<Link, RpcError> {
        super::lock(&self.managed)
            .as_ref()
            .and_then(|(_, slot)| slot.watch().borrow().clone().map(|(_, link)| link))
            .filter(|link| !link.is_closed())
            .ok_or_else(|| {
                RpcError::new(
                    ErrorCode::Unreachable,
                    "Connect to the construct to sync this repository",
                )
            })
    }
}

impl<B: Backend> Orchestrator<B> {
    pub(super) async fn managed_push(
        &self,
        target: &Target,
        request: RequestId,
        pr: bool,
    ) -> Result<Option<Managed>, RpcError> {
        let Some(link) = self.git.upstream_link(&target.dir, &target.common).await? else {
            return Ok(None);
        };
        let project = target.project.clone();
        let origin = self
            .read(move |store| store.project(&project))
            .await
            .map_err(internal)?
            .and_then(|project| project.remote)
            .ok_or_else(|| conflict("This checkout has no recorded origin"))?;
        if pr && RepoKey::parse(&origin).is_none_or(|key| key.parts().0 != "github.com") {
            return Err(RpcError::new(
                ErrorCode::Unsupported,
                "The construct opens pull requests on GitHub",
            ));
        }
        let managed = Managed {
            request,
            link,
            origin,
        };
        if pr && let Some(why) = managed.forge().await?.why() {
            return Err(RpcError::new(ErrorCode::Unsupported, why));
        }
        Ok(Some(managed))
    }
}

impl Managed {
    pub(super) async fn forge(&self) -> Result<ftll_protocol::git::Forge, RpcError> {
        if RepoKey::parse(&self.origin).is_none_or(|key| key.parts().0 != "github.com") {
            return Ok(ftll_protocol::git::Forge::Unknown);
        }
        match self.link.request::<_, Reply>(&Uplink::RepoForge).await {
            Ok(Reply::Forge { forge }) => Ok(forge),
            Err(LinkError::Remote(error)) => Err(error),
            _ => Err(conflict("The construct didn't report its GitHub sign-in")),
        }
    }

    pub(super) async fn check(&self, target: &Target, status: &GitStatus) -> Result<(), RpcError> {
        status
            .branch
            .as_deref()
            .filter(|b| branch_ok(b))
            .ok_or_else(|| conflict("Check out a branch before pushing"))?;
        let url = git(&target.dir, ["config", "--get", "remote.origin.url"])
            .output()
            .await
            .map_err(git_error)?;
        let pushes = git(&target.dir, ["remote", "get-url", "--push", "--all", "origin"])
            .output()
            .await
            .map_err(git_error)?;
        let same = |url: &str| {
            url == self.origin
                || RepoKey::remote(url).is_some_and(|key| Some(key) == RepoKey::remote(&self.origin))
        };
        if pushes.lines().count() != 1
            || !same(pushes.trim())
            || url.trim() != self.origin
            || status.remote.as_deref() != Some("origin")
            || status
                .upstream
                .as_ref()
                .is_some_and(|up| up.strip_prefix("origin/").is_none_or(|name| !branch_ok(name)))
        {
            return Err(conflict("The construct can only push to the recorded origin"));
        }
        Ok(())
    }

    async fn publish(
        &self,
        target: &Target,
        source: &str,
        branch: &str,
        commit: &str,
        base: Option<String>,
    ) -> Result<GitActionDone, RpcError> {
        let step = Uplink::Publish(Publish {
            request: self.request.clone(),
            thread: target.thread.clone(),
            branch: branch.to_owned(),
            source: source.to_owned(),
            commit: commit.to_owned(),
            base,
        });
        match self.link.request_within::<_, Reply>(&step, SLOW).await {
            Ok(Reply::GitActionDone { done }) => Ok(done),
            Err(LinkError::Remote(error)) => Err(error),
            Err(error) => Err(RpcError::new(
                ErrorCode::Unreachable,
                format!("The construct didn't confirm the git action: {error}"),
            )),
            _ => Err(conflict("The construct didn't confirm the git action")),
        }
    }

    pub(super) async fn push(
        &self,
        target: &Target,
        status: &GitStatus,
        plan: Plan,
        approved: Option<&HookApproval>,
        done: &mut GitActionDone,
        pinned: Option<&str>,
    ) -> Result<(), RpcError> {
        self.check(target, status).await?;
        let source = status
            .branch
            .as_deref()
            .ok_or_else(|| conflict("Check out a branch before pushing"))?;
        let branch = status
            .upstream
            .as_deref()
            .and_then(|s| s.strip_prefix("origin/"))
            .unwrap_or(source);
        let head = head(target).await?;
        if pinned.is_some_and(|expected| expected != head) {
            return Err(conflict("The branch changed. Review the push again."));
        }
        let tracking = format!("refs/remotes/origin/{branch}");
        let previous = git(&target.dir, ["rev-parse", "--verify", "--quiet", &tracking])
            .output()
            .await
            .ok();
        dry_run(
            &target.dir,
            &target.common,
            branch,
            previous.as_deref(),
            &plan,
            approved,
            false,
        )
        .await?;
        self.check(target, status).await?;
        done.pushed = self.publish(target, source, branch, &head, None).await?.pushed;
        let tracking_error = |e: RpcError| {
            conflict(format!(
                "Could not update local tracking for {branch}: {}",
                e.message
            ))
        };
        let old = previous.as_deref().map(str::trim).unwrap_or_default();
        plan.run(&target.dir, vec!["update-ref", &tracking, &head, old], approved)
            .await
            .map_err(tracking_error)?;
        if status.upstream.is_none() {
            git(
                &target.dir,
                [
                    "branch",
                    "--set-upstream-to",
                    &format!("origin/{branch}"),
                    "--",
                    branch,
                ],
            )
            .output()
            .await
            .map_err(git_error)
            .map_err(tracking_error)?;
        }
        Ok(())
    }

    pub(super) async fn open(&self, target: &Target, branch: &str, base: String) -> Result<Detail, RpcError> {
        let head = head(target).await?;
        let done = self.publish(target, branch, branch, &head, Some(base)).await?;
        let pr = done
            .pr
            .ok_or_else(|| conflict("GitHub didn't return a pull request"))?;
        Ok(Detail {
            number: pr.number,
            url: pr.url,
            title: pr.title,
            head: pr.head,
            base: pr.base,
            head_oid: Some(head),
            state: pr.state,
            same_repo: true,
            ..Default::default()
        })
    }
}

async fn head(target: &Target) -> Result<String, RpcError> {
    git(&target.dir, ["rev-parse", "--verify", "HEAD"])
        .output()
        .await
        .map(|s| s.trim().to_owned())
        .map_err(git_error)
}

/// Run the inspected hooks against a local receiver, never against the host.
/// The receiver has the previous tip, including when checking a leased rebase.
pub(super) async fn dry_run(
    dir: &std::path::Path,
    common: &std::path::Path,
    branch: &str,
    previous: Option<&str>,
    plan: &Plan,
    approved: Option<&HookApproval>,
    candidate: bool,
) -> Result<(), RpcError> {
    if plan.has_hooks() {
        // Git runs pre-push even for a dry run. A local, temporary receiver advertises
        // the last known tip without giving a satellite access to the upstream.
        let stage = tokio::task::spawn_blocking(tempfile::tempdir)
            .await
            .map_err(|e| conflict(e.to_string()))?
            .map_err(|e| conflict(e.to_string()))?;
        let path = stage
            .path()
            .to_str()
            .ok_or_else(|| conflict("Invalid temporary repository path"))?;
        git(dir, ["init", "--bare", "--quiet", path])
            .output()
            .await
            .map_err(git_error)?;
        if let Some(old) = previous {
            git(
                stage.path(),
                [
                    "-c",
                    "core.hooksPath=/dev/null",
                    "update-ref",
                    &format!("refs/heads/{branch}"),
                    old.trim(),
                ],
            )
            .env(
                "GIT_ALTERNATE_OBJECT_DIRECTORIES",
                common.join("objects").to_string_lossy(),
            )
            .output()
            .await
            .map_err(git_error)?;
        }
        let prefix = if candidate { "+" } else { "" };
        let spec = format!("{prefix}HEAD:refs/heads/{branch}");
        plan.clone()
            .run(
                dir,
                vec!["push", "--dry-run", "--porcelain", "--", path, &spec],
                approved,
            )
            .await?;
        tokio::task::spawn_blocking(move || drop(stage))
            .await
            .map_err(|e| conflict(e.to_string()))?;
    }
    Ok(())
}
