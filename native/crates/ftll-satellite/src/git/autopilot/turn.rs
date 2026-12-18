//! The guard precedes the session move. Even after a restart, normal dispatch
//! must confirm the original directory and rules before clearing it.

use super::super::{
    Target, conflict, git_error,
    run::{WRITE, git},
};
use super::*;
use crate::orchestrator::backend_error;
use ftll_backend::{BackendError, SessionId, SessionUpdate};
use ftll_protocol::{ProjectTrust, RunId, TokenUsage, TurnItemBody};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

const GUARD: &str = "candidate/";
const RUN: &str = "run_autopilot_";

pub(crate) fn automated(run: &RunId) -> bool {
    run.as_str().starts_with(RUN)
}

pub(crate) fn guarded(store: &Store, thread: &ThreadId) -> bool {
    !store.pr_marks(thread, GUARD).is_ok_and(|keys| keys.is_empty())
}

pub(super) async fn worktree(target: &Target, head: &str) -> Result<PathBuf, RpcError> {
    if head.len() != 40 || !head.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(conflict("Invalid candidate commit"));
    }
    let root = tokio::task::spawn_blocking(|| tempfile::Builder::new().prefix("ftll-autopilot-").tempdir())
        .await
        .map_err(|e| conflict(e.to_string()))?
        .map_err(|e| conflict(e.to_string()))?;
    let dir = tokio::fs::canonicalize(root.path())
        .await
        .map_err(|e| conflict(e.to_string()))?
        .join("tree");
    let path = dir.to_str().ok_or_else(|| conflict("Invalid worktree path"))?;
    git(
        &target.dir,
        [
            "-c",
            "core.hooksPath=/dev/null",
            "worktree",
            "add",
            "--quiet",
            "--detach",
            path,
            head,
        ],
    )
    .deadline(WRITE)
    .output()
    .await
    .map_err(git_error)?;
    let _ = root.keep();
    Ok(dir)
}

pub(super) async fn discard(target: &Target, dir: &Path) -> Result<(), RpcError> {
    let path = dir.to_str().ok_or_else(|| conflict("Invalid worktree path"))?;
    if tokio::fs::try_exists(dir)
        .await
        .map_err(|e| conflict(e.to_string()))?
    {
        git(
            &target.dir,
            [
                "-c",
                "core.hooksPath=/dev/null",
                "worktree",
                "remove",
                "--force",
                path,
            ],
        )
        .deadline(WRITE)
        .output()
        .await
        .map_err(git_error)?;
    }
    if let Some(root) = dir.parent() {
        // Scripts may populate their private HOME with caches.
        if root
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("ftll-autopilot-"))
            && dir.file_name().is_some_and(|name| name == "tree")
        {
            let _ = tokio::fs::remove_dir_all(root).await;
        }
    }
    Ok(())
}

pub(super) fn trusted(store: &Store, lease: &Lease) -> Result<bool, RpcError> {
    let Some(thread) = store.thread(&lease.thread).map_err(internal)? else {
        return Ok(false);
    };
    Ok(store
        .project(&thread.project)
        .map_err(internal)?
        .is_some_and(|p| p.trust == ProjectTrust::Trusted)
        && matches_link(store, lease)?
        && binding(store, &lease.thread)?
            == Some(Step::Bind {
                lease: lease.clone(),
                active: true,
                paused: false,
            }))
}

impl<B: Backend> Orchestrator<B> {
    pub(crate) async fn restore_candidate(
        &self,
        thread: &ThreadId,
        session: &SessionId,
    ) -> Result<(), RpcError> {
        let id = thread.clone();
        let mark = self
            .with(move |inner, _| {
                let keys = inner.store.pr_marks(&id, GUARD).map_err(internal)?;
                if !keys.is_empty() && inner.active.get(&id).is_some_and(automated) {
                    return Err(conflict("The Autopilot turn is still running"));
                }
                Ok(keys.into_iter().next())
            })
            .await?;
        let Some(key) = mark else { return Ok(()) };
        let (owner, original, dir): (String, String, PathBuf) = serde_json::from_str(&key[GUARD.len()..])
            .map_err(|_| conflict("Could not read the Autopilot session guard"))?;
        let target = self.git_target(thread).await?;
        if owner != session.0 || original != target.workspace() {
            return Err(conflict(
                "The thread's session or workspace changed during Autopilot",
            ));
        }
        self.backend()?
            .configure(
                session,
                SessionUpdate::Worktree {
                    directory: original,
                    automated: false,
                },
            )
            .await
            .map_err(backend_error)?;
        let _repo = self.git.repo_lock(&target.common).lock_owned().await;
        discard(&target, &dir).await?;
        let id = thread.clone();
        self.with(move |inner, live| {
            inner.commit(
                live,
                Batch {
                    prs: vec![Row::Unmark {
                        thread: id,
                        prefix: key,
                    }],
                    ..Batch::default()
                },
            )?;
            Ok(())
        })
        .await
    }

    pub(super) async fn propose(
        &self,
        request: RequestId,
        lease: Lease,
        head: String,
        brief: String,
    ) -> Result<Response, RpcError> {
        if brief.len() > 128 * 1024 {
            return Ok(refused("The brief is too large"));
        }
        let thread = &lease.thread;
        let _turn = self.enter_thread(thread).await;
        let id = request.clone();
        if let Some(reply) = self.read(move |s| s.receipt(&id)).await.map_err(internal)? {
            return match reply? {
                Reply::Repos(ftll_protocol::repos::Reply::Autopilot { result }) => Ok(result),
                _ => Ok(refused("The request id belongs to a different action")),
            };
        }
        let admission = self.gate.admit().await;
        let backend = self.backend()?;
        if !backend.capabilities().candidate_turns {
            return Ok(refused("This agent cannot work in an isolated checkout"));
        }
        let session = self.session(thread).await?;
        let expected = lease.clone();
        if !self.read(move |s| trusted(s, &expected)).await? {
            return Ok(refused("Check project trust and the linked pull request"));
        }
        let id = thread.clone();
        if self.with(move |inner, _| inner.active.contains_key(&id)).await {
            return Ok(Response::Busy);
        }
        self.before_dispatch(thread, &session).await?;
        let selected = self.thread(thread).await?;
        self.check_login(&selected).await?;
        let target = self.git_target(thread).await?;
        if self.git.managed_link(&target.common).await?.is_none() {
            return Ok(refused("Autopilot needs a managed checkout"));
        }
        let repo_guard = self.git.repo_lock(&target.common).lock_owned().await;
        let dir = &target.dir;
        if !matches!(git(dir,["rev-parse","--verify","HEAD"]).output().await,Ok(tip) if tip.trim()==head)
            || !matches!(git(dir,["symbolic-ref","--short","HEAD"]).output().await,Ok(branch) if branch.trim()==lease.branch)
            || !matches!(git(dir,["status","--porcelain","--untracked-files=normal"]).cap(1024).output().await,Ok(state) if state.is_empty())
        {
            return Ok(refused(
                "The checkout is dirty or no longer matches the pull request",
            ));
        }
        let dir = worktree(&target, &head).await?;
        let mut changes = self.git.prs.binding_changed.subscribe();
        let lock = self.git.prs.thread_lock(thread).lock_owned().await;
        let requested = lease.clone();
        let pending = request.clone();
        let guard = serde_json::to_string(&(&session.0, target.workspace(), &dir))
            .map_err(|e| conflict(e.to_string()))?;
        let accepted = self
            .with(move |inner, live| {
                let id = &requested.thread;
                let store = &inner.store;
                let mark = format!("proposal/{pending}");
                if store.receipt(&pending).map_err(internal)?.is_some()
                    || inner.active.contains_key(id)
                    || store.has_pending_input(id).map_err(internal)?
                    || !store.pending_requests(id).map_err(internal)?.is_empty()
                {
                    return Ok(Some(Response::Busy));
                }
                if store.pr_mark(id, &mark).map_err(internal)?.is_some() || guarded(store, id) {
                    return Ok(Some(Response::Uncertain));
                }
                if !trusted(store, &requested)? {
                    return Ok(Some(refused("Autopilot is no longer active on this branch")));
                }
                inner.commit(
                    live,
                    Batch {
                        prs: [mark, format!("{GUARD}{guard}")]
                            .into_iter()
                            .map(|key| Row::Mark {
                                thread: id.clone(),
                                key,
                                at: now(),
                            })
                            .collect(),
                        ..Batch::default()
                    },
                )?;
                Ok::<_, RpcError>(None)
            })
            .await;
        drop(lock);
        if !matches!(accepted, Ok(None)) {
            discard(&target, &dir).await?;
            return Ok(accepted?.unwrap_or(Response::Uncertain));
        }
        drop(repo_guard);
        let run = RunId(format!("{RUN}{request}"));
        let mut live = self.live();
        let prepare = async {
            backend
                .configure(
                    &session,
                    SessionUpdate::Worktree {
                        directory: dir.to_string_lossy().into_owned(),
                        automated: true,
                    },
                )
                .await
                .map_err(|error| match error {
                    BackendError::Busy => Response::Busy,
                    _ => refused("OpenCode could not verify the candidate directory and permissions"),
                })?;
            self.bind_login(&selected, &session, None, false)
                .await
                .map_err(|_| refused("The thread login is unavailable"))?;
            let _lock = self.git.prs.thread_lock(thread).lock_owned().await;
            let expected = lease.clone();
            if !self.read(move |s| trusted(s, &expected)).await.unwrap_or(false) {
                return Err(refused("Autopilot stopped"));
            }
            let body = TurnItemBody::UserMessage {
                text: brief.clone(),
                attachments: vec![],
            };
            self.start_candidate(RequestId(format!("{request}-turn")), thread, body, run.clone())
                .await
                .map_err(|_| Response::Busy)?;
            Ok(())
        }
        .await;
        let mut result = Response::Uncertain;
        if let Err(why) = prepare {
            result = why;
        } else {
            let cancelled = async {
                while changes.changed().await.is_ok() {
                    let expected = lease.clone();
                    if !self.read(move |s| trusted(s, &expected)).await.unwrap_or(false) {
                        break;
                    }
                }
            };
            #[derive(PartialEq)]
            enum End {
                Busy,
                Finished,
                Stopped,
            }
            let execute = async {
                let sent = backend
                    .send(&session, &run, &backend.new_message_ref(), brief.into())
                    .await;
                drop(admission);
                if let Err(error) = sent
                    && !error.backend_ends_run()
                {
                    let busy = matches!(error, BackendError::Busy);
                    self.fail_run(thread.clone(), run.clone(), backend_error(error).message)
                        .await;
                    if busy {
                        return End::Busy;
                    }
                }
                if self.turn_ended(&run, &mut live).await {
                    End::Finished
                } else {
                    End::Stopped
                }
            };
            let finished = tokio::select! {
                _=cancelled => End::Stopped,
                value=tokio::time::timeout(Duration::from_secs(30*60),execute) => value.unwrap_or(End::Stopped),
            };
            if finished == End::Stopped {
                let _ = backend.interrupt(&session, &run).await;
                let _ = tokio::time::timeout(Duration::from_secs(60), self.turn_ended(&run, &mut live)).await;
            }
            if finished == End::Busy {
                result = Response::Busy;
            }
            let id = run.clone();
            let usage = self.read(move |s| completed_turn(s, &id)).await;
            if let Some((status, ready, u)) = usage {
                let tokens = [u.input, u.output, u.reasoning, u.cache_read, u.cache_write]
                    .into_iter()
                    .fold(0u64, u64::saturating_add);
                if tokens > 0 {
                    let patch = if finished == End::Finished && ready && status == "completed" {
                        diff(&dir, &head).await.ok()
                    } else {
                        None
                    };
                    result = Response::Proposal { patch, tokens, run };
                }
            }
        }
        if let Err(error) = self.restore_candidate(thread, &session).await {
            tracing::warn!(%thread,%error,"Autopilot could not restore the session");
            if let Response::Proposal { patch, .. } = &mut result {
                *patch = None;
            }
        }
        let saved = Reply::Repos(ftll_protocol::repos::Reply::Autopilot {
            result: result.clone(),
        });
        self.with(move |inner, _| inner.store.save_receipt(&request, &Ok(saved)))
            .await
            .map_err(internal)?;
        Ok(result)
    }

    async fn turn_ended(
        &self,
        run: &RunId,
        live: &mut tokio::sync::broadcast::Receiver<ftll_protocol::EventRecord>,
    ) -> bool {
        loop {
            let id = run.clone();
            if self
                .read(move |s| {
                    s.conn()
                        .query_row(
                            "SELECT status!='running' FROM runs WHERE id=?1",
                            [id.as_str()],
                            |r| r.get(0),
                        )
                        .unwrap_or(false)
                })
                .await
            {
                return true;
            }
            loop {
                match live.recv().await {
                    Ok(ftll_protocol::EventRecord {
                        event: ftll_protocol::Event::RunFinished { run: id, .. },
                        ..
                    }) if id == *run => return true,
                    Ok(_) => (),
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => break,
                    Err(_) => return false,
                }
            }
        }
    }
}

fn completed_turn(store: &Store, run: &RunId) -> Option<(String, bool, TokenUsage)> {
    let (status, json): (String, String) = store
        .conn()
        .query_row(
            "SELECT status,usage FROM runs JOIN usage_by_run ON runs.id=usage_by_run.run WHERE runs.id=?1",
            [run.as_str()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok()?;
    let message = store.conn().query_row(
        "SELECT id FROM items WHERE run=?1 AND json_extract(json,'$.body.type')='assistant_message' ORDER BY ordinal DESC LIMIT 1",
        [run.as_str()], |r| r.get::<_,String>(0)).ok();
    let ready = message.and_then(|id| store.item(&ftll_protocol::TurnItemId(id)).ok().flatten()).is_some_and(|item| {
        matches!(item.body, TurnItemBody::AssistantMessage { text,.. } if text.trim_end().lines().last()==Some("READY_FOR_CHECKS"))
    });
    Some((status, ready, serde_json::from_str(&json).ok()?))
}

async fn diff(dir: &Path, head: &str) -> Result<String, RpcError> {
    let tree = super::super::checkpoint::capture(dir).await?;
    let bytes = git(
        dir,
        [
            "diff",
            "--binary",
            "--full-index",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            head,
            &tree,
        ],
    )
    .cap(2 * 1024 * 1024)
    .bytes()
    .await
    .map_err(git_error)?;
    String::from_utf8(bytes).map_err(|_| conflict("The candidate contains non-text changes"))
}
