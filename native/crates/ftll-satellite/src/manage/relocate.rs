//! A project change retires the old address. Queued calls, tool parents, terminals and
//! subscriptions still name that address and cannot follow the conversation into another
//! project's checkout. The new session uses the destination's trust and starts without grants.

use super::{conflict, load};
use crate::orchestrator::{Inner, Orchestrator, backend_error, internal, not_found};
use crate::store::{Batch, Outcome, now};
use crate::threads;
use ftll_backend::{Backend, StartSession};
use ftll_protocol::{
    Event, ItemStatus, Project, ProjectId, Reply, RequestId, Thread, ThreadId, ThreadStatus, TurnItem,
    TurnItemBody,
};

fn idle(inner: &Inner, source: &ThreadId) -> Result<Thread, ftll_protocol::RpcError> {
    let found = load(inner, source)?;
    if inner.active.contains_key(source)
        || inner.waiting.contains_key(source)
        || matches!(
            found.status,
            ThreadStatus::Running | ThreadStatus::NeedsApproval | ThreadStatus::NeedsInput
        )
    {
        return Err(conflict(
            "Finish or stop the current turn before moving this thread.",
        ));
    }
    if found.resume_at.is_some() {
        return Err(conflict("Cancel the scheduled resume before moving this thread."));
    }
    if !inner.store.queue(source).map_err(internal)?.is_empty()
        || !inner.store.outbox(source).map_err(internal)?.is_empty()
    {
        return Err(conflict(
            "Send or remove waiting messages before moving this thread.",
        ));
    }
    Ok(found)
}

fn destination(inner: &Inner, project: &ProjectId) -> Result<Project, ftll_protocol::RpcError> {
    inner
        .store
        .project(project)
        .map_err(internal)?
        .filter(|p| !p.sidebar.archived && !p.sidebar.scratch)
        .ok_or_else(|| not_found("Choose an active project with a checkout on this machine."))
}

impl<B: Backend> Orchestrator<B> {
    pub(super) async fn relocate(
        &self,
        request: RequestId,
        source: ThreadId,
        project: ProjectId,
        model: Option<String>,
    ) -> Outcome {
        let _gate = self.enter_thread(&source).await;
        self.transfer.refuse(&source)?;
        let old = source.clone();
        let (before, target) = self
            .with(move |inner, _| {
                let before = idle(inner, &old)?;
                if before.project == project {
                    return Err(ftll_protocol::RpcError::bad_request("Choose another project."));
                }
                Ok((before, destination(inner, &project)?))
            })
            .await?;
        if !self.terminals.list(&source).is_empty() {
            return Err(conflict("Close this thread's terminals before moving it."));
        }
        let backend = self.backend()?;
        let config = self.project_config(&target).await?;
        let mut destination_thread = before.clone();
        destination_thread.project.clone_from(&target.id);
        destination_thread.model.clone_from(&model);
        destination_thread.variant = None;
        let session = backend
            .start_session(StartSession {
                directory: target.path.clone(),
                project_config: config,
                config: self.session_config(&destination_thread).await?,
            })
            .await
            .map_err(backend_error)?;
        let mut moved = threads::new_thread(
            target.id.clone(),
            backend.id(),
            model,
            Some(before.title.clone()),
            now(),
        );
        moved.login.clone_from(&before.login);
        moved.created_at = before.created_at;
        moved.sidebar = before.sidebar;
        moved.sidebar.rank = None;
        moved.sidebar.can = super::abilities(backend.capabilities());
        moved.project_config = config;
        let retired = source.clone();
        let terminals = self.terminals.clone();
        let fresh = session.clone();
        let saved = self
            .with(move |inner, live| {
                if idle(inner, &source)? != before || destination(inner, &target.id)? != target {
                    return Err(conflict("The thread or project changed. Check it and try again."));
                }
                let snapshot = inner
                    .store
                    .thread_snapshot(&source)
                    .map_err(internal)?
                    .ok_or_else(|| not_found(format!("thread {source}")))?;
                if !snapshot.undelivered.is_empty()
                    || snapshot.items.iter().any(|i| i.status == ItemStatus::Running)
                {
                    return Err(conflict(
                        "Resolve pending questions and deliveries before moving this thread.",
                    ));
                }
                let previous = inner.store.session(&source).map_err(internal)?;
                let mut runs = snapshot.runs;
                let mut items = snapshot.items;
                for run in &mut runs {
                    run.thread.clone_from(&moved.id);
                }
                for item in &mut items {
                    item.thread.clone_from(&moved.id);
                }
                let ordinal = items.last().map_or(0, |i| i.ordinal.saturating_add(1));
                items.push(TurnItem {
                    id: threads::new_item_id(),
                    thread: moved.id.clone(),
                    run: None,
                    ordinal,
                    status: ItemStatus::Completed,
                    body: TurnItemBody::SystemNotice {
                        message:
                            "Moved to this project. The agent starts fresh and can't see the messages above."
                                .into(),
                    },
                    parent: None,
                    started_at: None,
                    ended_at: None,
                });
                let imported = Event::ThreadImported {
                    thread: moved.clone(),
                    runs,
                    items,
                };
                if ftll_protocol::encoded_len(&imported)
                    .map_err(|e| ftll_protocol::RpcError::bad_request(e.to_string()))?
                    > ftll_protocol::link::MAX_FRAME as usize / 2
                {
                    return Err(conflict("This conversation is too large to move in one update."));
                }
                let reply = Reply::Thread {
                    thread: moved.clone(),
                };
                let batch = Batch {
                    events: vec![
                        Event::ThreadDeleted {
                            thread: source.clone(),
                        },
                        imported,
                        Event::ThreadSessionStarted {
                            thread: moved.id.clone(),
                            ordinal,
                        },
                    ],
                    relocate: Some(source.clone()),
                    session: Some((moved.id.clone(), moved.backend.clone(), fresh.clone())),
                    fresh: true,
                    receipt: Some((request, reply.clone())),
                    ..Batch::default()
                };
                terminals.retire_idle(&source, || inner.commit(live, batch))?;
                inner.keys.retain(|(id, _), _| *id != source);
                Ok((reply, previous))
            })
            .await;

        // Nothing points at the old session after commit. Never delete it on a refusal.
        let (reply, discard) = match saved {
            Ok((reply, previous)) => {
                self.git.watch.retire(&retired);
                if let Reply::Thread { thread } = &reply {
                    self.approvals.prepared(thread.id.clone());
                }
                (Ok(reply), previous)
            }
            Err(error) => (Err(error), Some(session)),
        };
        if let Some(unused) = discard
            && let Err(error) = backend.delete_session(&unused).await
        {
            tracing::warn!(%error, "could not remove the detached session after a project move");
        }
        reply
    }
}
