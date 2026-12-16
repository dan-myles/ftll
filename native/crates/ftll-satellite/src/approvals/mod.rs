//! Approvals, questions and runtime modes. FTLL is the permission policy: every backend session
//! asks before acting, and each request is decided here, under the thread's mode and grants as
//! they stand when it arrives.
//!
//! - A request the mode or a grant allows is let through at once, with no card: deciding it is
//!   part of recording the backend's events, and the reply goes out from a small pool of workers
//!   (at most [`REPLY_WORKERS`] at once), so a slow reply never holds up the event stream. One the
//!   backend wouldn't take shows as a card after all. Any other request shows as a card until the
//!   user answers. A mode change takes effect from the next request; cards
//!   already showing stay for the user.
//! - "Always allow" stores a grant for the thread, lets this request and any other waiting one it
//!   covers through, and lets later ones through as they arrive.
//! - An answer goes to the backend first and is recorded once the backend took it. Answers to one
//!   request run one at a time; the same answer again is accepted again, and an answer nobody
//!   waits for fails with [`ErrorCode::Expired`] and the item expires.
//! - A thread waits on the user while any of its requests does, including a subagent's that
//!   outlived the thread's own run. When the satellite starts, nobody waits for anything asked before.

// Agent questions (U6)
pub mod files;
pub mod managed;
pub mod policy;
pub mod project_config;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use ftll_backend::{Backend, BackendError, SessionId};
use ftll_protocol::{
    Answers, ApprovalDecision, ApprovalId, ErrorCode, Event, ItemStatus, PermissionGrant, Project, ProjectId,
    ProjectTrust, Reply, RpcError, RunId, RuntimeMode, Thread, ThreadId, ThreadStatus, TurnItem,
    TurnItemBody,
};

use crate::orchestrator::{Orchestrator, backend_error, internal, not_found};
use crate::store::{Batch, Outcome, Store, StoreError};
use policy::Verdict;
use tokio::sync::{Semaphore, mpsc, watch};

/// Replies to requests the policy let through, sent at once.
pub const REPLY_WORKERS: usize = 16;

type Gate = Arc<tokio::sync::Mutex<()>>;

/// What keeps answers in order, which sessions are ready for FTLL's policy, and the replies on
/// their way out.
pub struct Gates {
    requests: Mutex<HashMap<ApprovalId, Gate>>,
    /// Threads whose session asks FTLL before acting, as made sure of since the satellite started.
    prepared: Mutex<HashSet<ThreadId>>,
    /// Where replies queue for the workers, started with the first one.
    replies: OnceLock<mpsc::UnboundedSender<Job>>,
    /// Replies queued and not yet done.
    outstanding: watch::Sender<usize>,
}

impl Default for Gates {
    fn default() -> Self {
        Self {
            requests: Mutex::default(),
            prepared: Mutex::default(),
            replies: OnceLock::new(),
            outstanding: watch::Sender::new(0),
        }
    }
}

/// Request `id`'s gate, held while answering it. Dropping the last holder removes it from the map.
struct Held {
    gate: Gate,
    id: ApprovalId,
}

impl Gates {
    fn gate(&self, id: &ApprovalId) -> Held {
        let gate = self
            .requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(id.clone())
            .or_default()
            .clone();
        Held { gate, id: id.clone() }
    }

    fn release(&self, held: Held) {
        let mut requests = self.requests.lock().unwrap_or_else(PoisonError::into_inner);
        let Held { gate, id } = held;
        // The map's and this one: nobody else waits.
        if Arc::strong_count(&gate) <= 2 {
            requests.remove(&id);
        }
    }
}

/// Work for the reply workers.
enum Job {
    /// Let a request through.
    Answer(Box<Queued>),
    /// The user granted `grants` on a thread: let through the cards they cover.
    Granted {
        thread: ThreadId,
        grants: Vec<PermissionGrant>,
    },
}

/// Counts a queued reply as done however its worker ends.
struct Done<'a>(&'a watch::Sender<usize>);

impl Drop for Done<'_> {
    fn drop(&mut self) {
        self.0.send_modify(|n| *n = n.saturating_sub(1));
    }
}

impl Gates {
    /// A session the backend just started asks FTLL already.
    pub(crate) fn prepared(&self, thread: ThreadId) {
        self.prepared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(thread);
    }
}

/// Requests the policy let through, waiting for their answer to go out. Lives with the store, so
/// deciding a request and a mode change can't interleave.
#[derive(Default)]
pub struct Allowed {
    max_runtime_mode: Option<RuntimeMode>,
    to_answer: Vec<Queued>,
    /// Requests let through whose settling the backend hasn't echoed yet: until it does, what it
    /// says of them shows nothing. Each stays until its echo comes or its reply fails.
    answered: HashSet<ApprovalId>,
    /// Threads whose subagents are being stopped, with no run of their own, and the run whose
    /// subagents they are: no run starts meanwhile, and a second Stop for the same run waits for
    /// the first's outcome.
    pub(crate) stopping: HashMap<ThreadId, StopClaim>,
    /// Requests the user chose "always allow" for, while that answer is on its way. OpenCode is
    /// told "once" (the grant is FTLL's) and its echo may come before the answer's own reply: the
    /// card then says what the user chose.
    always: HashSet<ApprovalId>,
}

/// Requests let through and not yet echoed, at most. Past it, a request the policy allows shows as
/// a card instead, until echoes catch up: far more than can be in flight at once.
pub const ANSWERED_KEPT: usize = 4096;

impl Allowed {
    pub(crate) fn with_limit(max_runtime_mode: Option<RuntimeMode>) -> Self {
        Self {
            max_runtime_mode,
            ..Self::default()
        }
    }

    /// Takes `id` to let through, unless as many are already waiting for their echo as are kept.
    fn admit(&mut self, id: &ApprovalId) -> bool {
        if self.answered.len() >= ANSWERED_KEPT {
            tracing::warn!(%id, "too many automatic replies outstanding; showing the request");
            return false;
        }
        self.answered.insert(id.clone());
        true
    }

    /// The backend settled `id`, or its reply failed and it shows: its later events show again.
    fn forget(&mut self, id: &ApprovalId) -> bool {
        self.answered.remove(id)
    }

    pub(crate) fn take(&mut self) -> Vec<Queued> {
        std::mem::take(&mut self.to_answer)
    }
}

/// One Stop of a thread's subagents under way, for its last run.
pub(crate) struct StopClaim {
    run: RunId,
    outcome: watch::Receiver<Option<Outcome>>,
}

/// A request to let through.
pub(crate) struct Queued {
    thread: ThreadId,
    /// The session the request came from, which the reply goes to.
    session: SessionId,
    item: TurnItem,
    /// The backend's key for the item, should it have to show after all.
    key: String,
    /// It shows as a card already, which then records the answer.
    shown: bool,
}

fn verdict(thread: &Thread, item: &TurnItem, automated: bool) -> Verdict {
    match &item.body {
        TurnItemBody::ApprovalRequest {
            action, resources, ..
        } if automated => {
            let mode = match thread.runtime_mode {
                RuntimeMode::FullAccess => RuntimeMode::AutoAcceptEdits,
                mode => mode,
            };
            if !matches!(action.as_str(), "read" | "glob" | "grep" | "edit") {
                return Verdict::Ask;
            }
            policy::decide(mode, &[], action, resources)
        }
        TurnItemBody::ApprovalRequest {
            action, resources, ..
        } => policy::decide(thread.runtime_mode, &thread.grants, action, resources),
        _ => Verdict::Ask,
    }
}

/// The most an answer may hold: questions, values per question, and bytes per value.
const MAX_QUESTIONS: usize = 64;
const MAX_VALUES: usize = 64;
const MAX_VALUE_BYTES: usize = 16 * 1024;

fn check_size(answers: &Answers) -> Result<(), RpcError> {
    let too_big = answers.len() > MAX_QUESTIONS
        || answers.values().any(|values| {
            values.len() > MAX_VALUES || values.iter().any(|value| value.len() > MAX_VALUE_BYTES)
        });
    if too_big {
        return Err(RpcError::new(
            ErrorCode::BadRequest,
            format!(
                "an answer holds at most {MAX_QUESTIONS} questions, {MAX_VALUES} values each, \
                 {MAX_VALUE_BYTES} bytes per value"
            ),
        ));
    }
    Ok(())
}

/// Answers without blank entries: OpenCode leaves out what wasn't answered.
fn normalize(answers: Answers) -> Answers {
    answers
        .into_iter()
        .map(|(key, values)| {
            let values: Vec<String> = values
                .into_iter()
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
                .collect();
            (key, values)
        })
        .filter(|(_, values)| !values.is_empty())
        .collect()
}

/// A user's answer to one request.
#[derive(Debug, Clone, PartialEq)]
enum Answer {
    Decision(ApprovalDecision),
    /// `None` dismisses the question.
    Answers(Option<Answers>),
}

impl Answer {
    /// Whether `item` holds this answer already, or holds another one: `None` while pending or
    /// expired.
    fn matches(&self, item: &TurnItem) -> Option<bool> {
        if item.status != ItemStatus::Completed {
            return None;
        }
        match (self, &item.body) {
            (Answer::Decision(decision), TurnItemBody::ApprovalRequest { decision: given, .. }) => {
                Some(given.as_ref() == Some(decision))
            }
            (Answer::Answers(answers), TurnItemBody::UserInputRequest { answers: given, .. }) => {
                Some(given.clone().map(normalize) == *answers)
            }
            _ => Some(false),
        }
    }

    /// `item` answered this way.
    /// The card answered, unless it ended meanwhile (its period ended, say, before the reply's
    /// news came back): a card ends once, as it first ended.
    fn settle(self, item: TurnItem) -> Option<TurnItem> {
        (item.status == ItemStatus::Running).then(|| self.apply(item))
    }

    fn apply(self, mut item: TurnItem) -> TurnItem {
        match (self, &mut item.body) {
            (Answer::Decision(decision), TurnItemBody::ApprovalRequest { decision: slot, .. }) => {
                *slot = Some(decision);
            }
            (Answer::Answers(answers), TurnItemBody::UserInputRequest { answers: slot, .. }) => {
                *slot = answers;
            }
            _ => {}
        }
        item.status = ItemStatus::Completed;
        item
    }
}

/// What `thread` shows with `waiting` requests: waiting on the user while any is, else running
/// or idle.
fn status_for<'a>(waiting: impl Iterator<Item = &'a TurnItem>, running: bool) -> ThreadStatus {
    let (mut approvals, mut questions) = (false, false);
    for item in waiting {
        match item.body {
            TurnItemBody::ApprovalRequest { .. } => approvals = true,
            _ => questions = true,
        }
    }
    match (approvals, questions, running) {
        (true, ..) => ThreadStatus::NeedsApproval,
        (false, true, _) => ThreadStatus::NeedsInput,
        (false, false, true) => ThreadStatus::Running,
        (false, false, false) => ThreadStatus::Idle,
    }
}

fn changed_to(store: &Store, thread: &ThreadId, status: ThreadStatus) -> Option<Event> {
    let current = store.thread(thread).ok()??.status;
    (status != current).then(|| Event::ThreadStatusChanged {
        activity: None,
        thread: thread.clone(),
        status,
    })
}

/// What `thread` shows once `changed` is saved, when that differs from what it shows now.
pub fn status_change(store: &Store, thread: &ThreadId, changed: &TurnItem, running: bool) -> Option<Event> {
    changed.body.request()?;
    let pending = store.pending_requests(thread).ok()?;
    let waiting = pending
        .iter()
        .filter(|item| item.id != changed.id)
        .chain((changed.status == ItemStatus::Running).then_some(changed));
    changed_to(store, thread, status_for(waiting, running))
}

/// A surviving run or subagent request can override the status RunFinished just stored.
pub fn status_now(store: &Store, thread: &ThreadId, running: bool) -> Option<Event> {
    let pending = store.pending_requests(thread).ok()?;
    if !running && pending.is_empty() {
        // No work remains. Keep the outcome, including Interrupted and Failed.
        return None;
    }
    changed_to(store, thread, status_for(pending.iter(), running))
}

/// What becomes of a request item the backend reported.
pub enum Arrival {
    /// Show it, with the thread's new status if that changed.
    Show(Option<Box<Event>>),
    /// Nothing to show: the policy let it through, or it was answered here and the backend's echo
    /// only says less.
    Skip,
}

/// The backend's echo of a reply to `item` says "once" for an "always allow" the user's answer is
/// still sending: it says what the user chose, and the grant holds from now, as the reply went
/// through (whatever its own answer says when it comes back).
pub fn as_answered(allowed: &Allowed, store: &Store, item: &mut TurnItem) -> Option<Event> {
    let TurnItemBody::ApprovalRequest {
        approval,
        action,
        always,
        decision: decision @ Some(ApprovalDecision::Once),
        ..
    } = &mut item.body
    else {
        return None;
    };
    if !allowed.always.contains(approval) {
        return None;
    }
    *decision = Some(ApprovalDecision::Always);
    let held = store
        .thread(&item.thread)
        .ok()
        .flatten()
        .map(|t| t.grants)
        .unwrap_or_default();
    let grants: Vec<PermissionGrant> = always
        .iter()
        .map(|pattern| PermissionGrant {
            action: action.clone(),
            pattern: pattern.clone(),
        })
        .filter(|grant| !held.contains(grant))
        .collect();
    (!grants.is_empty()).then(|| Event::ThreadPermissionsGranted {
        thread: item.thread.clone(),
        grants,
    })
}

/// Decides a request item the backend reported. One the policy allows is queued in `allowed` to be
/// let through, and never shows.
pub fn arrived(
    store: &Store,
    allowed: &mut Allowed,
    (thread, session): (&ThreadId, &SessionId),
    key: &str,
    item: &TurnItem,
    running: bool,
) -> Arrival {
    let stored = store.item(&item.id).ok().flatten();
    if let Some(id) = item.body.request()
        && allowed.answered.contains(id)
    {
        if item.status != ItemStatus::Running {
            allowed.forget(id);
        }
        // A card shown when an earlier reply failed still ends as the backend says.
        if item.status == ItemStatus::Running || stored.is_none() {
            return Arrival::Skip;
        }
    }
    // A card ends once, as it first ended.
    if stored
        .as_ref()
        .is_some_and(|stored| stored.status != ItemStatus::Running)
    {
        return Arrival::Skip;
    }
    // Only a request arriving is decided: one already shown as a card (the backend telling it
    // again, after a read-back) waits for the user, whatever the mode is now.
    if item.status == ItemStatus::Running
        && stored.is_none()
        && let Ok(Some(owner)) = store.thread(thread)
        && managed::check(allowed.max_runtime_mode, owner.runtime_mode).is_ok()
        && verdict(&owner, item, crate::git::autopilot::guarded(store, thread)) == Verdict::Allow
        && let Some(id) = item.body.request()
        && allowed.admit(id)
    {
        allowed.to_answer.push(Queued {
            thread: thread.clone(),
            session: session.clone(),
            item: item.clone(),
            key: key.to_owned(),
            shown: false,
        });
        return Arrival::Skip;
    }
    Arrival::Show(status_change(store, thread, item, running).map(Box::new))
}

/// Whether `thread` still waits on a subagent's request, with no run of its own: only stopping the
/// subagents ends that.
pub fn waits_on_subagents(store: &Store, thread: &ThreadId) -> bool {
    store.pending_requests(thread).is_ok_and(|pending| {
        pending.iter().any(|item| {
            matches!(
                &item.body,
                TurnItemBody::ApprovalRequest {
                    subagent: Some(_),
                    ..
                } | TurnItemBody::UserInputRequest {
                    subagent: Some(_),
                    ..
                }
            )
        })
    })
}

/// When the satellite starts nobody waits for what was asked before: every pending request expires and
/// its thread stops waiting.
pub fn expire_all(store: &Store) -> Result<Vec<Event>, StoreError> {
    let pending = store.all_pending_requests()?;
    let mut threads: Vec<ThreadId> = pending.iter().map(|item| item.thread.clone()).collect();
    threads.sort();
    threads.dedup();
    let mut events: Vec<Event> = pending
        .into_iter()
        .map(|item| Event::ItemUpserted {
            item: TurnItem {
                status: ItemStatus::Failed,
                ..item
            },
        })
        .collect();
    events.extend(threads.into_iter().map(|thread| Event::ThreadStatusChanged {
        activity: None,
        thread,
        status: ThreadStatus::Idle,
    }));
    Ok(events)
}

/// Why a thread whose session the backend no longer has can't continue: it was started before
/// FTLL ran OpenCode with its own data, and FTLL never falls back to the user's own OpenCode.
pub const PRE_ISOLATION: &str = "This thread was started before FTLL kept its own agent data, so it can't continue. Start a new thread to keep going.";

/// The OpenCode config the project at `path` has, read off the async workers. Recovery: an error
/// when that couldn't be checked, never taken for "none".
async fn config_of(path: &str) -> Result<Option<std::path::PathBuf>, RpcError> {
    let path = std::path::PathBuf::from(path);
    let scanned = tokio::task::spawn_blocking(move || project_config::found(&path))
        .await
        .map_err(|error| std::io::Error::other(error.to_string()));
    scanned.and_then(|found| found).map_err(|error| {
        RpcError::new(
            ErrorCode::Internal,
            format!("FTLL couldn't check whether this folder has its own OpenCode config, so it won't start the agent there yet: {error}"),
        )
    })
}

/// What the user is asked when a project has OpenCode config of its own, in plain words: what it
/// can run, and what FTLL's modes do and don't cover.
pub fn untrusted(source: &std::path::Path) -> RpcError {
    RpcError::new(
        ErrorCode::Untrusted,
        format!(
            "This folder has its own OpenCode config ({}), which can run plugins, MCP servers and formatter commands. FTLL's modes cover the agent's tool actions, not what this config runs.",
            source.display()
        ),
    )
}

fn answered(id: &ApprovalId) -> RpcError {
    RpcError::new(ErrorCode::Conflict, format!("{id} was already answered"))
}

fn expired(id: &ApprovalId) -> RpcError {
    RpcError::new(
        ErrorCode::Expired,
        format!("{id} expired: the agent stopped waiting for an answer"),
    )
}

impl<B: Backend> Orchestrator<B> {
    pub(crate) async fn respond_approval(
        &self,
        thread: ThreadId,
        approval: ApprovalId,
        decision: ApprovalDecision,
    ) -> Outcome {
        let id = thread.clone();
        if decision == ApprovalDecision::Always
            && self.read(move |s| crate::git::autopilot::guarded(s, &id)).await
        {
            return Err(RpcError::new(
                ErrorCode::Conflict,
                "Autopilot cannot save a grant. Approve this edit once or decline it.",
            ));
        }
        self.respond(thread, approval, Answer::Decision(decision)).await
    }

    pub(crate) async fn respond_question(
        &self,
        thread: ThreadId,
        id: ApprovalId,
        answers: Option<Answers>,
        attached: files::Files,
    ) -> Outcome {
        // Agent questions (U6): the files are kept first, and their paths join the answer.
        let answers = match answers {
            Some(answers) if attached.values().any(|f| !f.is_empty()) => {
                Some(self.keep_files(&thread, &id, answers, attached).await?)
            }
            answers => answers,
        };
        if let Some(answers) = &answers {
            check_size(answers)?;
        }
        self.respond(thread, id, Answer::Answers(answers.map(normalize)))
            .await
    }

    // Agent questions (U6)
    /// Saves an answer's files on this machine and names their paths in it.
    async fn keep_files(
        &self,
        thread: &ThreadId,
        id: &ApprovalId,
        mut answers: Answers,
        attached: files::Files,
    ) -> Result<Answers, RpcError> {
        let Some(root) = self.options.question_files.clone() else {
            return Err(RpcError::new(
                ErrorCode::Unsupported,
                "this machine keeps no files for answers",
            ));
        };
        let (t, i) = (thread.clone(), id.clone());
        let item = self
            .read(move |store| store.request_item(&t, &i))
            .await
            .map_err(internal)?
            .ok_or_else(|| not_found(format!("request {id} in thread {thread}")))?;
        let TurnItemBody::UserInputRequest { questions, .. } = item.body else {
            return Err(RpcError::new(
                ErrorCode::BadRequest,
                format!("{id} is not a question"),
            ));
        };
        files::check(&questions, &attached)?;
        let (thread, id) = (thread.clone(), id.clone());
        let saved =
            tokio::task::spawn_blocking(move || files::save(&root, &thread, &id, &questions, &attached))
                .await
                .map_err(|error| RpcError::new(ErrorCode::Internal, error.to_string()))??;
        files::name_in(&mut answers, saved);
        Ok(answers)
    }

    async fn respond(&self, thread: ThreadId, id: ApprovalId, answer: Answer) -> Outcome {
        let held = self.approvals.gate(&id);
        let outcome = {
            let _answering = held.gate.lock().await;
            let always = matches!(answer, Answer::Decision(ApprovalDecision::Always));
            if always {
                let id = id.clone();
                self.with(move |inner, _| inner.allowed.always.insert(id)).await;
            }
            let outcome = self.respond_held(thread, id.clone(), answer).await;
            if always {
                self.with(move |inner, _| inner.allowed.always.remove(&id)).await;
            }
            outcome
        };
        self.approvals.release(held);
        outcome
    }

    async fn respond_held(&self, thread: ThreadId, id: ApprovalId, answer: Answer) -> Outcome {
        let session = self.session(&thread).await?;
        let (t, i) = (thread.clone(), id.clone());
        let item = self
            .read(move |store| store.request_item(&t, &i))
            .await
            .map_err(internal)?
            .ok_or_else(|| not_found(format!("request {id} in thread {thread}")))?;
        match answer.matches(&item) {
            Some(true) => return Ok(Reply::Accepted),
            Some(false) => return Err(answered(&id)),
            None if item.status == ItemStatus::Failed => return Err(expired(&id)),
            None => {}
        }
        let grants = match (&answer, &item.body) {
            (
                Answer::Decision(ApprovalDecision::Always),
                TurnItemBody::ApprovalRequest { action, always, .. },
            ) => {
                if always.is_empty() {
                    return Err(RpcError::new(
                        ErrorCode::BadRequest,
                        format!("{id} offers no \"always allow\""),
                    ));
                }
                always
                    .iter()
                    .map(|pattern| PermissionGrant {
                        action: action.clone(),
                        pattern: pattern.clone(),
                    })
                    .collect()
            }
            (Answer::Decision(ApprovalDecision::Always), _) => {
                return Err(RpcError::new(
                    ErrorCode::BadRequest,
                    "only approvals can always allow",
                ));
            }
            _ => Vec::new(),
        };
        let backend = self.backend()?;
        let sent = match &answer {
            Answer::Decision(decision) => backend.answer_approval(&session, &id, *decision).await,
            Answer::Answers(answers) => backend.answer_question(&session, &id, answers.clone()).await,
        };
        match sent {
            Ok(()) => {
                self.record(thread.clone(), id, grants.clone(), move |item| {
                    (answer.settle(item), ())
                })
                .await?;
                if !grants.is_empty() {
                    self.queue(Job::Granted { thread, grants });
                }
                Ok(Reply::Accepted)
            }
            Err(BackendError::RequestGone(_)) => {
                // The backend's own reply may have been recorded meanwhile.
                let (gone, missing) = (id.clone(), id.clone());
                self.record(thread, id, Vec::new(), move |item| match answer.matches(&item) {
                    Some(true) => (None, Ok(Reply::Accepted)),
                    Some(false) => (None, Err(answered(&gone))),
                    None if item.status == ItemStatus::Running => {
                        let item = TurnItem {
                            status: ItemStatus::Failed,
                            ..item
                        };
                        (Some(item), Err(expired(&gone)))
                    }
                    None => (None, Err(expired(&gone))),
                })
                .await?
                .unwrap_or_else(|| Err(expired(&missing)))
            }
            Err(error) => Err(backend_error(error)),
        }
    }

    /// Saves what `change` makes of request `id`'s item, with the thread's new status, and returns
    /// what it says; `None` when the item is gone. A `None` item leaves it as it is.
    async fn record<T: Send + 'static>(
        &self,
        thread: ThreadId,
        id: ApprovalId,
        grants: Vec<PermissionGrant>,
        change: impl FnOnce(TurnItem) -> (Option<TurnItem>, T) + Send + 'static,
    ) -> Result<Option<T>, RpcError> {
        self.with(move |inner, live| {
            let Some(item) = inner.store.request_item(&thread, &id).map_err(internal)? else {
                return Ok(None);
            };
            let (item, said) = change(item);
            let mut events = Vec::new();
            if let Some(item) = item {
                let running = inner.active.contains_key(&thread);
                let status = status_change(&inner.store, &thread, &item, running);
                events.push(Event::ItemUpserted { item });
                events.extend(status);
            }
            // A grant the user's answer made holds once the answer went through, even if the card
            // had already ended (its reply's echo came first, say).
            let held = inner
                .store
                .thread(&thread)
                .map_err(internal)?
                .map(|t| t.grants)
                .unwrap_or_default();
            let added: Vec<PermissionGrant> = grants.into_iter().filter(|g| !held.contains(g)).collect();
            if !added.is_empty() {
                events.push(Event::ThreadPermissionsGranted {
                    thread: thread.clone(),
                    grants: added,
                });
            }
            if events.is_empty() {
                return Ok(Some(said));
            }
            let batch = Batch {
                events,
                ..Batch::default()
            };
            inner.commit(live, batch)?;
            Ok(Some(said))
        })
        .await
    }

    /// Sends the replies to requests the policy let through, without waiting for them.
    pub(crate) fn let_through(&self, queued: Vec<Queued>) {
        for queued in queued {
            self.queue(Job::Answer(Box::new(queued)));
        }
    }

    fn queue(&self, job: Job) {
        let replies = self.approvals.replies.get_or_init(|| {
            let (tx, rx) = mpsc::unbounded_channel();
            tokio::spawn(work(self.me.clone(), rx));
            tx
        });
        self.approvals.outstanding.send_modify(|n| *n += 1);
        if replies.send(job).is_err() {
            self.approvals
                .outstanding
                .send_modify(|n| *n = n.saturating_sub(1));
        }
    }

    /// Waits until every reply queued so far went out, or failed and shows as a card.
    pub async fn replies_done(&self) {
        let mut outstanding = self.approvals.outstanding.subscribe();
        let _ = outstanding.wait_for(|n| *n == 0).await;
    }

    async fn run(&self, job: Job) {
        match job {
            Job::Answer(queued) if queued.shown => self.answer_shown(*queued).await,
            Job::Answer(queued) => self.answer_unseen(*queued).await,
            Job::Granted { thread, grants } => {
                let session = match self.session(&thread).await {
                    Ok(session) => session,
                    Err(error) => return tracing::warn!(%thread, %error, "no session to answer a request in"),
                };
                // Only what the user just granted answers a card already shown: the thread's mode
                // decides requests as they arrive and leaves the cards it showed to the user. The
                // cards are picked under the store's lock, as arrivals and mode changes are.
                let (t, s) = (thread.clone(), session);
                let covered = self
                    .with(move |inner, _| {
                        if crate::git::autopilot::guarded(&inner.store, &t) {
                            return Ok(Vec::new());
                        }
                        let pending = inner.store.pending_requests(&t).map_err(internal)?;
                        Ok(pending
                            .into_iter()
                            .filter(|item| match &item.body {
                                TurnItemBody::ApprovalRequest {
                                    action, resources, ..
                                } => policy::granted(&grants, action, resources),
                                _ => false,
                            })
                            .map(|item| Queued {
                                thread: t.clone(),
                                session: s.clone(),
                                item,
                                key: String::new(),
                                shown: true,
                            })
                            .collect::<Vec<_>>())
                    })
                    .await
                    .unwrap_or_else(|error: RpcError| {
                        tracing::error!(%error, "could not read the cards a grant covers");
                        Vec::new()
                    });
                self.let_through(covered);
            }
        }
    }

    /// A request let through before it ever showed. One the backend wouldn't take shows as a card,
    /// under its backend key so what the backend says of it later updates it; unless the backend
    /// settled it meanwhile.
    async fn answer_unseen(&self, queued: Queued) {
        let Queued {
            thread,
            session,
            item,
            key,
            ..
        } = queued;
        let Some(id) = item.body.request().cloned() else {
            return;
        };
        let Ok(backend) = self.backend() else { return };
        match backend
            .answer_approval(&session, &id, ApprovalDecision::Once)
            .await
        {
            Ok(()) | Err(BackendError::RequestGone(_)) => {}
            Err(error) => {
                tracing::warn!(%id, %error, "could not let an allowed request through; showing it");
                let show = move |inner: &mut crate::orchestrator::Inner, live: &crate::orchestrator::Live| {
                    if !inner.allowed.forget(&id) {
                        return Ok(());
                    }
                    let running = inner.active.contains_key(&thread);
                    let status = status_change(&inner.store, &thread, &item, running);
                    let keys = vec![(thread, key, item.id.clone())];
                    let mut events = vec![Event::ItemUpserted { item }];
                    events.extend(status);
                    let batch = Batch {
                        events,
                        keys,
                        ..Batch::default()
                    };
                    inner.commit(live, batch).map(drop)
                };
                if let Err(error) = self.with(show).await {
                    tracing::error!(%error, "could not show a request");
                }
            }
        }
    }

    /// A card a new grant covers: answered like the user would, one answer at a time.
    async fn answer_shown(&self, queued: Queued) {
        let Some(id) = queued.item.body.request().cloned() else {
            return;
        };
        let held = self.approvals.gate(&id);
        {
            let _answering = held.gate.lock().await;
            let (t, i) = (queued.thread.clone(), id.clone());
            let waiting = self
                .read(move |store| store.request_item(&t, &i))
                .await
                .is_ok_and(|item| item.is_some_and(|item| item.status == ItemStatus::Running));
            if waiting && let Ok(backend) = self.backend() {
                match backend
                    .answer_approval(&queued.session, &id, ApprovalDecision::Once)
                    .await
                {
                    Ok(()) => {
                        let once = |item| (Answer::Decision(ApprovalDecision::Once).settle(item), ());
                        if let Err(error) = self.record(queued.thread, id.clone(), Vec::new(), once).await {
                            tracing::error!(%error, "could not record a request let through");
                        }
                    }
                    Err(BackendError::RequestGone(_)) => {}
                    Err(error) => tracing::warn!(%id, %error, "a card the thread's grant covers still waits"),
                }
            }
        }
        self.approvals.release(held);
    }

    /// Makes sure the thread's session asks FTLL before acting, once per thread after the satellite
    /// starts. Every prompt path goes through here before the backend sees the prompt.
    pub(crate) async fn before_dispatch(
        &self,
        thread: &ThreadId,
        session: &SessionId,
    ) -> Result<(), RpcError> {
        self.restore_candidate(thread, session).await?;
        self.check_config(thread).await?;
        let ready = self
            .approvals
            .prepared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains(thread);
        if !ready {
            self.backend()?
                .prepare_session(session)
                .await
                .map_err(|error| match error {
                    BackendError::UnknownSession(_) => RpcError::new(ErrorCode::Backend, PRE_ISOLATION),
                    error => backend_error(error),
                })?;
            self.approvals.prepared(thread.clone());
        }
        // Hub core: the project hub's context, after FTLL's rules, which a PM's profile builds on.
        self.hub_context(thread, session).await;
        Ok(())
    }

    /// Whether a project's sessions read its own config: yes once the user trusted it, no once they
    /// chose to run it without its config, and when they haven't chosen, yes if it has no OpenCode
    /// config of its own, else [`ErrorCode::Untrusted`] for the user to choose.
    pub(crate) async fn project_config(&self, project: &Project) -> Result<bool, RpcError> {
        match project.trust {
            ProjectTrust::Trusted => Ok(true),
            ProjectTrust::WithoutProjectConfig => Ok(false),
            ProjectTrust::Undecided => match config_of(&project.path).await? {
                None => Ok(true),
                Some(source) => Err(untrusted(&source)),
            },
        }
    }

    /// A thread whose agent reads its project's config may only prompt while the project has none,
    /// or the user trusted it: config can appear after the thread started.
    async fn check_config(&self, thread: &ThreadId) -> Result<(), RpcError> {
        let id = thread.clone();
        let found = self
            .read(move |store| {
                let thread = store.thread(&id)?;
                let project = match &thread {
                    Some(thread) => store.project(&thread.project)?,
                    None => None,
                };
                Ok::<_, StoreError>(thread.zip(project))
            })
            .await
            .map_err(internal)?;
        let Some((thread, project)) = found else {
            return Ok(());
        };
        managed::check(self.options.max_runtime_mode, thread.runtime_mode)?;
        if !thread.project_config || project.trust == ProjectTrust::Trusted {
            return Ok(());
        }
        let Some(source) = config_of(&project.path).await? else {
            return Ok(());
        };
        if project.trust == ProjectTrust::WithoutProjectConfig {
            return Err(RpcError::new(
                ErrorCode::Conflict,
                "This thread reads the folder's own OpenCode config, which you chose not to run. Start a new thread to keep going.",
            ));
        }
        Err(untrusted(&source))
    }

    pub(crate) async fn set_project_trust(&self, project: ProjectId, trust: ProjectTrust) -> Outcome {
        self.with(move |inner, live| {
            let stored = inner
                .store
                .project(&project)
                .map_err(internal)?
                .ok_or_else(|| not_found(format!("project {project}")))?;
            if stored.trust != trust {
                let batch = Batch {
                    events: vec![Event::ProjectTrustSet { project, trust }],
                    ..Batch::default()
                };
                inner.commit(live, batch)?;
            }
            Ok(Reply::Accepted)
        })
        .await
    }

    /// A mode is FTLL's own state: it takes effect from the next request the agent makes.
    pub(crate) async fn set_runtime_mode(&self, thread: ThreadId, mode: RuntimeMode) -> Outcome {
        managed::check(self.options.max_runtime_mode, mode)?;
        self.with(move |inner, live| {
            let stored = inner
                .store
                .thread(&thread)
                .map_err(internal)?
                .ok_or_else(|| not_found(format!("thread {thread}")))?;
            if stored.runtime_mode != mode {
                let batch = Batch {
                    events: vec![Event::ThreadRuntimeModeSet { thread, mode }],
                    ..Batch::default()
                };
                inner.commit(live, batch)?;
            }
            Ok(Reply::Accepted)
        })
        .await
    }

    /// Like a mode change, a revoked grant stops covering requests from the next one; requests it
    /// already let through stay answered.
    pub(crate) async fn revoke_grant(&self, thread: ThreadId, grant: PermissionGrant) -> Outcome {
        self.with(move |inner, live| {
            let stored = inner
                .store
                .thread(&thread)
                .map_err(internal)?
                .ok_or_else(|| not_found(format!("thread {thread}")))?;
            if stored.grants.contains(&grant) {
                let batch = Batch {
                    events: vec![Event::ThreadPermissionRevoked { thread, grant }],
                    ..Batch::default()
                };
                inner.commit(live, batch)?;
            }
            Ok(Reply::Accepted)
        })
        .await
    }

    /// Stop for `run` when the thread has no run of its own: it reaches the subagents that run
    /// started, if it is the thread's last run and something of theirs still waits. One Stop runs
    /// at a time per thread; another for the same run gets its outcome, and no run starts until it
    /// is done, so the backend's Stop can't reach one.
    pub(crate) async fn stop_subagents(&self, thread: ThreadId, run: RunId, session: SessionId) -> Outcome {
        let backend = self.backend()?.clone();
        let stopped = run.clone();
        let (claimed, claim_run) = (thread.clone(), run.clone());
        let claim = self
            .with(move |inner, _| {
                if let Some(claim) = inner.allowed.stopping.get(&claimed) {
                    return Ok(Err(claim.outcome.clone()));
                }
                let last = inner.store.last_run(&claimed).map_err(internal)?;
                let waits = last.as_ref() == Some(&claim_run)
                    && !inner.active.contains_key(&claimed)
                    && waits_on_subagents(&inner.store, &claimed);
                if !waits {
                    return Err(RpcError::new(ErrorCode::Conflict, "that run is not running"));
                }
                let (tx, rx) = watch::channel(None);
                let claim = StopClaim {
                    run: claim_run,
                    outcome: rx,
                };
                inner.allowed.stopping.insert(claimed, claim);
                Ok(Ok(tx))
            })
            .await?;
        let done = match claim {
            Ok(done) => done,
            Err(mut theirs) => {
                // Another Stop holds the claim: for this run, its outcome is ours.
                let same = self
                    .with({
                        let thread = thread.clone();
                        move |inner, _| inner.allowed.stopping.get(&thread).is_some_and(|c| c.run == run)
                    })
                    .await;
                if !same {
                    return Err(RpcError::new(ErrorCode::Conflict, "that run is not running"));
                }
                let outcome = theirs.wait_for(Option::is_some).await;
                return outcome.map_or_else(
                    |_| {
                        Err(RpcError::new(
                            ErrorCode::Internal,
                            "the Stop under way ended unexpectedly",
                        ))
                    },
                    |outcome| outcome.clone().unwrap_or(Ok(Reply::Accepted)),
                );
            }
        };
        // The run ended; the backend's Stop for it reaches only its subagents.
        let outcome = backend
            .interrupt(&session, &stopped)
            .await
            .map(|()| Reply::Accepted)
            .map_err(backend_error);
        self.with(move |inner, _| inner.allowed.stopping.remove(&thread))
            .await;
        done.send_replace(Some(outcome.clone()));
        outcome
    }

    pub(crate) async fn set_default_runtime_mode(&self, mode: RuntimeMode) -> Outcome {
        managed::check(self.options.max_runtime_mode, mode)?;
        self.with(move |inner, live| {
            if inner.store.default_runtime_mode().map_err(internal)? != mode {
                let batch = Batch {
                    events: vec![Event::DefaultRuntimeModeSet { mode }],
                    ..Batch::default()
                };
                inner.commit(live, batch)?;
            }
            Ok(Reply::Accepted)
        })
        .await
    }
}

/// Runs queued replies, [`REPLY_WORKERS`] at once, until the orchestrator is gone.
async fn work<B: Backend>(orchestrator: Weak<Orchestrator<B>>, mut jobs: mpsc::UnboundedReceiver<Job>) {
    let workers = Arc::new(Semaphore::new(REPLY_WORKERS));
    while let Some(job) = jobs.recv().await {
        let Ok(worker) = workers.clone().acquire_owned().await else {
            return;
        };
        let Some(this) = orchestrator.upgrade() else {
            return;
        };
        tokio::spawn(async move {
            let _done = Done(&this.approvals.outstanding);
            this.run(job).await;
            drop(worker);
        });
    }
}
