//! Local half of first publication. Hold the repository lock through the
//! approved hooks, origin registration, bundle transfer and tracking update.
use std::path::Path;

use ftll_backend::Backend;
use ftll_link::{Link, LinkError};
use ftll_protocol::git::HookApproval;
use ftll_protocol::machine::Uplink;
use ftll_protocol::repos::{CreateStep, RepoKey, branch_ok};
use ftll_protocol::{ErrorCode, ProjectId, Reply, RequestId, RpcError, repo};

use super::{actions::SLOW, conflict, git_error, hooks, publish, run::git};
use crate::orchestrator::Orchestrator;

struct Request<'a> {
    link: Link,
    id: RequestId,
    project: &'a ProjectId,
}

impl Request<'_> {
    async fn send(&self, step: CreateStep) -> Result<RepoKey, RpcError> {
        let ask = Uplink::RepoCreate {
            request: self.id.clone(),
            project: self.project.clone(),
            step,
        };
        self.link
            .request_within::<_, RepoKey>(&ask, SLOW)
            .await
            .map_err(|e| match e {
                LinkError::Remote(error) => error,
                _ => RpcError::new(
                    ErrorCode::Unreachable,
                    format!("The Construct didn't confirm publication. {e}"),
                ),
            })
    }
}

impl<B: Backend> Orchestrator<B> {
    pub(crate) async fn publish_folder(
        &self,
        request: RequestId,
        project: &ProjectId,
        root: &Path,
        common: &Path,
        origin: Option<String>,
        approved: Option<&HookApproval>,
    ) -> crate::store::Outcome {
        let request = Request {
            link: self.git.construct_link()?,
            id: request,
            project,
        };
        let origin = origin
            .map(|url| RepoKey::remote(&url).ok_or_else(|| conflict("This folder already has an origin.")))
            .transpose()?;
        let branch = git(root, ["symbolic-ref", "--short", "HEAD"])
            .output()
            .await
            .map_err(git_error)?;
        let branch = branch.trim();
        if !branch_ok(branch) {
            return Err(conflict("Check out a branch before publishing."));
        }
        let head = match git(root, ["rev-parse", "--verify", "--quiet", "HEAD"])
            .output()
            .await
        {
            Ok(commit) => Some(commit.trim().to_owned()),
            Err(super::GitError::Failed { code: Some(1), .. }) => None,
            Err(error) => return Err(git_error(error)),
        };
        let plan = hooks::inspect(root, project, None, format!("origin/{branch}")).await?;
        if head.is_some() {
            if let Some(hooks) = plan.request(self, approved).await? {
                return Ok(Reply::PushHooks { hooks });
            }
            publish::dry_run(root, common, branch, None, &plan, approved, false).await?;
        }
        let repo = request
            .send(CreateStep::Create {
                origin: origin.clone(),
            })
            .await?;
        if repo.parts().0 != "github.com" || origin.as_ref().is_some_and(|existing| existing != &repo) {
            return Err(conflict("The repository changed before publication."));
        }
        let url = format!("https://{repo}");
        if origin.is_none() {
            git(root, ["remote", "add", "origin", &format!("{url}.git")])
                .output()
                .await
                .map_err(git_error)?;
        }
        // Register the checkout before Send resolves this repository by key.
        self.reinspect(project).await?;
        if let Some(head) = head {
            let saved = git(root, ["config", "--get", "remote.origin.url"])
                .output()
                .await
                .map_err(git_error)?;
            if RepoKey::remote(saved.trim()).as_ref() != Some(&repo)
                || self.git.upstream_link(root, common).await?.is_none()
            {
                return Err(conflict("The origin changed before publication."));
            }
            let current = hooks::inspect(root, project, None, format!("origin/{branch}")).await?;
            if !plan.matches(&current) {
                return Err(conflict(
                    "Push hooks changed. Review them before publishing again.",
                ));
            }
            let tracking = format!("refs/remotes/origin/{branch}");
            let old = git(root, ["rev-parse", "--verify", "--quiet", &tracking])
                .output()
                .await
                .unwrap_or_default();
            let pushed = request
                .send(CreateStep::Push {
                    branch: branch.into(),
                    commit: head.clone(),
                })
                .await?;
            if pushed != repo {
                return Err(conflict("The Construct didn't confirm the push."));
            }
            plan.run(root, vec!["update-ref", &tracking, &head, old.trim()], approved)
                .await?;
            git(
                root,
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
            .map_err(git_error)?;
        }
        self.git.watch.refresh(root);
        Ok(Reply::Repo(repo::Reply::Published { url }))
    }
}
