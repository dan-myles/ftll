//! The PR lock serializes Watch and Autopilot. The composer gate keeps the
//! session exclusive while it works in a disposable checkout.

mod checks;
mod turn;
pub(crate) use turn::{automated, guarded};

use crate::orchestrator::{Orchestrator, internal};
use crate::store::{Batch, Store, now, prs::Row};
use ftll_backend::Backend;
use ftll_protocol::autopilot::{Lease, Response, Step};
use ftll_protocol::{ErrorCode, Reply, RequestId, RpcError, ThreadId};

const PREFIX: &str = "autopilot/";
fn refused(reason: &str) -> Response {
    Response::Refused {
        reason: reason.into(),
    }
}

fn binding(store: &Store, id: &ThreadId) -> Result<Option<Step>, RpcError> {
    let keys = store.pr_marks(id, PREFIX).map_err(internal)?;
    keys.first()
        .map(|key| {
            serde_json::from_str(&key[PREFIX.len()..])
                .map_err(|_| RpcError::new(ErrorCode::Internal, "Cannot read the Autopilot binding"))
        })
        .transpose()
}

pub(super) fn bound(store: &Store, id: &ThreadId) -> Result<bool, RpcError> {
    Ok(matches!(
        binding(store, id)?,
        Some(Step::Bind { active: true, .. })
    ))
}

fn matches_link(store: &Store, lease: &Lease) -> Result<bool, RpcError> {
    let Some(thread) = store.thread(&lease.thread).map_err(internal)? else {
        return Ok(false);
    };
    let Some(pr) = thread.pr else { return Ok(false) };
    let project = store.project(&thread.project).map_err(internal)?;
    Ok(thread.sidebar.shelf.is_open()
        && pr.state.is_open()
        && !pr.watch
        && pr.number == lease.number
        && pr.head == lease.branch
        && pr.base == lease.base
        && pr
            .url
            .eq_ignore_ascii_case(&format!("https://{}/pull/{}", lease.repo, lease.number))
        && project.and_then(|p| p.repo).as_ref() == Some(&lease.repo))
}

impl<B: Backend> Orchestrator<B> {
    pub(crate) async fn autopilot(&self, request: RequestId, work: Step) -> Result<Response, RpcError> {
        match work {
            Step::Bind {
                ref lease, active, ..
            } => {
                let id = lease.thread.clone();
                let epoch = lease.epoch;
                let _lock = self.git.prs.thread_lock(&id).lock_owned().await;
                let change = id.clone();
                let result = self
                    .with(move |inner, live| {
                        let store = &inner.store;
                        if let Some(prior @ Step::Bind { .. }) = binding(store, &id)? {
                            if prior == work {
                                return Ok(Response::Bound);
                            }
                            if matches!(prior,Step::Bind{lease,..} if lease.epoch>=epoch) {
                                return Ok(refused("A newer Autopilot request has taken over"));
                            }
                        }
                        let Step::Bind { lease, .. } = &work else {
                            unreachable!()
                        };
                        if active
                            && (!matches_link(store, lease)?
                                || store.pr_wake_pending(&id).map_err(internal)?)
                        {
                            return Ok(refused(
                                "Check the linked branch and finish any pending Watch update first",
                            ));
                        }
                        let json = serde_json::to_string(&work)
                            .map_err(|e| RpcError::new(ErrorCode::Internal, e.to_string()))?;
                        inner.commit(
                            live,
                            Batch {
                                prs: vec![
                                    Row::Unmark {
                                        thread: id.clone(),
                                        prefix: PREFIX.into(),
                                    },
                                    Row::Mark {
                                        thread: id,
                                        key: format!("{PREFIX}{json}"),
                                        at: now(),
                                    },
                                ],
                                ..Batch::default()
                            },
                        )?;
                        Ok::<_, RpcError>(Response::Bound)
                    })
                    .await?;
                if result == Response::Bound {
                    self.git.prs.binding_changed.send_replace((change, epoch));
                }
                Ok(result)
            }
            Step::Receipt { lease } => {
                self.with(move |inner, _| {
                    let store = &mut inner.store;
                    let mark = format!("proposal/{request}");
                    if store.pr_mark(&lease.thread, &mark).map_err(internal)?.is_none() {
                        // Fence a delayed Propose under the same lock as acceptance. After
                        // reporting Busy, this request can never spend a turn.
                        let busy = Reply::Repos(ftll_protocol::repos::Reply::Autopilot {
                            result: Response::Busy,
                        });
                        store.save_receipt(&request, &Ok(busy)).map_err(internal)?;
                        return Ok(Response::Busy);
                    }
                    match store.receipt(&request).map_err(internal)? {
                        Some(Ok(Reply::Repos(ftll_protocol::repos::Reply::Autopilot { result }))) => {
                            Ok(result)
                        }
                        _ => Ok(Response::Uncertain),
                    }
                })
                .await
            }
            Step::Verify { lease, head, rewrite } => self.verify_checkout(lease, head, rewrite, None).await,
            Step::Update {
                lease,
                head,
                candidate,
            } => self.verify_checkout(lease, head, false, Some(candidate)).await,
            Step::Check {
                lease,
                head,
                candidate,
            } => self.check_candidate(lease, head, candidate).await,
            Step::Propose { lease, head, brief } => self.propose(request, lease, head, brief).await,
        }
    }

    async fn verify_checkout(
        &self,
        lease: Lease,
        head: String,
        rewrite: bool,
        candidate: Option<String>,
    ) -> Result<Response, RpcError> {
        use super::run::git;
        let thread = &lease.thread;
        let _turn = self.enter_thread(thread).await;
        let target = self.git_target(thread).await?;
        if self.git.managed_link(&target.common).await?.is_none() {
            return Ok(refused("Only a managed checkout can take this change"));
        }
        let _repo = self.git.repo_lock(&target.common).lock_owned().await;
        let _lock = self.git.prs.thread_lock(thread).lock_owned().await;
        let dir = &target.dir;
        let origin = git(dir, ["config", "--get", "remote.origin.url"])
            .output()
            .await
            .ok();
        let branch = git(dir, ["symbolic-ref", "--short", "HEAD"]).output().await.ok();
        let tip = git(dir, ["rev-parse", "--verify", "HEAD"]).output().await.ok();
        let Some(tip) = tip.as_deref().map(str::trim) else {
            return Ok(refused("The checkout has no head"));
        };
        if origin
            .as_deref()
            .and_then(|s| ftll_protocol::repos::RepoKey::remote(s.trim()))
            .as_ref()
            != Some(&lease.repo)
            || branch.as_deref().map(str::trim) != Some(lease.branch.as_str())
            || (tip != head && Some(tip) != candidate.as_deref())
            || !git(dir, ["status", "--porcelain", "--untracked-files=normal"])
                .cap(1024)
                .output()
                .await
                .is_ok_and(|s| s.is_empty())
        {
            return Ok(refused("The checkout changed while the agent was working"));
        }
        let created = if rewrite {
            git(
                dir,
                [
                    "config",
                    "--local",
                    "--get",
                    &format!("branch.{}.ftllrequest", lease.branch),
                ],
            )
            .output()
            .await
            .ok()
            .map(|id| RequestId(id.trim().into()))
        } else {
            None
        };
        let expected = lease.clone();
        let allowed = self
            .with(move |inner, _| {
                let store = &inner.store;
                let id = &expected.thread;
                if inner.active.contains_key(id) || guarded(store, id) || !turn::trusted(store, &expected)? {
                    return Ok(false);
                }
                if rewrite {
                    let Some(request) = created else { return Ok(false) };
                    let Some(Ok(Reply::Thread { thread })) = store.receipt(&request).map_err(internal)?
                    else {
                        return Ok(false);
                    };
                    if thread.id != *id || thread.workspace.is_none() || thread.pr.is_some() {
                        return Ok(false);
                    }
                }
                Ok::<_, RpcError>(true)
            })
            .await?;
        if !allowed {
            return Ok(refused("The thread is busy, stopped or does not own the branch"));
        }
        let Some(candidate) = candidate else {
            return Ok(Response::Verified);
        };
        if candidate.len() != 40 || !candidate.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(refused("The candidate is invalid"));
        }
        // --keep refuses a change that would overwrite local edits.
        if tip != candidate
            && git(
                dir,
                ["-c", "core.hooksPath=/dev/null", "reset", "--keep", &candidate],
            )
            .output()
            .await
            .is_err()
        {
            return Ok(refused("The checkout needs a manual update"));
        }
        Ok(Response::Updated)
    }
}
