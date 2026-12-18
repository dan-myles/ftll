//! The composer's commands: sending with attachments, steering and queueing while a run is going,
//! the queue itself, the thread's model and mode, models, slash commands, file search, compaction,
//! a fresh session (`/clear`) and rewinding.
//!
//! - **One at a time per thread.** Every command that changes a thread's conversation holds that
//!   thread's gate ([`Gates`]) from its first read to its last backend call, so a send can't land
//!   between a `/clear`'s new session and its commit, or a rewind's backend call and its commit.
//! - **One decision.** Whether a message queues, starts a run or steers is decided and committed
//!   in one transaction. A queued delivery never turns into a steer.
//! - **Outbox.** The transaction that admits a message also writes it, attachments resolved, to the
//!   outbox with a message id from the backend's own format. A queued message leaves the queue in
//!   that same transaction, so a queue entry is either waiting or on its way, never both and never
//!   lost. The row goes once the backend has it. If delivery fails, it stays, marked failed, for the
//!   user to retry with the same id (which the backend takes only once) or discard.
//! - **Start or steer, kept apart.** A message that starts a run (a new message on an idle
//!   thread, a queue drain, a retry) goes to the backend as [`Intent::Start`]; only a message the
//!   user steers joins a run going. If the backend turns out to be busy with work of its own when a
//!   message reaches it, nothing is sent: the message goes back to the head of the queue, linked
//!   to its transcript item and outbox row, which stay (clients show it in the queue while it
//!   waits), with whether it may already have reached the backend. It goes like any queued message
//!   once the backend's run completes, with its first id, as a replay if it may have arrived, and
//!   waits as the queue does if that run was stopped. A check after the gate is released, and one
//!   at startup, cover a run that ended before the message came back. Removing it from the queue
//!   discards it, kept in the transcript, if it may have arrived; one never sent just goes.
//! - **Refused means never received.** A refusal of a replay says nothing about an earlier attempt,
//!   so it leaves the message unconfirmed.
//! - **Recovery before anything else.** After a restart, a thread with outbox rows is recovered
//!   the first time its gate is taken, by [`Orchestrator::resume_outbox`] or by the user's next
//!   command for it, whichever comes first. Recovery re-reads each row, drops what was rewound or
//!   belongs to a replaced session and sends the rest in order. For work already shown, the
//!   replay reserves its place privately until the backend reports what became of it.
//!
//! Like `message.send`, a command that starts work replies once the work is durably recorded; a
//! backend failure after that ends the run as failed with an error item.

use std::collections::HashMap;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};

use ftll_backend::{
    Backend, BackendError, Intent, MessageRef, Prompt, SessionConfig, SessionId, StartSession,
};
use ftll_protocol::composer::{Delivery, QueuedCommand};
use ftll_protocol::{
    Attachment, AttachmentMeta, Command, ErrorCode, Event, ItemStatus, Project, ProjectId, QueuedId,
    QueuedMessage, Reply, RequestId, RpcError, RunId, RunOutcome, RunStatus, Thread, ThreadId, TurnItem,
    TurnItemBody, TurnItemId, Usage,
};
use tokio::sync::OwnedMutexGuard;

use super::{Inner, Live, Orchestrator, backend_error, internal, not_found};
use crate::store::{Batch, Outbound, OutboundPrompt, Outcome, Queued, now};
use crate::{attachments, queue, threads};

/// The composer's own state in the orchestrator.
#[derive(Default)]
pub(super) struct Parts {
    gates: Gates,
    /// Threads with outbox rows from before the restart, not recovered yet, oldest first: in a
    /// fixed order, so a restart replays the same way every time.
    pending: Mutex<Vec<ThreadId>>,
    /// Threads with queued messages at startup, which may be due to go, oldest first.
    queued: Mutex<Vec<ThreadId>>,
}

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What became of a delivery.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Delivered {
    Yes,
    /// Failed, or not known to have arrived: marked for Retry or Discard.
    Failed,
    /// The backend was busy with work of its own and took nothing; see the module docs.
    Busy,
}

/// A queued message that came back from the backend unsent: its transcript item and outbox row,
/// and whether it may already have arrived.
#[derive(Debug, Clone)]
struct Linked {
    item: TurnItem,
    outbound: Outbound,
    maybe_received: bool,
}

impl Linked {
    /// The link of a queued message, if it has one. One whose message or bytes are gone can't
    /// go: it would go without what it was sent with.
    fn of(queued: &Queued) -> Result<Option<Self>, RpcError> {
        match (&queued.message.item, queued.linked.clone()) {
            (None, _) => Ok(None),
            (Some(_), Some((item, outbound))) => Ok(Some(Self {
                item,
                outbound,
                maybe_received: queued.message.maybe_received,
            })),
            (Some(_), None) => Err(RpcError::new(
                ErrorCode::BadRequest,
                "This message lost what was sent with it. Remove it and send it again.",
            )),
        }
    }
}

impl Parts {
    /// The composer's state for a store that may hold deliveries from before a restart.
    pub(super) fn new(store: &crate::store::Store) -> Result<Self, crate::store::StoreError> {
        let parts = Parts::default();
        *parts.pending.lock().unwrap_or_else(PoisonError::into_inner) =
            store.outbox_threads()?.into_iter().collect();
        *locked(&parts.queued) = store.queued_threads()?.into_iter().collect();
        Ok(parts)
    }
}

/// One async lock per thread, held across backend calls; see the module docs.
#[derive(Default)]
struct Gates(Mutex<HashMap<ThreadId, Arc<tokio::sync::Mutex<()>>>>);

impl Gates {
    async fn enter(&self, thread: &ThreadId) -> OwnedMutexGuard<()> {
        let gate = {
            let mut gates = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            gates.entry(thread.clone()).or_default().clone()
        };
        gate.lock_owned().await
    }
}

/// How a message asks to go.
#[derive(Debug, Clone)]
enum Admit {
    /// A new message from the user, admitted only if the sidebar's `check` passes (not to an
    /// archived thread; a resume only of the run the client saw stop).
    New {
        request: RequestId,
        delivery: Delivery,
        check: crate::manage::Admit,
    },
    /// A queued message the user sends now: steered into a running run, or starting one.
    SendNow { request: RequestId, id: QueuedId },
    /// The queue's next message, sent only when the thread is idle.
    Drain { id: QueuedId, slot: bool },
}

/// What the daemon did with a message.
#[derive(Debug, Clone)]
enum Admitted {
    Queued(QueuedId),
    Run {
        run: RunId,
        item: TurnItemId,
    },
    Steered,
    /// The thread was busy; the queued message waits.
    Held,
}

impl Admitted {
    fn reply(&self) -> Reply {
        match self {
            Admitted::Queued(id) => Reply::MessageQueued { id: id.clone() },
            Admitted::Run { run, item } => Reply::MessageSent {
                run: run.clone(),
                item: item.clone(),
            },
            Admitted::Steered | Admitted::Held => Reply::Accepted,
        }
    }
}

/// The folders a sent message named, from what its transcript shows (`docs/`).
fn folders_of(attachments: &[AttachmentMeta]) -> Vec<String> {
    attachments
        .iter()
        .filter(|meta| meta.kind == ftll_protocol::AttachmentKind::Path)
        .map(|meta| meta.name.trim_end_matches('/').to_owned())
        .collect()
}

/// How long a run stands in for backend work no news of comes; see `Orchestrator::stand_in`.
const STAND_IN_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);

fn conflict(message: &str) -> RpcError {
    RpcError::new(ErrorCode::Conflict, message)
}

fn unsupported(backend: &str, what: &str) -> RpcError {
    RpcError::new(ErrorCode::Unsupported, format!("{backend} can't {what}"))
}

fn gone(id: &QueuedId) -> RpcError {
    RpcError::new(
        ErrorCode::NotFound,
        format!("queued message {id} was already sent or removed"),
    )
}

/// The event for the context the session filled at its last model call.
pub(super) fn usage(thread: ThreadId, context_tokens: u64) -> Event {
    Event::ThreadUsage {
        thread,
        usage: Usage {
            context_tokens,
            context_window: None,
        },
    }
}

/// Why a message from before a restart waits undelivered: its run was stopped.
const STOPPED: &str = "Stopped before it was known to reach the agent";

/// A message the backend admitted never reached the agent: undelivered again, with Retry and
/// Discard.
pub(super) fn not_taken(
    inner: &Inner,
    thread: ThreadId,
    message: &MessageRef,
    error: String,
    withdrawn: bool,
) -> Result<Option<Event>, RpcError> {
    let item = inner.store.sent_item(&thread, &message.0).map_err(internal)?;
    Ok(item.map(|item| Event::DeliveryFailed {
        thread,
        item,
        error,
        refused: withdrawn,
    }))
}

/// A replay and any steers admitted while its outcome is still unknown.
/// Their transcript items stay visible on the interrupted run until publication.
pub(super) struct Replay {
    pub owner: RunId,
    pub prompt: TurnItemId,
    pub steers: Vec<TurnItemId>,
}

impl Replay {
    fn new(owner: RunId, prompt: TurnItemId) -> Self {
        Self {
            owner,
            prompt,
            steers: Vec::new(),
        }
    }
}

/// Puts the message `item` in `run`, the run it is sent in now, which its answer belongs to.
fn move_to_run(inner: &mut Inner, live: &Live, item: &TurnItemId, run: &RunId) -> Result<(), RpcError> {
    if let Some(replay) = inner.reserved.get_mut(run) {
        replay.steers.push(item.clone());
        return Ok(());
    }
    // The read can settle before the send returns. A suppressed replay
    // never started a run to move this steer into.
    if !inner.store.published(run).map_err(internal)? {
        return Ok(());
    }
    if let Some(mut message) = inner.store.item(item).map_err(internal)?
        && message.run.as_ref() != Some(run)
    {
        message.run = Some(run.clone());
        let batch = Batch {
            events: vec![Event::ItemUpserted { item: message }],
            ..Batch::default()
        };
        inner.commit(live, batch)?;
    }
    Ok(())
}

enum Work {
    Command {
        command: QueuedCommand,
        queued: Option<QueuedId>,
    },
    Idle(RunId),
    Candidate(RunId),
}

enum Recovery {
    Obsolete,
    Waiting,
    Send { started: bool, run: RunId },
}

fn queue_command(
    inner: &mut Inner,
    live: &Live,
    thread: ThreadId,
    request: Option<RequestId>,
    command: QueuedCommand,
    queued: Option<QueuedId>,
) -> Outcome {
    let mut events = Vec::new();
    let id = if let Some(id) = queued {
        if inner.slots.waiting(&id) {
            return Ok(Reply::MessageQueued { id });
        }
        id
    } else {
        let text = match &command {
            QueuedCommand::Slash { name, arguments } => format!("/{name} {arguments}").trim_end().to_owned(),
            QueuedCommand::Compact => "/compact".into(),
        };
        let id = queue::new_id();
        events.push(Event::QueueAdded {
            thread: thread.clone(),
            message: QueuedMessage {
                login: None,
                id: id.clone(),
                text,
                command: Some(command),
                attachments: vec![],
                returned: false,
                item: None,
                error: None,
                maybe_received: false,
                waiting_for_slot: false,
            },
        });
        id
    };
    events.push(Event::QueueWaiting {
        thread,
        id: id.clone(),
    });
    let reply = Reply::MessageQueued { id };
    inner.commit(
        live,
        Batch {
            events,
            receipt: request.map(|r| (r, reply.clone())),
            ..Batch::default()
        },
    )?;
    Ok(reply)
}

fn returned_message(item: TurnItem, maybe_received: bool) -> Option<QueuedMessage> {
    let TurnItemBody::UserMessage { text, attachments } = item.body else {
        return None;
    };
    Some(QueuedMessage {
        login: None,
        id: queue::new_id(),
        text,
        attachments,
        returned: true,
        maybe_received,
        item: Some(item.id),
        error: None,
        command: None,
        waiting_for_slot: false,
    })
}

fn defer_deliveries(
    inner: &mut Inner,
    live: &Live,
    thread: &ThreadId,
    items: impl DoubleEndedIterator<Item = TurnItemId>,
    replay: bool,
    retry: Option<RequestId>,
) -> Result<(), RpcError> {
    let mut events = Vec::new();
    for id in items.rev() {
        let message = inner
            .store
            .item(&id)
            .map_err(internal)?
            .and_then(|item| returned_message(item, replay))
            .ok_or_else(|| not_found(format!("message {id}")))?;
        events.push(Event::QueueReturned {
            thread: thread.clone(),
            message,
        });
    }
    if let Some(Event::QueueReturned { message, .. }) = events.last() {
        events.push(Event::QueueWaiting {
            thread: thread.clone(),
            id: message.id.clone(),
        });
    }
    inner.commit(
        live,
        Batch {
            events,
            receipt: retry.map(|r| (r, Reply::Accepted)),
            ..Batch::default()
        },
    )?;
    Ok(())
}

/// Replaying a prompt that already has output must leave that output and its
/// prompt together until the backend tells us whether another run is needed.
/// Retry's receipt and the change to its outbox row must survive another crash.
fn start_delivery(
    inner: &mut Inner,
    live: &Live,
    row: &Outbound,
    replay: bool,
    retry: Option<RequestId>,
) -> Result<RunId, RpcError> {
    let mut run = threads::new_run(row.thread.clone(), now());
    run.login.clone_from(&row.login);
    let id = run.id.clone();
    let owner = if replay {
        inner
            .store
            .shown_run(&row.thread, &row.message)
            .map_err(internal)?
    } else {
        None
    };
    let mut batch = Batch::default();
    if owner.is_none() {
        batch.events = delivery_events(inner, run, std::iter::once(&row.item))?;
    }
    if let Some(request) = retry {
        batch.events.push(Event::DeliveryRetrying {
            thread: row.thread.clone(),
            item: row.item.clone(),
        });
        batch.receipt = Some((request, Reply::Accepted));
    }
    if !batch.events.is_empty() {
        inner.commit(live, batch)?;
    }
    if let Some(owner) = owner {
        inner
            .reserved
            .insert(id.clone(), Replay::new(owner, row.item.clone()));
    }
    inner.active.insert(row.thread.clone(), id.clone());
    Ok(id)
}

fn delivery_events<'a>(
    inner: &Inner,
    run: ftll_protocol::Run,
    prompts: impl Iterator<Item = &'a TurnItemId>,
) -> Result<Vec<Event>, RpcError> {
    let id = run.id.clone();
    let mut events = vec![Event::RunStarted { run }];
    for prompt in prompts {
        if let Some(mut item) = inner.store.item(prompt).map_err(internal)? {
            item.run = Some(id.clone());
            events.push(Event::ItemUpserted { item });
        }
    }
    Ok(events)
}

/// Publish the reserved run and move its prompt in the same transaction.
pub(super) fn publish_replay(
    inner: &mut Inner,
    live: &Live,
    thread: &ThreadId,
    id: &RunId,
) -> Result<(), RpcError> {
    let Some(replay) = inner.reserved.get(id) else {
        return Ok(());
    };
    let mut run = threads::new_run(thread.clone(), now());
    run.id = id.clone();
    run.login = inner.store.outbound_login(&replay.prompt).map_err(internal)?;
    let prompts = std::iter::once(&replay.prompt).chain(&replay.steers);
    let events = delivery_events(inner, run, prompts)?;
    inner.commit(
        live,
        Batch {
            events,
            ..Batch::default()
        },
    )?;
    inner.reserved.remove(id);
    Ok(())
}

/// Whether `thread` has messages waiting to go once its run ends with `outcome`.
pub(super) fn drains(inner: &Inner, thread: &ThreadId, outcome: &RunOutcome) -> bool {
    queue::drains_after(outcome) && inner.store.queue(thread).is_ok_and(|q| !q.is_empty())
}

/// Whether the queue is about to send its head: the last run completed and nothing holds it.
fn draining(inner: &Inner, thread: &ThreadId, queued: &[QueuedMessage]) -> Result<bool, RpcError> {
    let Some(head) = queued.first() else {
        return Ok(false);
    };
    let last = inner.store.last_run_status(thread).map_err(internal)?;
    Ok(head.error.is_none() && last == Some(RunStatus::Completed))
}

impl<B: Backend> Orchestrator<B> {
    async fn thread_and_project(&self, thread: &ThreadId) -> Result<(Thread, Project), RpcError> {
        let thread = thread.clone();
        self.read(move |store| {
            let found = store
                .thread(&thread)
                .map_err(internal)?
                .ok_or_else(|| not_found(format!("thread {thread}")))?;
            let project = store
                .project(&found.project)
                .map_err(internal)?
                .ok_or_else(|| not_found(format!("project {}", found.project)))?;
            Ok((found, project))
        })
        .await
    }

    async fn project_path(&self, project: ProjectId) -> Result<String, RpcError> {
        self.read(move |store| {
            store
                .project(&project)
                .map_err(internal)?
                .map(|p| p.path)
                .ok_or_else(|| not_found(format!("project {project}")))
        })
        .await
    }

    async fn require_idle(&self, thread: &ThreadId, what: &'static str) -> Result<(), RpcError> {
        let thread = thread.clone();
        let running = self
            .with(move |inner, _| inner.active.contains_key(&thread))
            .await;
        if running {
            return Err(conflict(&format!(
                "{what} waits until the agent finishes; stop it or wait"
            )));
        }
        Ok(())
    }

    // Thread transfer (H9)
    /// Takes the thread's gate, as every composer command does, so a move's freeze and a message's
    /// admission happen one after the other.
    pub(crate) async fn enter_thread(&self, thread: &ThreadId) -> OwnedMutexGuard<()> {
        self.enter(thread).await
    }

    /// Takes the thread's gate, recovering its deliveries from before a restart first.
    async fn enter(&self, thread: &ThreadId) -> OwnedMutexGuard<()> {
        self.watch_slots();
        let gate = self.composer.gates.enter(thread).await;
        let due = {
            let mut pending = locked(&self.composer.pending);
            let at = pending.iter().position(|t| t == thread);
            at.map(|at| pending.remove(at)).is_some()
        };
        if due {
            self.recover_locked(thread).await;
        }
        gate
    }

    /// Puts messages the backend didn't take back at the head of the queue, in order, and checks
    /// the queue once the gate is free; see the module docs. The caller holds the gate.
    async fn return_to_queue(&self, thread: &ThreadId, items: Vec<TurnItemId>, maybe_received: bool) {
        let owner = thread.clone();
        let returned = self
            .with(move |inner, live| {
                let mut events = Vec::new();
                let mut doubtful = Vec::new();
                // Each goes to the head, so the last goes first.
                for item in items.into_iter().rev() {
                    let Some(found) = inner.store.item(&item).map_err(internal)? else {
                        continue;
                    };
                    if maybe_received && let Some((row, _)) = inner.store.outbound(&item).map_err(internal)? {
                        doubtful.push((row.session, row.message));
                    }
                    let Some(message) = returned_message(found, maybe_received) else {
                        continue;
                    };
                    events.push(Event::QueueReturned {
                        thread: owner.clone(),
                        message,
                    });
                }
                let batch = Batch {
                    events,
                    ..Batch::default()
                };
                inner.commit(live, batch)?;
                Ok::<_, RpcError>(doubtful)
            })
            .await;
        match returned {
            // Sent before, perhaps received: the backend may hold them, where anything waking the
            // session would run them behind the queue's back. Taken back; the queue sends them.
            Ok(doubtful) => {
                for (session, message) in doubtful {
                    self.take_back(&session, message).await;
                }
            }
            Err(error) => tracing::error!(%error, "could not put an unsent message back in the queue"),
        }
        // The backend's run may already have ended, before this came back; then nothing else
        // would send it.
        if let Some(me) = self.me.upgrade() {
            tokio::spawn(me.drain_if_due(thread.clone()));
        }
    }

    /// Sends the queue's head if the thread is idle after a completed run, as when a run ends.
    /// Boxed: sending can return a message to the queue, which checks again.
    pub(super) fn drain_if_due(
        self: Arc<Self>,
        thread: ThreadId,
    ) -> Pin<Box<dyn Future<Output = ()> + Send>> {
        Box::pin(async move {
            let _gate = self.enter(&thread).await;
            let owner = thread.clone();
            let due = self
                .with(move |inner, _| {
                    !inner.active.contains_key(&owner)
                        && inner.store.last_run_status(&owner).ok().flatten() == Some(RunStatus::Completed)
                })
                .await;
            if due {
                self.drain_locked(&thread).await;
            }
        })
    }

    /// A message the sidebar sends for the user (`thread.resume`), admitted only if `check` passes,
    /// and queued as a message would be.
    pub(super) async fn send_checked(
        &self,
        request: RequestId,
        thread: ThreadId,
        text: String,
        check: crate::manage::Admit,
    ) -> Outcome {
        let _gate = self.enter(&thread).await;
        self.ready_to_send(&thread).await?;
        let admitted = self
            .admit(
                &thread,
                text,
                Vec::new(),
                Admit::New {
                    request,
                    delivery: Delivery::Queue,
                    check,
                },
                None,
            )
            .await?;
        if matches!(admitted, Admitted::Queued(_)) {
            self.drain_locked(&thread).await;
        }
        Ok(admitted.reply())
    }

    pub(super) async fn handle_composer(&self, request: RequestId, command: Command) -> Outcome {
        match command {
            Command::MessageSend {
                thread,
                text,
                attachments,
                delivery,
            } => {
                attachments::check(&text, &attachments)?;
                // `$` skills (U6): only a backend that loads skills takes them.
                let skills = attachments.iter().any(|a| matches!(a, Attachment::Skill { .. }));
                if skills && !self.backend()?.capabilities().skills {
                    return Err(RpcError::new(
                        ErrorCode::Unsupported,
                        "this machine's agent can't load skills",
                    ));
                }
                let _gate = self.enter(&thread).await;
                self.ready_to_send(&thread).await?;
                let admitted = self
                    .admit(
                        &thread,
                        text,
                        attachments,
                        Admit::New {
                            request,
                            delivery,
                            check: crate::manage::Admit::Message,
                        },
                        None,
                    )
                    .await?;
                if matches!(admitted, Admitted::Queued(_)) {
                    // Idle behind a queue about to send: send its head now, in order.
                    self.drain_locked(&thread).await;
                }
                Ok(admitted.reply())
            }
            Command::ModelList { project } => {
                let path = self.project_path(project).await?;
                let models = self.backend()?.models(&path).await.map_err(backend_error)?;
                Ok(Reply::Models {
                    models: models.models,
                    default: models.default,
                })
            }
            Command::SlashCommandList { project } => {
                let path = self.project_path(project).await?;
                let backend = self.backend()?;
                if !backend.capabilities().slash_commands {
                    return Ok(Reply::SlashCommands { commands: Vec::new() });
                }
                let mut commands = backend.commands(&path).await.map_err(backend_error)?;
                if !backend.capabilities().persistent_goals {
                    commands.retain(|c| c.name != "goal" || c.skill.is_some());
                }
                Ok(Reply::SlashCommands { commands })
            }
            // Usage limits (U6)
            Command::UsageLimits { project } => {
                let path = self.project_path(project).await?;
                let backend = self.backend()?;
                if !backend.capabilities().usage_limits {
                    return Ok(Reply::UsageLimits { limits: None });
                }
                let limits = backend.usage_limits(&path).await.map_err(backend_error)?;
                Ok(Reply::UsageLimits { limits })
            }
            Command::FileSearch {
                project,
                query,
                limit,
            } => {
                // Files panel: the one index per checkout, which Go to file searches too.
                let root = self
                    .files_root(&ftll_protocol::files::Scope::Project(project))
                    .await?;
                let limit = limit.clamp(1, ftll_protocol::files::MAX_FOUND) as usize;
                let files = self.files_find_in(&root, query, limit).await?;
                Ok(Reply::Files { files })
            }
            Command::ThreadConfigure {
                thread,
                model,
                variant,
            } => {
                let _gate = self.enter(&thread).await;
                let session = self.session(&thread).await?;
                crate::credentials::dispatch::check_model(model.as_deref())?;
                let mut selected = self.thread(&thread).await?;
                let _changing = (selected.login.revision > 0)
                    .then(|| self.change_login(&thread))
                    .transpose()?;
                selected.model.clone_from(&model);
                selected.variant.clone_from(&variant);
                if selected.login.revision > 0 {
                    if model.is_none() {
                        return Err(conflict("Choose a model to restore the machine login."));
                    }
                    self.require_idle(&thread, "Changing the model").await?;
                    self.bind_login(&selected, &session, None, false).await?;
                } else {
                    let config = SessionConfig {
                        model: model.clone(),
                        variant: variant.clone(),
                    };
                    self.backend()?
                        .configure(&session, ftll_backend::SessionUpdate::Model(config))
                        .await
                        .map_err(backend_error)?;
                }
                self.with(move |inner, live| {
                    // Model switch (U6): a thread already under way says where it switched. The
                    // session stays, so the new model gets the whole conversation.
                    let before = inner
                        .store
                        .thread(&thread)
                        .map_err(internal)?
                        .and_then(|t| t.model);
                    let mut events = Vec::new();
                    if let (Some(from), Some(to)) = (&before, &model)
                        && from != to
                        && match inner.ordinals.get(&thread) {
                            Some(next) => *next,
                            None => inner.store.next_ordinal(&thread).map_err(internal)?,
                        } > 0
                    {
                        let now = now();
                        events.push(Event::ItemUpserted {
                            item: TurnItem {
                                id: threads::new_item_id(),
                                thread: thread.clone(),
                                run: None,
                                ordinal: inner.next_ordinal(&thread)?,
                                status: ItemStatus::Completed,
                                body: TurnItemBody::SystemNotice {
                                    message: format!(
                                        "Switched from {from} to {to}. The agent keeps the conversation."
                                    ),
                                },
                                parent: None,
                                started_at: Some(now),
                                ended_at: Some(now),
                            },
                        });
                    }
                    events.push(Event::ThreadConfigured {
                        thread,
                        model,
                        variant,
                    });
                    let batch = Batch {
                        events,
                        receipt: Some((request, Reply::Accepted)),
                        ..Batch::default()
                    };
                    inner.commit(live, batch)?;
                    Ok(Reply::Accepted)
                })
                .await
            }
            // N2: this read never holds a thread's send gate across model I/O.
            Command::ThreadSuggest { thread, run } => {
                let backend = self.backend()?;
                if !backend.capabilities().generate_text {
                    return Err(unsupported(backend.id(), "suggest a next prompt"));
                }
                let _using = self.read_login(&thread).await;
                let session = self.session(&thread).await?;
                let selected = self.thread(&thread).await?;
                if !self
                    .read(move |store| store.latest_completed(&thread, &run))
                    .await
                    .map_err(internal)?
                {
                    return Ok(Reply::Suggestion { text: None });
                }
                self.generation_login(&selected, &session).await?;
                let prompt = concat!(
                    "Predict one short next message the user might type in this conversation. ",
                    "Write only the user's words, in their language, under 160 characters. ",
                    "Never suggest permission, approval, or a slash command. If the task is finished ",
                    "or there is no clear next step, return NONE.",
                );
                let generated = tokio::time::timeout(
                    std::time::Duration::from_secs(15),
                    backend.generate_text(&session, prompt, None),
                )
                .await;
                let text = match generated {
                    Ok(Ok(reply)) => {
                        let line = reply.text.trim().trim_matches('"').trim();
                        (!line.is_empty()
                            && !line.eq_ignore_ascii_case("NONE")
                            && !line.starts_with('/')
                            && !line.chars().any(char::is_control)
                            && line.chars().count() <= 160)
                            .then(|| line.to_owned())
                    }
                    _ => None,
                };
                Ok(Reply::Suggestion { text })
            }
            Command::ThreadCompact { thread } => {
                let _gate = self.enter(&thread).await;
                self.compact(request, thread, None).await
            }
            Command::ThreadClear { thread } => {
                let _gate = self.enter(&thread).await;
                self.clear(request, thread).await
            }
            Command::ThreadRewind { thread, item } => {
                let _gate = self.enter(&thread).await;
                self.rewind(request, thread, item).await
            }
            Command::SlashCommandRun {
                thread,
                name,
                arguments,
            } => {
                let _gate = self.enter(&thread).await;
                self.run_command(
                    Some(request),
                    thread,
                    QueuedCommand::Slash { name, arguments },
                    None,
                    None,
                )
                .await
            }
            Command::QueueSendNow { thread, id } => {
                let _gate = self.enter(&thread).await;
                let queued = id.clone();
                let found = self
                    .read(move |store| store.queued(&queued))
                    .await
                    .map_err(internal)?;
                let Some(queued) = found.filter(|q| q.thread == thread) else {
                    return Err(gone(&id));
                };
                if let Some(command) = queued.message.command {
                    return self
                        .run_command(Some(request), thread, command, Some(id), None)
                        .await;
                }
                let linked = Linked::of(&queued)?;
                let admitted = self
                    .admit(
                        &thread,
                        queued.message.text,
                        queued.attachments,
                        Admit::SendNow { request, id },
                        linked,
                    )
                    .await?;
                Ok(admitted.reply())
            }
            Command::DeliveryRetry { thread, item } => {
                let _gate = self.enter(&thread).await;
                self.retry_delivery(request, thread, item).await
            }
            Command::DeliveryDiscard { thread, item } => {
                let _gate = self.enter(&thread).await;
                self.discard_delivery(request, thread, item).await
            }
            Command::AttachmentRead {
                thread,
                item,
                position,
            } => {
                let wanted = item.clone();
                let found = self
                    .read(move |store| {
                        let owned = store.item(&wanted)?.is_some_and(|i| i.thread == thread);
                        if !owned {
                            return Ok(None);
                        }
                        store.attachment(&wanted, position)
                    })
                    .await
                    .map_err(internal)?;
                found
                    .map(|attachment| Reply::Attachment { attachment })
                    .ok_or_else(|| not_found(format!("attachment {position} of {item}")))
            }
            Command::QueueUpdate { thread, id, text } => {
                attachments::check(&text, &[])?;
                let queued = id.clone();
                let found = self
                    .read(move |store| store.queued(&queued))
                    .await
                    .map_err(internal)?;
                if found.as_ref().is_some_and(|q| q.message.command.is_some()) {
                    return Err(conflict(
                        "Remove the queued command and run it again to change it.",
                    ));
                }
                if found.is_some_and(|q| q.message.maybe_received) {
                    // It goes with the id it may already have arrived with, so the backend would
                    // keep the first text.
                    return Err(conflict(
                        "This may already have reached the agent, so it can't be changed. Send it as it is or remove it.",
                    ));
                }
                let event = Event::QueueUpdated {
                    thread: thread.clone(),
                    id: id.clone(),
                    text,
                };
                self.change_queue(request, thread, id, vec![event]).await
            }
            Command::QueueRemove { thread, id } => {
                let queued = id.clone();
                let found = self
                    .read(move |store| store.queued(&queued))
                    .await
                    .map_err(internal)?;
                let removed = Event::QueueRemoved {
                    thread: thread.clone(),
                    id: id.clone(),
                };
                // One back from the backend: if it may have arrived, it stays in the transcript,
                // discarded, beside whatever it caused, and is taken back from the backend if it
                // waits there; if it never did, its item goes too.
                let maybe_there = found.as_ref().and_then(|q| {
                    q.message
                        .maybe_received
                        .then(|| {
                            q.linked
                                .as_ref()
                                .map(|(_, row)| (row.session.clone(), row.message.clone()))
                        })
                        .flatten()
                });
                let events =
                    match found.and_then(|q| q.message.item.map(|item| (item, q.message.maybe_received))) {
                        Some((item, true)) => vec![
                            Event::DeliveryDiscarded {
                                thread: thread.clone(),
                                item,
                            },
                            removed,
                        ],
                        Some((item, false)) => vec![
                            removed,
                            Event::ItemWithdrawn {
                                thread: thread.clone(),
                                item,
                            },
                        ],
                        None => vec![removed],
                    };
                let reply = self.change_queue(request, thread, id, events).await?;
                if let Some((session, message)) = maybe_there {
                    self.take_back(&session, message).await;
                }
                Ok(reply)
            }
            Command::QueueMove { thread, id, to } => {
                let event = Event::QueueMoved {
                    thread: thread.clone(),
                    id: id.clone(),
                    to,
                };
                self.change_queue(request, thread, id, vec![event]).await
            }
            other => Err(RpcError::new(
                ErrorCode::Internal,
                format!("not a composer command: {other:?}"),
            )),
        }
    }

    /// Edits, moves or removes a waiting message. A message already on its way is gone from the
    /// queue, so this fails for it. An edit that unblocks a draining queue lets it go on.
    async fn change_queue(
        &self,
        request: RequestId,
        thread: ThreadId,
        id: QueuedId,
        events: Vec<Event>,
    ) -> Outcome {
        let _gate = self.enter(&thread).await;
        let owner = thread.clone();
        let resume = self
            .with(move |inner, live| {
                let queued = inner.store.queue(&owner).map_err(internal)?;
                let Some(entry) = queued.iter().find(|m| m.id == id) else {
                    return Err(gone(&id));
                };
                let mut events = events;
                if entry.waiting_for_slot
                    && queued.first() == Some(entry)
                    && events.iter().any(|e| matches!(e, Event::QueueRemoved { .. }))
                    && let Some(next) = queued.get(1)
                    && !next.waiting_for_slot
                    && next.error.is_none()
                {
                    events.push(Event::QueueWaiting {
                        thread: owner.clone(),
                        id: next.id.clone(),
                    });
                }
                let batch = Batch {
                    events,
                    receipt: Some((request, Reply::Accepted)),
                    ..Batch::default()
                };
                inner.commit(live, batch)?;
                let queued = inner.store.queue(&owner).map_err(internal)?;
                Ok(!inner.active.contains_key(&owner) && draining(inner, &owner, &queued)?)
            })
            .await?;
        if resume {
            self.drain_locked(&thread).await;
        }
        Ok(Reply::Accepted)
    }

    async fn admit_with_login<T: Send + 'static>(
        &self,
        thread: &Thread,
        commit: impl FnOnce(&mut Inner, &Live) -> Result<T, RpcError> + Send + 'static,
    ) -> Result<T, RpcError> {
        self.with_login(thread, self.with(commit)).await
    }

    /// Decides, commits and sends one message; see the module docs. The caller holds the gate.
    async fn admit(
        &self,
        thread: &ThreadId,
        text: String,
        files: Vec<Attachment>,
        how: Admit,
        linked: Option<Linked>,
    ) -> Result<Admitted, RpcError> {
        // Loadouts: a run waits while OpenCode restarts for new config, never the other way round:
        // held from before the run is recorded until the backend has it.
        let _admitted = self.gate.admit().await;
        // Thread transfer (H9): under the thread's gate, so a freeze can't slip past a message.
        self.transfer.refuse(thread)?;
        let (stored, project) = self.thread_and_project(thread).await?;
        // Resolved now even for a message that will queue, so a bad path fails while the user is
        // still looking; resolved again when it goes, from what's on disk then.
        let resolved = attachments::resolve_off_thread(project.path, files.clone()).await?;
        let session = self.session(thread).await?;
        let backend = self.backend()?;
        let (steer, backend_id) = (backend.capabilities().steer, backend.id());
        // A message back from the backend unsent goes with the id it was to go with, as a replay if
        // it may have arrived, unless the session changed meanwhile (a `/clear`): the new one has
        // never seen it.
        // After a `/clear`, it goes as a new message of the new session, after the clear, and the
        // original stays in the old one: discarded if it may have arrived, withdrawn if not.
        let (linked, moved) = match linked {
            Some(linked) if linked.outbound.session == session => (Some(linked), None),
            moved => (None, moved),
        };
        // One that may have arrived keeps its id, so the backend takes it once; one that never
        // did gets a new one, in the backend's order of now, after the work that went meanwhile.
        let (message, replay) = match &linked {
            Some(linked) if linked.maybe_received => (MessageRef(linked.outbound.message.clone()), true),
            _ => (backend.new_message_ref(), false),
        };
        // A queued message shows what the user attached; a sent one shows what went, in the order
        // its bytes are kept, so `attachment.read` positions line up.
        let queued_metas: Vec<AttachmentMeta> = files.iter().map(Attachment::meta).collect();
        let sent_metas = resolved.metas();
        let (owner, said, kept, session_used, message_id) = (
            thread.clone(),
            text.clone(),
            resolved.clone(),
            session.clone(),
            message.0.clone(),
        );
        let selected = stored.clone();
        let (admitted, outbound) = self
            .admit_with_login(&stored, move |inner, live| {
                let thread = owner;
                let effective = inner.logins.effective(&selected);
                let active = inner.active.get(&thread).cloned();
                let queued = inner.store.queue(&thread).map_err(internal)?;
                let (receipt, dequeue) = match &how {
                    Admit::New {
                        request,
                        delivery,
                        check,
                    } => {
                        // Sidebar & thread management: under the lock the admission commits in.
                        check.check(&inner.store, &thread)?;
                        // Approvals: a Stop is still reaching the subagents the last run started.
                        if inner.allowed.stopping.contains_key(&thread) {
                            return Err(RpcError::new(
                                ErrorCode::Conflict,
                                "this thread is stopping its subagents; send again in a moment",
                            ));
                        }
                        let waits = match delivery {
                            Delivery::Queue => {
                                active.is_some()
                                    || queued.iter().any(|m| m.waiting_for_slot)
                                    || draining(inner, &thread, &queued)?
                            }
                            Delivery::Steer => false,
                            Delivery::FirstBefore { deadline } => {
                                if now() >= *deadline {
                                    return Err(RpcError::new(
                                        ErrorCode::Expired,
                                        "The brief arrived after its deadline.",
                                    ));
                                }
                                if active.is_some()
                                    || !queued.is_empty()
                                    || inner.store.last_run_status(&thread).map_err(internal)?.is_some()
                                {
                                    return Err(conflict("This thread has already started."));
                                }
                                false
                            }
                        };
                        let slot = active.is_none() && !waits && inner.needs_slot(None);
                        if slot && matches!(delivery, Delivery::FirstBefore { .. }) {
                            return Err(RpcError::new(
                                ErrorCode::NoThreadSlot,
                                "Waiting for a free thread slot.",
                            ));
                        }
                        if waits || slot {
                            let entry = QueuedMessage {
                                login: effective,
                                waiting_for_slot: false,
                                command: None,
                                id: queue::new_id(),
                                text: said,
                                attachments: queued_metas,
                                error: None,
                                returned: false,
                                maybe_received: false,
                                item: None,
                            };
                            let id = entry.id.clone();
                            let mut events = vec![Event::QueueAdded {
                                thread: thread.clone(),
                                message: entry,
                            }];
                            if slot {
                                events.push(Event::QueueWaiting {
                                    thread,
                                    id: id.clone(),
                                });
                            }
                            let batch = Batch {
                                queued: Some((id.clone(), files)),
                                events,
                                receipt: Some((request.clone(), Reply::MessageQueued { id: id.clone() })),
                                ..Batch::default()
                            };
                            inner.commit(live, batch)?;
                            return Ok((Admitted::Queued(id), None));
                        }
                        (Some(request.clone()), None)
                    }
                    Admit::SendNow { request, id } => {
                        if !queued.iter().any(|m| &m.id == id) {
                            return Err(gone(id));
                        }
                        (Some(request.clone()), Some(id.clone()))
                    }
                    Admit::Drain { id, slot } => {
                        if *slot {
                            if !queued.iter().any(|m| &m.id == id && m.waiting_for_slot) {
                                return Err(gone(id));
                            }
                        } else if queued.first().map(|m| &m.id) != Some(id) {
                            return Err(gone(id));
                        }
                        if active.is_some() {
                            return Ok((Admitted::Held, None));
                        }
                        (None, Some(id.clone()))
                    }
                };
                if active.is_none()
                    && let Some(id) = &dequeue
                    && inner.needs_slot(Some(id))
                {
                    if !queued.iter().any(|m| &m.id == id && m.waiting_for_slot) {
                        inner.commit(
                            live,
                            Batch {
                                events: vec![Event::QueueWaiting {
                                    thread,
                                    id: id.clone(),
                                }],
                                receipt: receipt.map(|r| (r, Reply::MessageQueued { id: id.clone() })),
                                ..Batch::default()
                            },
                        )?;
                    }
                    return Ok((Admitted::Queued(id.clone()), None));
                }
                let queued_login = dequeue
                    .as_ref()
                    .and_then(|id| queued.iter().find(|m| &m.id == id))
                    .and_then(|m| m.login.clone());
                let running_login = match &active {
                    Some(run) => inner.store.run_login(run).map_err(internal)?,
                    None => None,
                };
                if queued_login
                    .as_ref()
                    .is_some_and(|p| Some(p) != effective.as_ref())
                    || running_login
                        .as_ref()
                        .is_some_and(|p| Some(p) != effective.as_ref())
                {
                    return Err(conflict(
                        "The login changed. Restore it before sending this message.",
                    ));
                }
                let login = queued_login.or(running_login).or(effective);
                // A replay turned away by a busy backend can return through
                // the queue. Keep the same ownership rule on that path.
                let owner = if replay && active.is_none() {
                    inner.store.shown_run(&thread, &message_id).map_err(internal)?
                } else {
                    None
                };
                let (run, mut events) = match &active {
                    Some(run) => {
                        if !steer {
                            return Err(unsupported(
                                backend_id,
                                "take a message mid-run; queue it instead",
                            ));
                        }
                        (run.clone(), Vec::new())
                    }
                    None => {
                        let mut run = threads::new_run(thread.clone(), now());
                        run.login.clone_from(&login);
                        let id = run.id.clone();
                        (
                            id,
                            if owner.is_some() {
                                Vec::new()
                            } else {
                                vec![Event::RunStarted { run }]
                            },
                        )
                    }
                };
                let visible = inner.reserved.get(&run).map_or(&run, |replay| &replay.owner);
                // One back from the queue keeps its item and place, and joins the run it goes in
                // now, which its answer belongs to; an edit changes its text.
                let (item, prompt) = match linked {
                    Some(Linked {
                        mut item, outbound, ..
                    }) => {
                        if owner.is_none() {
                            item.run = Some(visible.clone());
                        }
                        let folders = match &mut item.body {
                            TurnItemBody::UserMessage { text, attachments } => {
                                text.clone_from(&said);
                                folders_of(attachments)
                            }
                            _ => Vec::new(),
                        };
                        let resolved = attachments::Resolved {
                            files: Vec::new(),
                            folders,
                        };
                        let prompt = OutboundPrompt {
                            text: resolved.prompt_text(&said),
                            attachments: outbound.prompt.attachments,
                        };
                        (item, prompt)
                    }
                    None => {
                        let (metas, prompt) = match &moved {
                            Some(Linked { item, outbound, .. }) => {
                                let metas = match &item.body {
                                    TurnItemBody::UserMessage { attachments, .. } => attachments.clone(),
                                    _ => Vec::new(),
                                };
                                let resolved = attachments::Resolved {
                                    files: Vec::new(),
                                    folders: folders_of(&metas),
                                };
                                let prompt = OutboundPrompt {
                                    text: resolved.prompt_text(&said),
                                    attachments: outbound.prompt.attachments.clone(),
                                };
                                (metas, prompt)
                            }
                            None => {
                                let prompt = OutboundPrompt {
                                    text: kept.prompt_text(&said),
                                    attachments: kept.files,
                                };
                                (sent_metas, prompt)
                            }
                        };
                        let now = now();
                        let item = TurnItem {
                            id: threads::new_item_id(),
                            thread: thread.clone(),
                            run: Some(visible.clone()),
                            ordinal: inner.next_ordinal(&thread)?,
                            status: ItemStatus::Completed,
                            body: TurnItemBody::UserMessage {
                                text: said.clone(),
                                attachments: metas,
                            },
                            parent: None,
                            started_at: Some(now),
                            ended_at: Some(now),
                        };
                        (item, prompt)
                    }
                };
                let admitted = match &active {
                    Some(_) => Admitted::Steered,
                    None => Admitted::Run {
                        run: run.clone(),
                        item: item.id.clone(),
                    },
                };
                events.push(Event::ItemUpserted { item: item.clone() });
                if let Some(moved) = moved {
                    let (thread, item) = (thread.clone(), moved.item.id);
                    events.push(if moved.maybe_received {
                        Event::DeliveryDiscarded { thread, item }
                    } else {
                        Event::ItemWithdrawn { thread, item }
                    });
                }
                if let Some(id) = dequeue {
                    events.push(Event::QueueRemoved {
                        thread: thread.clone(),
                        id,
                    });
                }
                let outbound = Outbound {
                    login,
                    item: item.id,
                    thread: thread.clone(),
                    session: session_used,
                    message: message_id,
                    prompt,
                };
                let batch = Batch {
                    events,
                    receipt: receipt.map(|request| (request, admitted.reply())),
                    outbound: Some(outbound.clone()),
                    ..Batch::default()
                };
                inner.commit(live, batch)?;
                if let Some(owner) = owner {
                    inner
                        .reserved
                        .insert(run.clone(), Replay::new(owner, outbound.item.clone()));
                } else if let Some(replay) = inner.reserved.get_mut(&run) {
                    replay.steers.push(outbound.item.clone());
                }
                if active.is_none() {
                    inner.active.insert(thread, run.clone());
                }
                Ok((admitted, Some((outbound, run))))
            })
            .await?;
        if let Some((outbound, run)) = outbound {
            let item = outbound.item.clone();
            let started = matches!(admitted, Admitted::Run { .. });
            if self.deliver(outbound, run, started, replay).await == Delivered::Busy {
                self.return_to_queue(thread, vec![item], replay).await;
            }
        }
        Ok(admitted)
    }

    /// Hands an outbox message to the backend. Delivered, its row goes. Not delivered, or not
    /// known to be, the row stays, marked failed, for the user to retry with the same id or
    /// discard; the run it started ends failed, or the error is noted in the run it joined.
    async fn deliver(&self, outbound: Outbound, run: RunId, started_run: bool, replay: bool) -> Delivered {
        let message = MessageRef(outbound.message.clone());
        let prompt = Prompt {
            text: outbound.prompt.text.clone(),
            files: attachments::prompt_files(&outbound.prompt.attachments),
            // `$` skills (U6)
            skills: attachments::prompt_skills(&outbound.prompt.attachments),
            // Only a message joining a run the daemon holds steers; one that starts a run never
            // joins work the backend started on its own.
            intent: if started_run { Intent::Start } else { Intent::Steer },
            replay,
        };
        // The caller holds the loadouts gate (see `admit`).
        let sent = match (
            self.backend(),
            self.prepare_dispatch(
                &outbound.thread,
                &outbound.session,
                outbound.login.as_ref(),
                replay,
            )
            .await,
        ) {
            (Ok(backend), Ok(())) => backend.send(&outbound.session, &run, &message, prompt).await,
            (Err(error), _) => Err(BackendError::Other(error.message)),
            (_, Err(error)) => Err(error),
        };
        let (thread, item) = (outbound.thread.clone(), outbound.item.clone());
        match sent {
            Ok(_) => {
                let settled = self
                    .with({
                        let (thread, item, run) = (thread.clone(), item.clone(), run.clone());
                        move |inner, _| match inner.store.outbound(&item).map_err(internal)? {
                            // Kept until its run ends, in case the backend never takes it. (Failed
                            // already: the backend said it didn't take it after all.)
                            Some((_, None)) if inner.active.get(&thread) == Some(&run) => {
                                inner.store.sent(&item).map_err(internal)
                            }
                            // Its run is over: the backend took it.
                            Some((_, None)) => inner.store.delivered(&item).map_err(internal),
                            _ => Ok(()),
                        }
                    })
                    .await;
                if let Err(error) = settled {
                    tracing::error!(%error, "could not clear a delivered message from the outbox");
                }
                Delivered::Yes
            }
            Err(BackendError::Busy) => {
                // Nothing was sent. The run opened for it stands in for the backend's own work
                // until that shows; the caller puts the message back in the queue, where it goes
                // once that work completes.
                tracing::info!(item = %item, "the backend is busy; the message goes back to the queue");
                if started_run {
                    self.stand_in(thread, run).await;
                }
                Delivered::Busy
            }
            Err(error @ BackendError::InDoubt) => {
                // It may have arrived: unconfirmed, with Retry (same id, so not twice). The run
                // goes on; the backend ends it once it knows.
                self.mark_undelivered(thread, item, error.to_string(), false)
                    .await;
                Delivered::Failed
            }
            Err(error @ BackendError::Cancelled) => {
                // Stopped before it went out: not delivered (unless an earlier attempt may have
                // been), and the run ends on its own, as stopped.
                let message = format!("Not sent: {error}");
                self.mark_undelivered(thread, item, message, !replay).await;
                Delivered::Failed
            }
            Err(error) => {
                // A refusal of this attempt proves nothing about an earlier one that may have
                // arrived: only a message never sent before can be refused.
                let refused = matches!(error, BackendError::Refused(_)) && !replay;
                let message = backend_error(error).message;
                self.mark_undelivered(thread.clone(), item, message.clone(), refused)
                    .await;
                let run = self
                    .with({
                        let thread = thread.clone();
                        move |inner, _| inner.active.get(&thread).cloned()
                    })
                    .await;
                match run {
                    Some(run) if started_run => self.fail_run(thread, run, message).await,
                    _ => self.note_failure(thread, message).await,
                }
                Delivered::Failed
            }
        }
    }

    /// Keeps `run`, opened for a message the backend was too busy to take, as the run going until the
    /// backend's own work shows; see `Inner::unsent`. If that work showed already (`run` waits
    /// behind it, or waited while it ran), `run` ends now.
    async fn stand_in(&self, thread: ThreadId, run: RunId) {
        let (owner, stood) = (thread.clone(), run.clone());
        let result = self
            .with(move |inner, live| {
                let shown = inner.overtaken.contains(&run);
                if inner.active.get(&thread) == Some(&run) && !shown {
                    inner.unsent.insert(thread.clone(), run.clone());
                    return Ok(Some(true));
                }
                if inner.going(&thread, &run) {
                    let outcome = RunOutcome::Interrupted {
                        reason: super::STOOD_IN.into(),
                    };
                    let finish = super::finish_run(inner, &thread, &run, outcome).map_err(internal)?;
                    inner.commit(
                        live,
                        Batch {
                            events: finish,
                            ..Batch::default()
                        },
                    )?;
                    inner.ended(&thread, &run)?;
                    // Idle now: the queue it came back to may be due.
                    return Ok(Some(false));
                }
                Ok::<_, RpcError>(None)
            })
            .await;
        match result {
            Ok(Some(true)) => {
                if let Some(me) = self.me.upgrade() {
                    // The backend's work may never show (it died unseen with its server, say):
                    // then the run stops standing in after a while, and the queue goes on or holds
                    // by the last real run. If the backend is still busy, the message comes back.
                    tokio::spawn(async move {
                        tokio::time::sleep(STAND_IN_LIMIT).await;
                        me.end_stand_in(owner, stood).await;
                    });
                }
            }
            Ok(Some(false)) => {
                if let Some(me) = self.me.upgrade() {
                    tokio::spawn(me.drain_if_due(owner));
                }
            }
            Ok(None) => {}
            Err(error) => tracing::error!(%error, "could not hold a run for the backend's own work"),
        }
    }

    /// Ends `run` if it still stands in for the backend's own work; see [`Self::stand_in`].
    async fn end_stand_in(self: Arc<Self>, thread: ThreadId, run: RunId) {
        let owner = thread.clone();
        let ended = self
            .with(move |inner, live| {
                if inner.unsent.get(&owner) != Some(&run) || inner.active.get(&owner) != Some(&run) {
                    return Ok(false);
                }
                let outcome = RunOutcome::Interrupted {
                    reason: super::STOOD_IN.into(),
                };
                let finish = super::finish_run(inner, &owner, &run, outcome).map_err(internal)?;
                inner.commit(
                    live,
                    Batch {
                        events: finish,
                        ..Batch::default()
                    },
                )?;
                inner.ended(&owner, &run)?;
                Ok::<_, RpcError>(true)
            })
            .await;
        match ended {
            Ok(true) => self.drain_if_due(thread).await,
            Ok(false) => {}
            Err(error) => tracing::error!(%error, "could not end a run that stood in"),
        }
    }

    /// Marks an outbox row failed: `refused` when the backend said no, so it doesn't have it.
    async fn mark_undelivered(&self, thread: ThreadId, item: TurnItemId, error: String, refused: bool) {
        let marked = self
            .with(move |inner, live| {
                let batch = Batch {
                    events: vec![Event::DeliveryFailed {
                        thread,
                        item,
                        error,
                        refused,
                    }],
                    ..Batch::default()
                };
                inner.commit(live, batch).map(drop)
            })
            .await;
        if let Err(error) = marked {
            tracing::error!(%error, "could not mark a message undelivered");
        }
    }

    /// Recovers every thread with deliveries from before the restart; see the module docs. A
    /// thread the user reaches first is recovered by that command instead.
    pub async fn resume_outbox(self: Arc<Self>) {
        // Messages that may wait in the backend but aren't on their way (undelivered, or back in
        // the queue): the backend is asked to take them back, so nothing runs them unasked. What
        // was asked before the restart was forgotten with it.
        let doubtful = self
            .with(|inner, _| inner.store.doubtful_outbox())
            .await
            .unwrap_or_else(|error| {
                tracing::error!(%error, "could not read the outbox");
                Vec::new()
            });
        for (session, message) in doubtful {
            self.take_back(&session, message).await;
        }
        let threads: Vec<ThreadId> = self
            .composer
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .cloned()
            .collect();
        for thread in threads {
            let _gate = self.enter(&thread).await;
        }
        self.watch_slots();
        // A queue whose last run completed was due to send its head when the satellite stopped (a message
        // can come back to it just as a run ends). Stop and failure still hold it.
        let queued: Vec<ThreadId> = std::mem::take(&mut *locked(&self.composer.queued))
            .into_iter()
            .collect();
        for thread in queued {
            if self.thread(&thread).await.is_ok_and(|t| t.login.pin.is_some()) {
                self.wait_for_logins().await;
            }
            self.clone().drain_if_due(thread).await;
        }
    }

    /// Sends the thread's deliveries from before the restart, in order, each still wanted and for
    /// the thread's current session, each in a run it holds. The caller holds the gate.
    async fn recover_locked(&self, thread: &ThreadId) {
        // Messages of a run the user stopped: shown undelivered, with Retry, never sent again
        // unasked. They may have reached the backend.
        let owner = thread.clone();
        let stopped = self
            .with(move |inner, _| inner.store.stopped_outbox(&owner))
            .await
            .unwrap_or_else(|error| {
                tracing::error!(%error, "could not read the outbox");
                Vec::new()
            });
        for row in stopped {
            self.mark_undelivered(thread.clone(), row.item, STOPPED.into(), false)
                .await;
            // It may wait in the backend, where anything waking the session would run it.
            self.take_back(&row.session, row.message).await;
        }
        let owner = thread.clone();
        let rows = match self.with(move |inner, _| inner.store.outbox(&owner)).await {
            Ok(rows) => rows,
            Err(error) => return tracing::error!(%error, "could not read the outbox"),
        };
        if let Err(error) = self.backend() {
            // Nothing can send them, so they wait as undelivered, with Retry and Discard, rather
            // than in a run that can't end. They may have reached the backend before the restart.
            for row in rows {
                self.mark_undelivered(row.thread, row.item, error.message.clone(), false)
                    .await;
            }
            return;
        }
        if rows.iter().any(|row| row.login.is_some()) {
            self.wait_for_logins().await;
        }
        let ids = Arc::new(rows.iter().map(|row| row.item.clone()).collect::<Vec<_>>());
        let mut rows = rows.into_iter();
        while let Some(row) = rows.next() {
            let check = row.clone();
            let remaining = ids.clone();
            let at = remaining.len() - rows.len() - 1;
            let _admitted = self.gate.admit().await;
            let ready = self
                .with(move |inner, live| {
                    let wanted = inner.store.item(&check.item).map_err(internal)?.is_some();
                    let session = inner.store.session(&check.thread).map_err(internal)?;
                    if !wanted || session.as_ref() != Some(&check.session) {
                        inner.store.delivered(&check.item).map_err(internal)?;
                        return Ok(Recovery::Obsolete);
                    }
                    if let Some(run) = inner.active.get(&check.thread) {
                        return Ok(Recovery::Send {
                            started: false,
                            run: run.clone(),
                        });
                    }
                    if inner.needs_slot(None) {
                        let items = remaining[at..].iter().cloned();
                        defer_deliveries(inner, live, &check.thread, items, true, None)?;
                        return Ok(Recovery::Waiting);
                    }
                    let run = start_delivery(inner, live, &check, true, None)?;
                    Ok::<_, RpcError>(Recovery::Send { started: true, run })
                })
                .await;
            match ready {
                Ok(Recovery::Obsolete) => continue,
                Ok(Recovery::Send { started, run }) => {
                    tracing::info!(item = %row.item, "sending again a message the backend may not have");
                    let item = row.item.clone();
                    let delivered = self.deliver(row, run.clone(), started, true).await;
                    if delivered == Delivered::Yes && !started {
                        let (item, run) = (item.clone(), run.clone());
                        let moved = self
                            .with(move |inner, live| move_to_run(inner, live, &item, &run))
                            .await;
                        if let Err(error) = moved {
                            tracing::error!(%error, "could not move a resent message to its run");
                        }
                    }
                    if delivered == Delivered::Busy {
                        // It and the rest go back to the queue, in order.
                        let items = std::iter::once(item).chain(rows.map(|r| r.item)).collect();
                        self.return_to_queue(thread, items, true).await;
                        break;
                    }
                }
                Ok(Recovery::Waiting) => {
                    self.take_back(&row.session, row.message).await;
                    for pending in rows {
                        self.take_back(&pending.session, pending.message).await;
                    }
                    break;
                }
                Err(error) => tracing::error!(%error, "could not recover a delivery"),
            }
        }
    }

    /// Approvals' step before a message is even recorded: the thread's session asks FTLL before
    /// acting, and its project's own config has been decided on. A refusal turns the message
    /// away, as nothing would send it. With no backend there is nothing to prepare.
    async fn ready_to_send(&self, thread: &ThreadId) -> Result<(), RpcError> {
        if self.backend().is_err() {
            return Ok(());
        }
        let session = self.session(thread).await?;
        self.before_dispatch(thread, &session).await
    }

    /// The one step every prompt to the backend passes first: live sends, queue drains, send-now,
    /// retries, replays after a restart, slash commands and compaction. Approvals' own step (the
    /// session asks FTLL before acting, the project's config is trusted), as a backend answer: a
    /// refusal there means the backend never got the message.
    async fn prepare_dispatch(
        &self,
        thread: &ThreadId,
        session: &SessionId,
        accepted: Option<&ftll_protocol::credential::Pin>,
        replay: bool,
    ) -> ftll_backend::Result<()> {
        let prepare = async {
            self.before_dispatch(thread, session).await?;
            let stored = self.thread(thread).await?;
            if replay && stored.login.pin.as_ref().is_some_and(|pin| Some(pin) != accepted) {
                return Err(conflict(
                    "The saved message has a different login. Check the thread before retrying.",
                ));
            }
            self.bind_login(&stored, session, accepted, replay).await
        };
        prepare
            .await
            .map_err(|error| BackendError::Refused(error.message))
    }

    /// Sends a failed delivery again, with its first id, in a new run. The row goes back to
    /// waiting, the run starts and the receipt is kept in one transaction, so a restart before the
    /// send finds it in the outbox and sends it, once.
    async fn retry_delivery(&self, request: RequestId, thread: ThreadId, item: TurnItemId) -> Outcome {
        self.backend()?;
        // Loadouts: a run waits while OpenCode restarts for new config, never the other way round:
        // held from before the run is recorded until the backend has it.
        let _admitted = self.gate.admit().await;

        let (row, replay, run) = self
            .with(move |inner, live| {
                let found = inner.store.outbound(&item).map_err(internal)?;
                let Some((row, Some(_))) = found.filter(|(row, _)| row.thread == thread) else {
                    return Err(not_found(format!("undelivered message {item}")));
                };
                // Refused means it never arrived; anything else may have.
                let replay = !inner.store.was_refused(&item).map_err(internal)?;
                if inner.active.contains_key(&thread) {
                    return Err(conflict(
                        "Retrying waits until the agent finishes; stop it or wait",
                    ));
                }
                let run = if inner.needs_slot(None) {
                    defer_deliveries(
                        inner,
                        live,
                        &row.thread,
                        std::iter::once(row.item.clone()),
                        replay,
                        Some(request),
                    )?;
                    None
                } else {
                    Some(start_delivery(inner, live, &row, replay, Some(request))?)
                };
                Ok((row, replay, run))
            })
            .await?;
        let Some(run) = run else {
            if replay {
                self.take_back(&row.session, row.message).await;
            }
            return Ok(Reply::Accepted);
        };
        let (item, thread) = (row.item.clone(), row.thread.clone());
        if self.deliver(row, run, true, replay).await == Delivered::Busy {
            self.return_to_queue(&thread, vec![item], replay).await;
        }
        Ok(Reply::Accepted)
    }

    /// Gives up on a failed delivery; the message stays in the transcript, marked discarded.
    async fn discard_delivery(&self, request: RequestId, thread: ThreadId, item: TurnItemId) -> Outcome {
        let (reply, maybe_there) = self
            .with(move |inner, live| {
                let found = inner.store.outbound(&item).map_err(internal)?;
                let Some((row, Some(_))) = found.filter(|(row, _)| row.thread == thread) else {
                    return Err(not_found(format!("undelivered message {item}")));
                };
                let refused = inner.store.was_refused(&item).map_err(internal)?;
                let batch = Batch {
                    events: vec![Event::DeliveryDiscarded { thread, item }],
                    receipt: Some((request, Reply::Accepted)),
                    ..Batch::default()
                };
                inner.commit(live, batch)?;
                Ok((Reply::Accepted, (!refused).then_some((row.session, row.message))))
            })
            .await?;
        // Given up on, it may still wait in the backend: taken back, so nothing runs it unasked.
        if let Some((session, message)) = maybe_there {
            self.take_back(&session, message).await;
        }
        Ok(reply)
    }

    /// Asks the backend to withdraw `message` if it holds it untaken. A backend with nothing to
    /// withdraw from says so, and that is fine.
    async fn take_back(&self, session: &SessionId, message: String) {
        let Ok(backend) = self.backend() else { return };
        match backend.withdraw(session, &MessageRef(message)).await {
            Ok(()) | Err(BackendError::Unsupported { .. }) => {}
            Err(error) => tracing::warn!(%error, "could not take back a message the backend may hold"),
        }
    }

    /// An error item in the thread, in its running run if it has one.
    async fn note_failure(&self, thread: ThreadId, message: String) {
        let result = self
            .with(move |inner, live| {
                let now = now();
                let item = TurnItem {
                    id: threads::new_item_id(),
                    thread: thread.clone(),
                    run: inner.active.get(&thread).cloned(),
                    ordinal: inner.next_ordinal(&thread)?,
                    status: ItemStatus::Failed,
                    body: TurnItemBody::Error { message },
                    parent: None,
                    started_at: Some(now),
                    ended_at: Some(now),
                };
                let batch = Batch {
                    events: vec![Event::ItemUpserted { item }],
                    ..Batch::default()
                };
                inner.commit(live, batch).map(drop)
            })
            .await;
        if let Err(error) = result {
            tracing::error!(%error, "could not record a failed message");
        }
    }

    pub(crate) async fn start_candidate(
        &self,
        request: RequestId,
        thread: &ThreadId,
        body: TurnItemBody,
        run: RunId,
    ) -> Outcome {
        self.start_run(Some(request), thread, body, Work::Candidate(run))
            .await
    }

    async fn start_run(
        &self,
        request: Option<RequestId>,
        thread: &ThreadId,
        body: TurnItemBody,
        work: Work,
    ) -> Outcome {
        let thread = thread.clone();
        let delay = matches!(work, Work::Idle(_)).then(|| self.settings.idle_delay());
        self.with(move |inner, live| {
            let dequeue = match &work {
                Work::Command { queued, .. } => queued.clone(),
                _ => None,
            };
            if inner.active.contains_key(&thread) {
                if request.is_none() {
                    return Ok(Reply::Accepted);
                }
                return Err(conflict("this thread is already running; stop it or wait"));
            }
            let idle = matches!(work, Work::Idle(_));
            if let (Work::Idle(after), Some(delay)) = (&work, delay)
                && (!inner.idle.ready(&thread, after, delay)
                    || !inner.store.latest_completed(&thread, after).map_err(internal)?
                    || inner.store.has_pending_input(&thread).map_err(internal)?
                    || !inner.store.thread(&thread).map_err(internal)?.is_some_and(|t| {
                        t.status == ftll_protocol::ThreadStatus::Idle
                            && t.sidebar.shelf.is_open()
                            && t.resume_at.is_none()
                    }))
            {
                return Err(conflict("the thread is no longer idle"));
            }
            if inner.needs_slot(dequeue.as_ref()) {
                let Work::Command { command, queued: id } = work else {
                    return Err(conflict("No thread slot is free."));
                };
                return queue_command(inner, live, thread, request, command, id);
            }
            let mut run = threads::new_run(thread.clone(), now());
            if let Some(id) = &dequeue {
                let queued = inner.store.queue(&thread).map_err(internal)?;
                let entry = queued.iter().find(|m| &m.id == id).ok_or_else(|| gone(id))?;
                run.login.clone_from(&entry.login);
                if let Some(login) = &run.login {
                    let stored = inner
                        .store
                        .thread(&thread)
                        .map_err(internal)?
                        .ok_or_else(|| not_found("thread"))?;
                    if inner.logins.effective(&stored).as_ref() != Some(login) {
                        return Err(conflict(
                            "The login changed. Restore it before running this command.",
                        ));
                    }
                }
            }
            if let Work::Candidate(id) = work {
                run.id = id;
            }
            let item = TurnItem {
                id: threads::new_item_id(),
                thread: thread.clone(),
                run: Some(run.id.clone()),
                ordinal: inner.next_ordinal(&thread)?,
                status: if idle {
                    ItemStatus::Running
                } else {
                    ItemStatus::Completed
                },
                body,
                parent: None,
                started_at: Some(run.started_at),
                ended_at: (!idle).then_some(run.started_at),
            };
            let reply = Reply::MessageSent {
                run: run.id.clone(),
                item: item.id.clone(),
            };
            let keys = if idle {
                vec![(thread.clone(), super::idle::key(&run.id), item.id.clone())]
            } else {
                Vec::new()
            };
            let mut events = vec![
                Event::RunStarted { run: run.clone() },
                Event::ItemUpserted { item },
            ];
            if let Some(id) = dequeue {
                events.push(Event::QueueRemoved {
                    thread: thread.clone(),
                    id,
                });
            }
            let batch = Batch {
                keys,
                events,
                receipt: request.map(|r| (r, reply.clone())),
                ..Batch::default()
            };
            inner.commit(live, batch)?;
            inner.active.insert(thread, run.id.clone());
            Ok(reply)
        })
        .await
    }

    pub(super) async fn compact(
        &self,
        request: RequestId,
        thread: ThreadId,
        idle_after: Option<RunId>,
    ) -> Outcome {
        self.run_command(Some(request), thread, QueuedCommand::Compact, None, idle_after)
            .await
    }

    async fn run_command(
        &self,
        request: Option<RequestId>,
        thread: ThreadId,
        command: QueuedCommand,
        queued: Option<QueuedId>,
        idle_after: Option<RunId>,
    ) -> Outcome {
        self.transfer.refuse(&thread)?;
        let session = self.session(&thread).await?;
        let backend = self.backend()?;
        let body = match &command {
            QueuedCommand::Compact => {
                if !backend.capabilities().compact {
                    return Err(unsupported(backend.id(), "compact a conversation"));
                }
                if idle_after.is_some() {
                    TurnItemBody::Compaction {
                        reason: "idle".into(),
                        summary: None,
                    }
                } else {
                    TurnItemBody::SystemNotice {
                        message: "Compacting the conversation to free the context window.".into(),
                    }
                }
            }
            QueuedCommand::Slash { name, arguments } => {
                if !backend.capabilities().slash_commands {
                    return Err(unsupported(backend.id(), "run slash commands"));
                }
                if name == "goal" && !backend.capabilities().persistent_goals {
                    return Err(unsupported(backend.id(), "use persistent goals"));
                }
                TurnItemBody::UserMessage {
                    text: format!("/{name} {arguments}").trim_end().to_owned(),
                    attachments: Vec::new(),
                }
            }
        };
        let admitted = self.gate.admit().await;
        let stored = self.thread(&thread).await?;
        let work = match idle_after {
            Some(after) => Work::Idle(after),
            None => Work::Command {
                command: command.clone(),
                queued,
            },
        };
        let reply = self
            .with_login(&stored, self.start_run(request, &thread, body, work))
            .await?;
        let Reply::MessageSent { run, .. } = &reply else {
            return Ok(reply);
        };
        let id = run.clone();
        let accepted = self.read(move |s| s.run_login(&id)).await.map_err(internal)?;
        let ran = match self
            .prepare_dispatch(&thread, &session, accepted.as_ref(), false)
            .await
        {
            Ok(()) => match command {
                QueuedCommand::Compact => backend.compact(&session, run).await,
                QueuedCommand::Slash { name, arguments } => {
                    backend.run_command(&session, run, &name, &arguments).await
                }
            },
            Err(error) => Err(error),
        };
        drop(admitted);
        if let Err(error) = ran
            && !error.backend_ends_run()
        {
            self.fail_run(thread, run.clone(), backend_error(error).message)
                .await;
        }
        Ok(reply)
    }

    /// A fresh backend session for the thread, on the thread's model and mode. Messages before it
    /// can't be rewound to, since the new session never had them.
    async fn clear(&self, request: RequestId, thread: ThreadId) -> Outcome {
        self.require_idle(&thread, "Clearing").await?;
        let (found, project) = self.thread_and_project(&thread).await?;
        let backend = self.backend()?;
        let session = backend
            .start_session(StartSession {
                directory: project.path,
                config: self.session_config(&found).await?,
                // Approvals: on the same server as before, with or without the project's config.
                project_config: found.project_config,
            })
            .await
            .map_err(backend_error)?;
        let backend_id = backend.id().to_owned();
        self.with(move |inner, live| {
            if inner.active.contains_key(&thread) {
                return Err(conflict(
                    "Clearing waits until the agent finishes; stop it or wait",
                ));
            }
            let ordinal = inner.next_ordinal(&thread)?;
            let now = now();
            let notice = TurnItem {
                id: threads::new_item_id(),
                thread: thread.clone(),
                run: None,
                ordinal,
                status: ItemStatus::Completed,
                body: TurnItemBody::SystemNotice {
                    message: "Started a fresh session. The agent no longer sees the messages above.".into(),
                },
                parent: None,
                started_at: Some(now),
                ended_at: Some(now),
            };
            let batch = Batch {
                events: vec![
                    Event::ItemUpserted { item: notice },
                    Event::ThreadSessionStarted {
                        thread: thread.clone(),
                        ordinal,
                    },
                    Event::ThreadUsage {
                        thread: thread.clone(),
                        usage: Usage::default(),
                    },
                ],
                session: Some((thread.clone(), backend_id, session.clone())),
                fresh: true,
                receipt: Some((request, Reply::Accepted)),
                ..Batch::default()
            };
            inner.commit(live, batch)?;
            Ok(Reply::Accepted)
        })
        .await
    }

    async fn rewind(&self, request: RequestId, thread: ThreadId, item: TurnItemId) -> Outcome {
        self.require_idle(&thread, "Rewinding").await?;
        let session = self.session(&thread).await?;
        let backend = self.backend()?;
        if !backend.capabilities().rewind {
            return Err(unsupported(backend.id(), "rewind a conversation"));
        }
        let (owner, wanted) = (thread.clone(), item.clone());
        let (found, reference, session_from) = self
            .read(move |store| {
                let found = store
                    .item(&wanted)
                    .map_err(internal)?
                    .filter(|found| found.thread == owner)
                    .ok_or_else(|| not_found(format!("item {wanted}")))?;
                let reference = store.message_ref(&wanted).map_err(internal)?;
                let session_from = store.session_from(&owner).map_err(internal)?;
                Ok::<_, RpcError>((found, reference, session_from))
            })
            .await?;
        if !matches!(found.body, TurnItemBody::UserMessage { .. }) {
            return Err(RpcError::new(
                ErrorCode::BadRequest,
                "only your own messages can be edited",
            ));
        }
        if session_from.is_some_and(|from| found.ordinal < from) {
            return Err(RpcError::new(
                ErrorCode::Unsupported,
                "this message is from before the last /clear; the agent's session never had it",
            ));
        }
        let reference = reference.ok_or_else(|| {
            RpcError::new(
                ErrorCode::Unsupported,
                "this message can't be rewound: the agent's id for it wasn't recorded",
            )
        })?;
        backend
            .rewind(&session, &MessageRef(reference))
            .await
            .map_err(backend_error)?;
        self.with(move |inner, live| {
            let batch = Batch {
                events: vec![Event::ItemsRemoved {
                    thread,
                    ordinal: found.ordinal,
                }],
                receipt: Some((request, Reply::Accepted)),
                ..Batch::default()
            };
            inner.commit(live, batch)?;
            Ok(Reply::Accepted)
        })
        .await
    }

    /// Sends the thread's next queued message if the thread is idle and nothing holds the queue.
    pub async fn drain_queue(self: Arc<Self>, thread: ThreadId) {
        let _gate = self.enter(&thread).await;
        self.drain_locked(&thread).await;
    }

    /// [`Self::drain_queue`] for a caller that holds the gate. A head whose attachments can no
    /// longer be resolved is marked failed, which holds the queue until the user acts on it.
    async fn drain_locked(&self, thread: &ThreadId) {
        let owner = thread.clone();
        let head = self
            .with(move |inner, _| {
                if inner.active.contains_key(&owner) {
                    return None;
                }
                let queue = inner.store.queue(&owner).ok()?;
                if queue.iter().any(|m| m.waiting_for_slot) {
                    return None;
                }
                let first = queue.into_iter().next()?;
                if first.error.is_some() {
                    return None;
                }
                inner.store.queued(&first.id).ok().flatten()
            })
            .await;
        if let Some(queued) = head {
            self.drain_entry(thread, queued).await;
        }
    }

    pub(super) async fn drain_slot(&self, thread: ThreadId, id: QueuedId) {
        let _gate = self.enter(&thread).await;
        let queued = self.read(move |store| store.queued(&id)).await;
        match queued {
            Ok(Some(entry)) if entry.message.waiting_for_slot => self.drain_entry(&thread, entry).await,
            Err(error) => tracing::error!(%error, "could not read a waiting message"),
            _ => {}
        }
    }

    async fn drain_entry(&self, thread: &ThreadId, queued: Queued) {
        let id = queued.message.id.clone();
        let slot = queued.message.waiting_for_slot;
        let admitted = if let Some(command) = queued.message.command {
            self.run_command(None, thread.clone(), command, Some(id.clone()), None)
                .await
                .map(drop)
        } else {
            match Linked::of(&queued) {
                Ok(linked) => self
                    .admit(
                        thread,
                        queued.message.text,
                        queued.attachments,
                        Admit::Drain { id: id.clone(), slot },
                        linked,
                    )
                    .await
                    .map(drop),
                Err(error) => Err(error),
            }
        };
        match admitted {
            Ok(_) => {}
            Err(error) if slot || error.code == ErrorCode::BadRequest => {
                let (thread, reason) = (thread.clone(), error.message);
                let failed = self
                    .with(move |inner, live| {
                        let batch = Batch {
                            events: vec![Event::QueueFailed {
                                thread,
                                id,
                                message: reason,
                            }],
                            ..Batch::default()
                        };
                        inner.commit(live, batch).map(drop)
                    })
                    .await;
                if let Err(error) = failed {
                    tracing::error!(%error, "could not mark a queued message failed");
                }
            }
            Err(error) => tracing::warn!(%error, "could not send the next queued message"),
        }
    }
}
