//! Turns client commands and backend events into events in the log.
//!
//! - Every write goes through [`Inner::commit`], which appends to the store and publishes the
//!   records to live subscribers under one lock, so subscribers see events in log order.
//! - Store work runs on Tokio's blocking pool ([`Orchestrator::with`]), never on an async worker.
//!   Backend calls (HTTP to OpenCode) run outside the lock.
//! - A request id runs at most once. A repeat waits for the first attempt if it is still going, and
//!   otherwise gets the outcome stored for it, success or error.
//! - In-memory maps change only after the commit that makes them true.

mod activity;
mod composer;
mod slots;
// Idle compaction (N3)
mod idle;
// Session import (N1)
mod import;
// Resume at reset (U6)
pub mod resume;

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use ftll_backend::{
    Backend, BackendError, BackendEvent, BackendEventKind, SessionConfig, SessionId, StartSession,
};
use ftll_protocol::git::WorkspaceChoice;
use ftll_protocol::{
    Command, ErrorCode, Event, EventRecord, ItemStatus, LogId, Reply, RequestId, RpcError, RunId, RunOutcome,
    Thread, ThreadId, TurnItem, TurnItemBody, TurnItemId,
};
use tokio::sync::{broadcast, mpsc, oneshot};

pub use crate::manage::Options;
use crate::store::{Batch, Outcome, Slot, Store, StoreError, now};
use crate::{approvals, projects, threads};

/// Live events buffered per subscriber before it falls behind and replays from the store.
const LIVE_BUFFER: usize = 1024;
/// Backend events applied in one transaction at most.
const BACKEND_BATCH: usize = 256;

pub(crate) type Live = broadcast::Sender<EventRecord>;

pub(crate) struct Inner {
    logins: Arc<crate::credentials::Logins>,
    pub(crate) store: Store,
    pub(crate) sessions: HashMap<SessionId, ThreadId>,
    /// Sessions that left `sessions` in this turn, for the backend to forget once it ends.
    unbound: Vec<SessionId>,
    /// Open backend items of active threads. Late updates find closed items in the store.
    pub(crate) keys: HashMap<(ThreadId, String), Slot>,
    pub(crate) active: HashMap<ThreadId, RunId>,
    /// The next item ordinal per thread, loaded from the store on first use.
    ordinals: HashMap<ThreadId, u64>,
    idle: idle::Timers,
    slots: slots::Slots,
    activity: activity::Activity,
    /// Runs going but not active: a user's run whose message waits while the agent does work of
    /// its own (a run the backend started meanwhile), newest last. Each ends by name; when the
    /// active run ends, the newest waiting one is active again.
    pub(crate) waiting: HashMap<ThreadId, Vec<RunId>>,
    // Sidebar & thread management
    /// Threads whose backend title strayed from the user's, to be set back.
    pub(crate) retitle: Vec<ThreadId>,
    // Approvals
    pub(crate) allowed: approvals::Allowed,
    /// Composer: a run opened for a message the backend was too busy to take. It stays the run
    /// going (so what comes next waits behind it) and stands in for the backend's own work: it ends
    /// when that work shows up as a run of its own, or with that work's outcome.
    unsent: HashMap<ThreadId, RunId>,
    /// Composer: user's runs that waited while the backend did work of its own: that work showed
    /// already, so a Busy answer for one of them has nothing left to stand in for.
    overtaken: std::collections::HashSet<RunId>,
    // S4
    /// Runs going that the backend started on its own ([`BackendEventKind::RunStarted`]).
    own: std::collections::HashSet<RunId>,
    /// Outbox reads of already shown work. Publish only if the read finds
    /// new work or a real terminal outcome.
    reserved: HashMap<RunId, composer::Replay>,
    /// A dead period already shown in an interrupted run, until its end.
    interrupted: HashMap<RunId, RunId>,
}

impl Inner {
    /// Whether `run` is going in `thread`, active or waiting.
    fn going(&self, thread: &ThreadId, run: &RunId) -> bool {
        self.active.get(thread) == Some(run)
            || self.waiting.get(thread).is_some_and(|runs| runs.contains(run))
    }

    /// Takes `run` off the thread's runs going. The active run's end makes the newest waiting run
    /// active again. Composer: the messages sent in it reached the backend; their outbox rows go.
    fn ended(&mut self, thread: &ThreadId, run: &RunId) -> Result<(), RpcError> {
        self.store.clear_sent(run).map_err(internal)?;
        self.reserved.remove(run);
        self.overtaken.remove(run);
        self.own.remove(run);
        if self.unsent.get(thread) == Some(run) {
            self.unsent.remove(thread);
        }
        if self.active.get(thread) == Some(run) {
            self.active.remove(thread);
            self.slots.wake();
            self.keys.retain(|(t, _), _| t != thread);
            if let Some(waiting) = self.waiting.get_mut(thread)
                && let Some(next) = waiting.pop()
            {
                self.active.insert(thread.clone(), next);
            }
        } else if let Some(waiting) = self.waiting.get_mut(thread) {
            waiting.retain(|r| r != run);
        }
        if self.waiting.get(thread).is_some_and(Vec::is_empty) {
            self.waiting.remove(thread);
        }
        Ok(())
    }
}

impl Inner {
    pub(crate) fn commit(&mut self, live: &Live, mut batch: Batch) -> Result<Vec<EventRecord>, RpcError> {
        for event in &mut batch.events {
            let (thread, login) = match event {
                Event::RunStarted { run } => (&run.thread, &mut run.login),
                Event::QueueAdded { thread, message } => (&*thread, &mut message.login),
                Event::QueueReturned { message, .. } => {
                    if let Some(item) = &message.item {
                        message.login = self.store.outbound_login(item).map_err(internal)?;
                    }
                    continue;
                }
                _ => continue,
            };
            if login.is_none()
                && let Some(stored) = self.store.thread(thread).map_err(internal)?
            {
                *login = self.logins.effective(&stored);
            }
        }
        self.slots.report(&mut batch.events);
        let relocated = batch.relocate.clone();
        let records = self.store.append(batch).map_err(internal)?;
        // The session map follows the log, as the store's `sessions` rows do: one session per
        // thread, bound by `thread.session_bound`, gone with a relocated or deleted thread.
        if let Some(source) = relocated {
            self.unbind(&source);
        }
        for record in &records {
            match &record.event {
                Event::ThreadSessionBound { thread, session, .. } => {
                    let session = SessionId(session.clone());
                    self.unbind(thread);
                    self.unbound.retain(|gone| *gone != session);
                    self.sessions.insert(session, thread.clone());
                }
                Event::ThreadDeleted { thread } => self.unbind(thread),
                _ => {}
            }
            // The daemon can close a card without its backend key. A late update
            // must read the committed status instead of a cached open slot.
            if let Event::ItemUpserted { item } = &record.event
                && item.status != ItemStatus::Running
            {
                self.keys.retain(|_, slot| slot.id != item.id);
            }
            self.slots.observe(&record.event);
            self.idle.observe(&record.event);
            self.activity.observe(&record.event);
            // No subscribers is fine.
            let _ = live.send(record.clone());
        }
        Ok(records)
    }

    /// Drops `thread`'s sessions from the map, noting them for the backend to forget.
    fn unbind(&mut self, thread: &ThreadId) {
        let gone: Vec<SessionId> = self
            .sessions
            .iter()
            .filter(|(_, owner)| *owner == thread)
            .map(|(session, _)| session.clone())
            .collect();
        for session in gone {
            self.sessions.remove(&session);
            self.unbound.push(session);
        }
    }

    /// Reserves the next ordinal in `thread`. A reservation a failed commit never used leaves a
    /// gap, which is harmless.
    pub(crate) fn next_ordinal(&mut self, thread: &ThreadId) -> Result<u64, RpcError> {
        let next = match self.ordinals.get(thread) {
            Some(next) => *next,
            None => self.store.next_ordinal(thread).map_err(internal)?,
        };
        self.ordinals.insert(thread.clone(), next + 1);
        Ok(next)
    }
}

pub struct Orchestrator<B> {
    inner: Arc<Mutex<Inner>>,
    live: Live,
    backend: Option<Arc<B>>,
    log: LogId,
    /// Requests running now, with the repeats waiting for their outcome.
    inflight: Waiters,
    composer: composer::Parts,
    slot_watcher: std::sync::Once,
    /// Store work runs on the calling task instead of the blocking pool. Deterministic, for
    /// simulations; a real daemon must not block its async workers on SQLite.
    inline: bool,
    // Sidebar & thread management
    pub(crate) options: Options,
    // git
    /// Worktrees, checkpoints and status watchers.
    pub git: crate::git::Git,
    pub(crate) sidebar: crate::manage::Locks,
    // terminal
    /// This machine's terminals, shared by every link.
    pub terminals: crate::terminal::Terminals,
    // Approvals
    pub(crate) approvals: approvals::Gates,
    /// Itself, for work a command leaves to run after its thread's gate is released (Approvals,
    /// Composer).
    pub(crate) me: std::sync::Weak<Self>,
    // Loadouts
    /// Where new runs are admitted; a config restart holds it closed.
    pub gate: Arc<crate::loadout::Gate>,
    // Hub core
    /// Where each thread's hub context comes from.
    pub hub: crate::hub::Hub,
    // Settings and providers
    /// The commander's settings as this machine last applied them, and its harness's server.
    pub settings: crate::settings::Live,
    // Files panel
    /// File indexes, save locks and content searches.
    pub files: crate::files::Files,
    // Projects and scripts
    /// Repository scripts running in threads' terminals.
    pub scripts: crate::scripts::Scripts,
    /// Clones running on this machine.
    pub clones: crate::clone::Clones,
    // Thread transfer (H9)
    /// Threads moving away, and where transfer blobs go.
    pub transfer: crate::transfer::Transfers,
    // S5
    /// The accounts runs use here, kept by [`crate::credentials::Credentials`].
    pub logins: Arc<crate::credentials::Logins>,
}

type Waiters = Mutex<HashMap<RequestId, Vec<oneshot::Sender<Outcome>>>>;

/// The attempt that owns a request id. Finishing hands its outcome to every repeat that waited;
/// dropping it unfinished (a panic) releases the id and tells them it failed.
struct Inflight<'a> {
    table: &'a Waiters,
    request: RequestId,
    /// Still owns the request id's entry. Once it has released it, a newer attempt may own one.
    armed: bool,
}

impl Inflight<'_> {
    fn finish(&mut self, outcome: &Outcome) {
        if !std::mem::replace(&mut self.armed, false) {
            return;
        }
        for waiter in lock(self.table).remove(&self.request).unwrap_or_default() {
            let _ = waiter.send(outcome.clone());
        }
    }
}

impl Drop for Inflight<'_> {
    fn drop(&mut self) {
        let failed = Err(RpcError::new(
            ErrorCode::Internal,
            "the first attempt of this request stopped without an outcome",
        ));
        self.finish(&failed);
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn internal(error: StoreError) -> RpcError {
    tracing::error!(%error, "store failure");
    RpcError::new(ErrorCode::Internal, error.to_string())
}

pub(crate) fn backend_error(error: BackendError) -> RpcError {
    let code = match error {
        BackendError::Unsupported { .. } => ErrorCode::Unsupported,
        _ => ErrorCode::Backend,
    };
    RpcError::new(code, error.to_string())
}

/// A missing generation model is recoverable in the editor. Never send the provider's
/// response body to the sheet or title banner.
pub(crate) fn draft_error(error: BackendError, model: Option<&str>) -> RpcError {
    let mut error = backend_error(error);
    if error.message.contains("ModelNotFoundError") || error.message.contains("HTTP 404") {
        // Session generation can use a different model than the thread's. Prefer the id
        // OpenCode actually tried when its ModelNotFoundError includes one.
        let reported = error.message.find('{').and_then(|start| {
            let body: serde_json::Value = serde_json::from_str(&error.message[start..]).ok()?;
            if body["_tag"] != "ModelNotFoundError" {
                return None;
            }
            let provider = body["providerID"].as_str()?;
            let name = body["modelID"].as_str()?;
            Some(format!("{provider}/{name}"))
        });
        let model = reported.as_deref().or(model).unwrap_or("This model");
        error.message = format!("{model} can't write drafts. Pick a text model, or finish this one by hand.");
    }
    error
}

pub(crate) fn not_found(what: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::NotFound, format!("no such {what}"))
}

/// Events that end `run`: every item it left running is closed, then the run finishes.
fn finish_run(
    inner: &Inner,
    thread: &ThreadId,
    run: &RunId,
    outcome: RunOutcome,
) -> Result<Vec<Event>, StoreError> {
    // A private reservation that stood in for a busy backend was never
    // published. It has no visible run to close.
    if inner.reserved.contains_key(run) {
        return Ok(Vec::new());
    }
    let mut events: Vec<Event> = inner
        .store
        .running_items(run)?
        .into_iter()
        // Transcript: a subagent's card and work belong to its child session's own period, which
        // can go on after this run (a background subagent): they stay open until the child says
        // how it ended, or a read-back of the child does. An ask of it stays answerable. The
        // backend closes a card whose child never started.
        .filter(|item| item.parent.is_none() && !matches!(item.body, TurnItemBody::Subagent { .. }))
        .map(|item| Event::ItemUpserted {
            item: threads::close(item, &outcome, now()),
        })
        .collect();
    events.push(Event::RunFinished {
        thread: thread.clone(),
        run: run.clone(),
        outcome,
    });
    Ok(events)
}

/// Appends `event`, joining it to the previous one when both append text to the same item.
fn push_merged(events: &mut Vec<Event>, event: Event) {
    if let (
        Some(Event::ItemTextAppended {
            item: last,
            text: joined,
            ..
        }),
        Event::ItemTextAppended { item, text, .. },
    ) = (events.last_mut(), &event)
        && last == item
    {
        joined.push_str(text);
        return;
    }
    events.push(event);
}

impl<B: Backend> Orchestrator<B> {
    /// Opens on `store`. Runs the last daemon left going can't still be going: they end as
    /// interrupted.
    pub fn new(store: Store, backend: Option<Arc<B>>) -> Result<Arc<Self>, StoreError> {
        Self::build(store, backend, Options::default(), false)
    }

    pub fn with_options(
        store: Store,
        backend: Option<Arc<B>>,
        options: Options,
    ) -> Result<Arc<Self>, StoreError> {
        Self::build(store, backend, options, false)
    }

    fn build(
        mut store: Store,
        backend: Option<Arc<B>>,
        options: Options,
        inline: bool,
    ) -> Result<Arc<Self>, StoreError> {
        let mut events = Vec::new();
        let outcome = RunOutcome::Interrupted {
            reason: "ftlld restarted".into(),
        };
        // Every item still open closes: a run's own, and (transcript) subagent cards and their
        // work, which outlive their runs only while a backend session reports them.
        let now = now();
        for item in store.open_items()? {
            events.push(Event::ItemUpserted {
                item: threads::close(item, &outcome, now),
            });
        }
        // Expiring a card returns its thread to idle. Finish interrupted runs last
        // so those threads still offer Resume after the restart.
        events.extend(approvals::expire_all(&store)?);
        for run in store.running_runs()? {
            events.push(Event::RunFinished {
                thread: run.thread.clone(),
                run: run.id.clone(),
                outcome: outcome.clone(),
            });
        }
        // A saved default may predate this machine's policy. Existing threads keep their
        // selected mode and cannot dispatch until the user chooses a permitted one.
        if let Some(max) = options.max_runtime_mode
            && approvals::managed::check(Some(max), store.default_runtime_mode()?).is_err()
        {
            events.push(Event::DefaultRuntimeModeSet { mode: max });
        }
        if !events.is_empty() {
            store.append(Batch {
                events,
                ..Batch::default()
            })?;
        }
        let sessions = store.sessions()?.into_iter().map(|(t, s)| (s, t)).collect();
        let composer = composer::Parts::new(&store)?;
        let settings = crate::settings::Live::default();
        let slots = slots::Slots::load(&store, settings.slots.clone())?;
        // Thread transfer (H9)
        let transfer = crate::transfer::Transfers::load(&store)?;
        let log = store.log().clone();
        let logins = Arc::new(crate::credentials::Logins::default());
        Ok(Arc::new_cyclic(|me| Self {
            inner: Arc::new(Mutex::new(Inner {
                logins: logins.clone(),
                store,
                sessions,
                unbound: Vec::new(),
                keys: HashMap::new(),
                waiting: HashMap::new(),
                unsent: HashMap::new(),
                overtaken: std::collections::HashSet::new(),
                own: std::collections::HashSet::new(),
                reserved: HashMap::new(),
                interrupted: HashMap::new(),
                active: HashMap::new(),
                ordinals: HashMap::new(),
                slots,
                idle: idle::Timers::default(),
                activity: activity::Activity::default(),
                retitle: Vec::new(),
                allowed: approvals::Allowed::with_limit(options.max_runtime_mode),
            })),
            live: broadcast::channel(LIVE_BUFFER).0,
            backend,
            log,
            inflight: Mutex::default(),
            inline,
            options,
            sidebar: crate::manage::Locks::default(),
            git: crate::git::Git::default(),
            terminals: crate::terminal::Terminals::default(),
            approvals: approvals::Gates::default(),
            me: me.clone(),
            gate: Arc::default(),
            hub: crate::hub::Hub::default(),
            // Settings and providers
            settings,
            slot_watcher: std::sync::Once::new(),
            composer,
            // Files panel
            files: crate::files::Files::default(),
            // Projects and scripts
            scripts: crate::scripts::Scripts::default(),
            clones: crate::clone::Clones::default(),
            // Thread transfer (H9)
            transfer,
            logins,
        }))
    }

    /// Like [`Orchestrator::new`], but store work runs on the calling task: no threads, so a
    /// simulation on a single-threaded runtime replays exactly from its seed.
    pub fn new_inline(store: Store, backend: Option<Arc<B>>) -> Result<Arc<Self>, StoreError> {
        Self::build(store, backend, Options::default(), true)
    }

    /// For simulations: stops this daemon as a crash would, mid-flight. Work it still has going
    /// finds a blank store, no sessions and no runs, so nothing it does lands anywhere.
    #[doc(hidden)]
    pub fn halt(&self) {
        let mut inner = lock(&self.inner);
        if let Ok(blank) = Store::open_in_memory() {
            inner.slots.clear();
            inner.store = blank;
        }
        inner.sessions.clear();
        inner.active.clear();
        inner.activity = activity::Activity::default();
        inner.waiting.clear();
        inner.unsent.clear();
        inner.reserved.clear();
        inner.interrupted.clear();
    }

    pub fn log(&self) -> &LogId {
        &self.log
    }

    pub(crate) async fn load(&self) -> ftll_protocol::machine::Load {
        self.with(|inner, _| {
            let threads = inner.active.len();
            let runs = threads + inner.waiting.values().map(Vec::len).sum::<usize>();
            ftll_protocol::machine::Load {
                running_runs: u32::try_from(runs).unwrap_or(u32::MAX),
                running_threads: u32::try_from(threads).unwrap_or(u32::MAX),
            }
        })
        .await
    }

    /// Subscribe before reading a snapshot, so nothing committed in between is missed.
    pub fn live(&self) -> broadcast::Receiver<EventRecord> {
        self.live.subscribe()
    }

    /// Live subscribers right now. Each open subscription holds one.
    pub fn live_subscribers(&self) -> usize {
        self.live.receiver_count()
    }

    /// Runs `f` on the store, on the blocking pool.
    pub(crate) async fn with<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Inner, &Live) -> T + Send + 'static,
    ) -> T {
        let (out, unbound) = if self.inline {
            let mut inner = lock(&self.inner);
            let out = f(&mut inner, &self.live);
            (out, std::mem::take(&mut inner.unbound))
        } else {
            let inner = self.inner.clone();
            let live = self.live.clone();
            joined(tokio::task::spawn_blocking(move || {
                let mut inner = lock(&inner);
                let out = f(&mut inner, &live);
                (out, std::mem::take(&mut inner.unbound))
            }))
            .await
        };
        if let Some(backend) = &self.backend {
            for session in &unbound {
                backend.forget_session(session);
            }
        }
        out
    }

    pub async fn read<T: Send + 'static>(&self, f: impl FnOnce(&Store) -> T + Send + 'static) -> T {
        self.with(move |inner, _| f(&inner.store)).await
    }

    pub(crate) fn backend(&self) -> Result<&Arc<B>, RpcError> {
        self.backend
            .as_ref()
            .ok_or_else(|| RpcError::new(ErrorCode::Backend, "this satellite runs without an agent backend"))
    }

    pub(crate) async fn session(&self, thread: &ThreadId) -> Result<SessionId, RpcError> {
        let thread = thread.clone();
        self.read(move |store| {
            if store.thread(&thread).map_err(internal)?.is_none() {
                return Err(not_found(format!("thread {thread}")));
            }
            store.session(&thread).map_err(internal)?.ok_or_else(|| {
                RpcError::new(
                    ErrorCode::Backend,
                    format!("thread {thread} has no backend session"),
                )
            })
        })
        .await
    }

    /// Runs `command` once per request id; see the module docs. The work runs as its own task, so
    /// a caller that goes away (or is cancelled) never leaves the request half done or its repeats
    /// waiting forever.
    pub async fn handle(self: &Arc<Self>, request: RequestId, command: Command) -> Outcome {
        let this = self.clone();
        match tokio::spawn(async move { this.handle_owned(request, command).await }).await {
            Ok(outcome) => outcome,
            Err(_) => Err(RpcError::new(
                ErrorCode::Internal,
                "the command failed unexpectedly",
            )),
        }
    }

    async fn handle_owned(&self, request: RequestId, command: Command) -> Outcome {
        // Cleanup (N3): a thread given work gets its cleaned-up worktree back first.
        if let Some(thread) = crate::git::cleanup::wants_checkout(&command) {
            self.unpark(thread).await?;
        }
        // Reads that change nothing need no receipt (git's: a diff can be large); an attachment's
        // bytes are never kept as one. Files panel: nor are file reads and searches.
        if matches!(command, Command::ProjectList | Command::AttachmentRead { .. } | Command::ThreadLogins { .. })
            || crate::git::is_read(&command)
            || crate::files::is_read(&command)
            // Projects and scripts
            || matches!(&command, Command::Repo(repo) if repo.is_read())
            // Diagnostics (N3/S5)
            || matches!(&command, Command::Machine(ftll_protocol::machine::Command::Diagnose { .. }))
        {
            return self.execute(request, command).await;
        }
        // Settings and providers: asking the harness keeps no receipt; a catalog is large.
        if let Command::Provider(command) = &command
            && !command.changes()
        {
            return self.execute(request, Command::Provider(command.clone())).await;
        }
        let waiting = match lock(&self.inflight).entry(request.clone()) {
            Entry::Occupied(mut first) => {
                let (tx, rx) = oneshot::channel();
                first.get_mut().push(tx);
                Some(rx)
            }
            Entry::Vacant(slot) => {
                slot.insert(Vec::new());
                None
            }
        };
        if let Some(rx) = waiting {
            return rx.await.unwrap_or_else(|_| {
                Err(RpcError::new(
                    ErrorCode::Internal,
                    "the first attempt of this request stopped without an outcome",
                ))
            });
        }
        // Releases the request id however this attempt ends, a panic included.
        let mut owner = Inflight {
            table: &self.inflight,
            request: request.clone(),
            armed: true,
        };
        let id = request.clone();
        let outcome = match self.read(move |store| store.receipt(&id)).await {
            Ok(Some(outcome)) => outcome,
            Ok(None) => {
                let outcome = self.execute(request.clone(), command).await;
                // Transient failures leave no receipt. A deadline-bound brief is still
                // in the Construct's errand table, ready to retry with the same id.
                if !matches!(&outcome, Err(error) if matches!(error.code, ErrorCode::Internal | ErrorCode::NoThreadSlot))
                {
                    let (id, saved) = (request.clone(), outcome.clone());
                    let stored = self
                        .with(move |inner, _| inner.store.save_receipt(&id, &saved))
                        .await;
                    if let Err(error) = stored {
                        tracing::error!(%error, "could not store a command outcome");
                    }
                }
                outcome
            }
            Err(error) => Err(internal(error)),
        };
        owner.finish(&outcome);
        outcome
    }

    async fn execute(&self, request: RequestId, command: Command) -> Outcome {
        // Thread transfer (H9): a thread moving away takes no more work here.
        if let Some(thread) = crate::transfer::changes(&command) {
            self.transfer.refuse(thread)?;
        }
        match command {
            // Per-thread login
            #[cfg(unix)]
            Command::ThreadLogins { thread } => self.thread_logins(thread).await,
            #[cfg(unix)]
            Command::ThreadLoginSet { thread, revision, selection } => {
                self.set_thread_login(request, thread, revision, selection).await
            }
            #[cfg(not(unix))]
            Command::ThreadLogins { .. } | Command::ThreadLoginSet { .. } => {
                Err(RpcError::new(ErrorCode::Unsupported, "Thread logins aren't available on this machine."))
            }
            Command::ProjectList => Ok(Reply::Projects {
                projects: self.read(|store| store.projects()).await.map_err(internal)?,
            }),
            Command::ProjectAdd { path } => {
                let path = projects::resolve(&path)?;
                // Repos, not folders (G1): what the folder is, as git goes.
                let seen = {
                    let path = path.clone();
                    tokio::task::spawn_blocking(move || projects::inspect(&path))
                        .await
                        .unwrap_or_default()
                };
                self.with(move |inner, live| {
                    let (project, events) = match inner.store.project_by_path(&path).map_err(internal)? {
                        Some(existing) => (existing, Vec::new()),
                        None => {
                            let mut project = projects::new_project(path, now());
                            projects::apply(&mut project, &seen, false);
                            let event = Event::ProjectAdded {
                                project: project.clone(),
                            };
                            (project, vec![event])
                        }
                    };
                    let reply = Reply::Project { project };
                    let batch = Batch {
                        events,
                        receipt: Some((request, reply.clone())),
                        ..Batch::default()
                    };
                    inner.commit(live, batch)?;
                    Ok(reply)
                })
                .await
            }
            command @ (Command::ThreadCreate { .. } | Command::ThreadImport { .. }) => {
                let (project, title, model, workspace, history) = match command {
                    Command::ThreadCreate { project, title, model, workspace } => (project, title, model, workspace, Vec::new()),
                    Command::ThreadImport { project, model, messages, repositories } => {
                        let title = import::title(&messages)?;
                        (project, Some(title), model, WorkspaceChoice::Repositories { members: repositories.unwrap_or_default() }, messages)
                    }
                    _ => unreachable!("thread creation"),
                };
                crate::credentials::dispatch::check_model(model.as_deref())?;
                let project = self
                    .read(move |store| store.project(&project).map(|found| found.ok_or(project)))
                    .await
                    .map_err(internal)?
                    .map_err(|project| not_found(format!("project {project}")))?;
                let backend = self.backend()?;
                let runtime_mode = self
                    .read(|store| store.default_runtime_mode())
                    .await
                    .map_err(internal)?;
                let (workspace, layout) = match workspace {
                    WorkspaceChoice::Repositories { members } => (WorkspaceChoice::Local, members),
                    other => (other, Vec::new()),
                };
                let choice = (workspace.clone(), project.clone());
                let (prepared, project_config) = if layout.is_empty() {
                    // Approvals: a project whose config loads plugins needs the user's choice first.
                    let project_config = self.project_config(&project).await?;
                    // Projects and scripts: so does one whose repo config sets worktrees up; a new
                    // worktree from the current branch starts from it brought up to date.
                    self.scripts_setup_check(&project, &workspace).await?;
                    if matches!(workspace, WorkspaceChoice::NewWorktree { base: None })
                        && let Err(why) = self.auto_pull(&project).await
                    {
                        tracing::debug!(project = %project.name, %why, "didn't pull the default branch");
                    }
                    // git: a new worktree is made (or a retry's found) before the session starts in it.
                    // `prepared` holds the repository until the thread is recorded.
                    let config = self.git.config();
                    let prepared = crate::git::workspace::prepare(
                        &request,
                        &project,
                        &workspace,
                        title.as_deref(),
                        &config,
                        &self.git,
                    )
                    .await?;
                    (prepared, project_config)
                } else {
                    // The container has no project config of its own. Never load a
                    // member's plugins or start setup scripts at the shared root.
                    (self.prepare_group(&project, &request, &workspace, layout, None).await?, false)
                };
                let workspace = prepared.workspace.clone();
                let directory = workspace
                    .as_ref()
                    .map_or(project.path.clone(), |w| w.path.clone());
                let session = backend
                    .start_session(StartSession {
                        directory,
                        config: SessionConfig {
                            model: model.clone(),
                            ..SessionConfig::default()
                        },
                        project_config,
                    })
                    .await
                    .map_err(backend_error)?;
                let mut thread = Thread {
                    runtime_mode,
                    project_config,
                    ..threads::new_thread(project.id, backend.id(), model, title, now())
                };
                thread.workspace = workspace.map(Box::new);
                // Git actions: a thread made for a pull request starts linked to it.
                thread.pr = prepared.pr.clone();
                // Sidebar & thread management
                thread.sidebar.can = crate::manage::abilities(backend.capabilities());
                let backend_id = backend.id().to_owned();
                self.approvals.prepared(thread.id.clone());
                let created = thread.clone();
                let created_reply = self.with(move |inner, live| {
                    let reply = Reply::Thread {
                        thread: thread.clone(),
                    };
                    let batch = Batch {
                        events: import::creation(&thread, history),
                        session: Some((thread.id.clone(), backend_id, session.clone())),
                        fresh: true,
                        receipt: Some((request, reply.clone())),
                        ..Batch::default()
                    };
                    inner.commit(live, batch)?;
                    Ok(reply)
                })
                .await;
                // Projects and scripts: the new worktree's setup scripts start.
                if created_reply.is_ok() && created.workspace.as_ref().is_none_or(|w| w.repositories.is_empty()) {
                    self.scripts_after_create(&created, &choice.1, &choice.0);
                }
                created_reply
            }
            // Composer
            command @ (Command::MessageSend { .. }
            | Command::ModelList { .. }
            | Command::SlashCommandList { .. }
            // Usage limits (U6)
            | Command::UsageLimits { .. }
            | Command::FileSearch { .. }
            | Command::ThreadConfigure { .. }
            | Command::ThreadCompact { .. }
            | Command::ThreadSuggest { .. }
            | Command::ThreadClear { .. }
            | Command::ThreadRewind { .. }
            | Command::SlashCommandRun { .. }
            | Command::QueueSendNow { .. }
            | Command::QueueUpdate { .. }
            | Command::QueueRemove { .. }
            | Command::QueueMove { .. }
            | Command::DeliveryRetry { .. }
            | Command::DeliveryDiscard { .. }
            | Command::AttachmentRead { .. }) => self.handle_composer(request, command).await,
            Command::RunInterrupt { thread, run } => {
                let session = self.session(&thread).await?;
                let backend = self.backend()?;
                let (t, r) = (thread.clone(), run.clone());
                let running = self
                    .with(move |inner, _| {
                        let going = inner.going(&t, &r);
                        // Composer: what it was sent is not sent again after a restart.
                        if going {
                            let active = (inner.active.get(&t) == Some(&r)).then_some(&t);
                            inner.store.stopped(&r, active).map_err(internal)?;
                        }
                        Ok::<_, RpcError>(going)
                    })
                    .await?;
                if !running {
                    // Approvals: with no run of its own going, a thread may still wait on the
                    // subagents its last run started; Stop for that run reaches them
                    // (`approvals::stop_subagents`).
                    return self.stop_subagents(thread, run, session).await;
                }
                let run_id = run;
                backend
                    .interrupt(&session, &run_id)
                    .await
                    .map_err(backend_error)?;
                Ok(Reply::Accepted)
            }
            Command::ApprovalRespond {
                thread,
                approval,
                decision,
            } => self.respond_approval(thread, approval, decision).await,
            // Approvals
            Command::QuestionRespond {
                thread,
                request: id,
                answers,
                files,
            } => self.respond_question(thread, id, answers, files).await,
            Command::ThreadRuntimeModeSet { thread, mode } => self.set_runtime_mode(thread, mode).await,
            Command::DefaultRuntimeModeSet { mode } => self.set_default_runtime_mode(mode).await,
            Command::ThreadGrantRevoke { thread, grant } => self.revoke_grant(thread, grant).await,
            Command::ProjectTrustSet { project, trust } => self.set_project_trust(project, trust).await,
            // Sidebar & thread management
            Command::ThreadResume { thread, after } => {
                let text = crate::manage::RESUME_TEXT.to_owned();
                self.send_checked(request, thread, text, crate::manage::Admit::Resume { after })
                    .await
            }
            // Resume at reset (U6)
            Command::ThreadResumeAt { thread, resume } => self.set_resume_at(request, thread, resume).await,
            command @ (Command::ThreadRename { .. }
            | Command::ThreadRegenerateTitle { .. }
            | Command::ThreadShelve { .. }
            | Command::ThreadRestore { .. }
            | Command::ThreadReorder { .. }
            | Command::ThreadMarkRead { .. }
            | Command::ThreadMarkUnread { .. }
            // Thread groups (N1)
            | Command::ThreadGroupSet { .. }
            | Command::ThreadDelete { .. }
            | Command::ThreadSideChat { .. }
            | Command::ThreadMoveProject { .. }
            | Command::ThreadFork { .. }
            | Command::ThreadSearch { .. }
            | Command::ScratchCreate { .. }
            | Command::ProjectPromote { .. }
            // Project identity (N1)
            | Command::ProjectIdentity { .. }
            | Command::ProjectPin { .. }
            | Command::ProjectArchive { .. }) => self.manage(request, command).await,
            // git
            command @ (Command::GitRefresh { .. }
            | Command::GitRefs { .. }
            | Command::GitBranchCreate { .. }
            | Command::GitSwitch { .. }
            | Command::GitWorktrees { .. }
            | Command::GitWorktreeRemove { .. }
            | Command::GitDiff { .. }
            | Command::GitCommits { .. }
            | Command::GitPushPreview { .. }
            // Git actions
            | Command::GitMessage { .. }
            | Command::GitAction { .. }
            | Command::GitForge { .. }
            | Command::GitPrLink { .. }
            | Command::GitPrUnlink { .. }
            | Command::GitPrWatch { .. }
            | Command::GitPrRefresh { .. }
            | Command::GitPrResolve { .. }) => self.git_command(request, command).await,
            // Commander
            Command::ProjectAttach { project, path } => {
                projects::check_id(&project)?;
                let path = projects::resolve(&path)?;
                // Repos, not folders (G1): what the folder is, as git goes.
                let seen = {
                    let path = path.clone();
                    tokio::task::spawn_blocking(move || projects::inspect(&path))
                        .await
                        .unwrap_or_default()
                };
                self.with(move |inner, live| {
                    let reply = |project| Reply::Project { project };
                    if let Some(existing) = inner.store.project_by_path(&path).map_err(internal)? {
                        if existing.id != project {
                            return Err(RpcError::new(
                                ErrorCode::Conflict,
                                format!("{path} is already project {} on this machine", existing.name),
                            ));
                        }
                        let reply = reply(existing);
                        let batch = Batch {
                            receipt: Some((request, reply.clone())),
                            ..Batch::default()
                        };
                        inner.commit(live, batch)?;
                        return Ok(reply);
                    }
                    if let Some(other) = inner.store.project(&project).map_err(internal)? {
                        return Err(RpcError::new(
                            ErrorCode::Conflict,
                            format!("this machine already holds {} at {}", other.name, other.path),
                        ));
                    }
                    let mut added = projects::with_id(project, path, now());
                    projects::apply(&mut added, &seen, false);
                    let reply = reply(added.clone());
                    let batch = Batch {
                        events: vec![Event::ProjectAdded { project: added }],
                        receipt: Some((request, reply.clone())),
                        ..Batch::default()
                    };
                    inner.commit(live, batch)?;
                    Ok(reply)
                })
                .await
            }
            // Settings and providers
            Command::Provider(command) => self.provider(command).await,
            // Files panel
            Command::Files(command) => self.files_command(command).await,
            // Pull requests (N3)
            Command::Pulls(command) => self.pulls_command(command).await,
            // Issues (N3)
            Command::Issues(command) => self.issues_command(command).await,
            // Projects and scripts
            Command::Repo(command) => self.repo(request, command).await,
            // Thread transfer (H9): the commander's steps of a move.
            Command::Transfer(command) => self.transfer_step(request, command).await,
            // Diagnostics (N3/S5)
            Command::Machine(ftll_protocol::machine::Command::Diagnose { machine }) => {
                // The commander names the machine it forwards to.
                let Some(machine) = machine else {
                    return Err(RpcError::new(ErrorCode::BadRequest, "machine.diagnose names its machine"));
                };
                let Some(doctor) = &self.options.doctor else {
                    return Err(RpcError::new(
                        ErrorCode::Unsupported,
                        "This machine's FTLL can't run ftll doctor for the app.",
                    ));
                };
                let findings = doctor.run().await?;
                Ok(Reply::Diagnosis {
                    diagnosis: ftll_protocol::machine::Diagnosis {
                        machine,
                        at: now(),
                        findings,
                    },
                })
            }
            // Commander: its subjects' commands (machines, hubs, captains…) run there, not here.
            _ => Err(RpcError::new(
                ErrorCode::Unsupported,
                "that command is for the construct, not a machine",
            )),
        }
    }

    pub(crate) async fn fail_run(&self, thread: ThreadId, run: RunId, message: String) {
        let outcome = RunOutcome::Failed {
            message: message.clone(),
        };
        self.end_run(thread, run, outcome, Some(message)).await;
    }

    /// Ends `run`, if it is still going, with `outcome`, and an error item for `error`. A run
    /// waiting behind it is active again.
    async fn end_run(&self, thread: ThreadId, run: RunId, outcome: RunOutcome, error: Option<String>) {
        let owner = thread.clone();
        let result = self
            .with(move |inner, live| {
                if !inner.going(&thread, &run) {
                    return Ok(false);
                }
                composer::publish_replay(inner, live, &thread, &run)?;
                let mut events = Vec::new();
                if let Some(message) = error {
                    let error = TurnItem {
                        id: threads::new_item_id(),
                        thread: thread.clone(),
                        run: Some(run.clone()),
                        ordinal: inner.next_ordinal(&thread)?,
                        status: ItemStatus::Failed,
                        body: TurnItemBody::Error { message },
                        parent: None,
                        started_at: Some(now()),
                        ended_at: Some(now()),
                    };
                    events.push(Event::ItemUpserted { item: error });
                }
                events.extend(finish_run(inner, &thread, &run, outcome).map_err(internal)?);
                inner.commit(
                    live,
                    Batch {
                        events,
                        ..Batch::default()
                    },
                )?;
                inner.ended(&thread, &run)?;
                Ok::<_, RpcError>(!inner.active.contains_key(&thread))
            })
            .await;
        match result {
            // Idle now: a queue held behind it may be due.
            Ok(true) => {
                if let Some(me) = self.me.upgrade() {
                    tokio::spawn(me.drain_if_due(owner));
                }
            }
            Ok(false) => {}
            Err(error) => tracing::error!(%error, "could not record the end of a run"),
        }
    }

    /// Applies backend events in one transaction where it can. Events for sessions no thread owns
    /// are dropped. Returns the threads whose run just completed with messages queued.
    pub async fn on_backend(&self, batch: Vec<BackendEvent>) -> Vec<ThreadId> {
        let mut drains = Vec::new();
        // S5: a run's end or error reads the accounts and, for a thread without a model, the
        // settings.
        let ends = batch
            .iter()
            .any(|event| {
                matches!(
                    event.kind,
                    BackendEventKind::RunFinished { .. }
                        | BackendEventKind::Item {
                            body: TurnItemBody::Error { .. },
                            ..
                        }
                )
            })
            .then(|| Ends {
                logins: self.logins.clone(),
                settings: self.settings.get(),
            });
        let (result, allowed) = self
            .with(move |inner, live| {
                let result = apply_backend(inner, live, ends.as_ref(), batch, &mut drains).map(|()| drains);
                (result, inner.allowed.take())
            })
            .await;
        // Sidebar & thread management
        self.queue_retitles().await;
        // Approvals: let through what the thread's mode or grants allow.
        self.let_through(allowed);
        result.unwrap_or_else(|error| {
            tracing::error!(%error, "could not record backend events");
            Vec::new()
        })
    }

    /// Applies backend events, in batches of what has queued up, until every sender is gone.
    pub async fn follow_backend(self: Arc<Self>, events: mpsc::UnboundedReceiver<BackendEvent>) {
        tokio::select! {
            () = self.follow_activity() => {}
            () = self.consume_backend(events) => {}
        }
    }

    async fn consume_backend(self: &Arc<Self>, mut events: mpsc::UnboundedReceiver<BackendEvent>) {
        while let Some(first) = events.recv().await {
            let mut batch = vec![first];
            while batch.len() < BACKEND_BATCH {
                match events.try_recv() {
                    Ok(event) => batch.push(event),
                    Err(_) => break,
                }
            }
            for thread in self.on_backend(batch).await {
                tokio::spawn(self.clone().drain_queue(thread));
            }
        }
    }
}

/// Where `key` landed in `thread`: this batch first, then the cache, then the store.
fn find_slot(
    inner: &Inner,
    new_keys: &[((ThreadId, String), Slot)],
    slot_key: &(ThreadId, String),
) -> Result<Option<Slot>, RpcError> {
    if let Some((_, slot)) = new_keys.iter().rev().find(|(k, _)| k == slot_key) {
        return Ok(Some(slot.clone()));
    }
    if let Some(slot) = inner.keys.get(slot_key) {
        return Ok(Some(slot.clone()));
    }
    inner.store.slot(&slot_key.0, &slot_key.1).map_err(internal)
}

/// After a restart the mapper can forget a tool's call while the stored
/// item still knows it. A shared recovery card can replace only the same
/// child's unclaimed card. A specific call can still correct a guess.
fn resolve_parent(
    inner: &Inner,
    new_keys: &[((ThreadId, String), Slot)],
    thread: &ThreadId,
    parent: Option<String>,
    previous: Option<&TurnItemId>,
) -> Result<Option<TurnItemId>, RpcError> {
    let Some(key) = parent else { return Ok(None) };
    if let Some(previous) = previous {
        if key.starts_with(ftll_backend::UNCLAIMED_CARD_PREFIX) {
            return Ok(None);
        }
        if let Some(child) = key.strip_prefix(ftll_backend::SHARED_CARD_PREFIX) {
            let guess = format!("{}{child}", ftll_backend::UNCLAIMED_CARD_PREFIX);
            let unclaimed = find_slot(inner, new_keys, &(thread.clone(), guess))?;
            if unclaimed.is_none_or(|slot| slot.id != *previous) {
                return Ok(None);
            }
        }
    }
    Ok(find_slot(inner, new_keys, &(thread.clone(), key))?.map(|slot| slot.id))
}

/// Applies backend events. The same item can arrive more than once (read back after a dropped
/// stream, then live), so items are found by their backend key, and a closed item neither reopens
/// nor grows.
/// What a run's end needs beyond the store (S5).
struct Ends {
    logins: Arc<crate::credentials::Logins>,
    settings: ftll_protocol::settings::MachineSettings,
}

impl Ends {
    /// The model `thread` runs on: its own, else the one its project's settings choose.
    fn model(&self, store: &Store, thread: &ThreadId) -> Option<String> {
        let found = store.thread(thread).ok().flatten()?;
        found.model.or_else(|| {
            let chosen = self.settings.text("models.text", Some(&found.project));
            (!chosen.is_empty()).then_some(chosen)
        })
    }

    /// Marks the account `thread`'s run used and, if the run failed on that account's login,
    /// says so in the account's words instead of the provider's.
    fn ended(&self, store: &Store, thread: &ThreadId, run: &RunId, outcome: RunOutcome) -> RunOutcome {
        let model = self.model(store, thread);
        let login = store.run_login(run).ok().flatten();
        if let Some(login) = &login {
            self.logins.ran_as(login.account.clone(), now());
        } else {
            self.logins.ran(model.as_deref(), now());
        }
        match outcome {
            RunOutcome::Failed { message } => RunOutcome::Failed {
                message: self
                    .logins
                    .explain_login(model.as_deref(), login.as_ref(), &message)
                    .unwrap_or(message),
            },
            other => other,
        }
    }

    /// An error item of `thread`'s, in the account's words when its login is why.
    fn error(
        &self,
        store: &Store,
        thread: &ThreadId,
        run: Option<&RunId>,
        body: TurnItemBody,
    ) -> TurnItemBody {
        match body {
            TurnItemBody::Error { message } => {
                let model = self.model(store, thread);
                let login = run.and_then(|r| store.run_login(r).ok().flatten());
                TurnItemBody::Error {
                    message: self
                        .logins
                        .explain_login(model.as_deref(), login.as_ref(), &message)
                        .unwrap_or(message),
                }
            }
            other => other,
        }
    }
}

fn apply_backend(
    inner: &mut Inner,
    live: &Live,
    ends: Option<&Ends>,
    batch: Vec<BackendEvent>,
    drains: &mut Vec<ThreadId>,
) -> Result<(), RpcError> {
    let mut events = Vec::new();
    // Keys placed in this batch, cached once it commits.
    let mut new_keys: Vec<((ThreadId, String), Slot)> = Vec::new();
    let mut batch: std::collections::VecDeque<BackendEvent> = batch.into();
    while let Some(event) = batch.pop_front() {
        let session = event.session.clone();
        let Some(thread) = inner.sessions.get(&event.session).cloned() else {
            tracing::debug!(session = %event.session, "event for a session no thread owns");
            continue;
        };
        let mut named = event.run.clone();
        if let BackendEventKind::PeriodLost { messages, keys } = &event.kind {
            if let Some(run) = &named
                && (!inner.going(&thread, run) || inner.reserved.contains_key(run))
            {
                let mut owner = None;
                for key in keys {
                    owner = inner.store.interrupted_owner(&thread, key).map_err(internal)?;
                    if owner.is_some() {
                        break;
                    }
                }
                if owner.is_none() {
                    for id in messages {
                        owner = inner.store.shown_run(&thread, id).map_err(internal)?;
                        if owner.is_some() {
                            break;
                        }
                    }
                }
                if let Some(owner) = owner {
                    inner.interrupted.insert(run.clone(), owner);
                }
            }
            continue;
        }
        if let Some(run) = &named {
            if let Some(owner) = inner.interrupted.get(run).cloned() {
                match &event.kind {
                    BackendEventKind::RunFinished { .. } => {
                        commit_backend(inner, live, std::mem::take(&mut events), &mut new_keys)?;
                        if let Some(replay) = inner.reserved.get(run) {
                            inner.store.delivered(&replay.prompt).map_err(internal)?;
                            for item in &replay.steers {
                                inner.store.clear_sent_item(item).map_err(internal)?;
                            }
                            inner.ended(&thread, run)?;
                        }
                        inner.interrupted.remove(run);
                        continue;
                    }
                    BackendEventKind::RunStarted
                    | BackendEventKind::RunRecovered
                    | BackendEventKind::RequestRecovered { .. }
                    | BackendEventKind::Item {
                        body: TurnItemBody::Error { .. },
                        ..
                    } => continue,
                    _ => named = Some(owner),
                }
            } else if inner.reserved.contains_key(run)
                && matches!(
                    event.kind,
                    // A replay can move a decided card before its tool arrives.
                    BackendEventKind::RequestRecovered { .. }
                        | BackendEventKind::Item { .. }
                        | BackendEventKind::TextDelta { .. }
                        | BackendEventKind::RunFinished { .. }
                )
            {
                commit_backend(inner, live, std::mem::take(&mut events), &mut new_keys)?;
                composer::publish_replay(inner, live, &thread, run)?;
            }
        }
        // S4: a run of the backend's own told from its history, over already.
        let recovered = matches!(event.kind, BackendEventKind::RunRecovered);
        match event.kind {
            BackendEventKind::PeriodLost { .. } => unreachable!(),
            BackendEventKind::Item {
                key,
                status,
                body,
                parent,
            } => {
                let open = status == ItemStatus::Running;
                let body = match ends {
                    Some(ends) if matches!(body, TurnItemBody::Error { .. }) => ends.error(
                        &inner.store,
                        &thread,
                        named.as_ref().or_else(|| inner.active.get(&thread)),
                        body,
                    ),
                    _ => body,
                };
                // A loose child update can arrive while a replay waits for
                // read-back. Only the original run is visible at that point.
                let active = inner
                    .active
                    .get(&thread)
                    .map(|run| inner.reserved.get(run).map_or(run, |replay| &replay.owner));
                // Usage is cumulative within a run. OpenCode reuses "usage" in every
                // execution, so a thread-wide key would move the previous turn's totals.
                let key = if matches!(body, TurnItemBody::Usage { .. }) {
                    let owner = match named.as_ref().or(active) {
                        Some(run) => Some(run.clone()),
                        None => inner.store.last_run(&thread).map_err(internal)?,
                    };
                    match owner {
                        Some(run) => format!("ftll:usage:{run}"),
                        None => key,
                    }
                } else {
                    key
                };
                let slot_key = (thread.clone(), key);
                let mut known = find_slot(inner, &new_keys, &slot_key)?;
                let previous = known.as_ref().and_then(|slot| slot.parent.as_ref());
                let parent = resolve_parent(inner, &new_keys, &thread, parent, previous)?;
                // A child read can outlive a suppressed replay. OpenCode
                // still names the private run it associated with the call.
                // The stored card knows the run that actually owns it.
                if known.is_none()
                    && let Some(parent) = &parent
                    && let Some(run) = &named
                    && !inner.going(&thread, run)
                    && !inner.store.published(run).map_err(internal)?
                {
                    named = inner
                        .store
                        .item(parent)
                        .map_err(internal)?
                        .and_then(|item| item.run);
                }
                // Idle compaction (N3): update the existing divider in place.
                if known.is_none()
                    && parent.is_none()
                    && matches!(body, TurnItemBody::Compaction { .. })
                    && let Some(run) = named.as_ref().or_else(|| inner.active.get(&thread))
                {
                    known = inner.store.slot(&thread, &idle::key(run)).map_err(internal)?;
                }
                let slot = match known {
                    Some(slot) if !slot.open && open => {
                        // A restart can close a subagent card before its call details
                        // arrive. Fill only the blanks from the recovered call, keeping
                        // the final status, result, parent and run already shown.
                        if matches!(body, TurnItemBody::Subagent { .. }) {
                            let latest = events.iter().rev().find_map(|event| match event {
                                Event::ItemUpserted { item } if item.id == slot.id => Some(item.clone()),
                                _ => None,
                            });
                            let stored = match latest {
                                Some(item) => Some(item),
                                None => inner.store.item(&slot.id).map_err(internal)?,
                            };
                            if let Some(mut item) = stored
                                && matches!(item.body, TurnItemBody::Subagent { .. })
                            {
                                let merged = threads::merge_body(body, item.body.clone());
                                if merged != item.body {
                                    item.body = merged;
                                    events.push(Event::ItemUpserted { item });
                                }
                            }
                        }
                        tracing::debug!(key = %slot_key.1, "ignored a late update reopening a closed item");
                        continue;
                    }
                    // Transcript: the backend reports its best binding each time, so the latest
                    // parent that resolves replaces an earlier guess; one that doesn't keeps it.
                    // Composer: an item of a run that has ended, told again for the run going: a
                    // message sent again (after a restart, or a retry) was taken back then, and
                    // what it did goes with it to the run it is in now.
                    // S4: not into a run of the backend's own: one told again (after a restart, its
                    // checkpoint lagging it) leaves what was shown where it is.
                    Some(slot)
                        if named.is_some()
                            && named.as_ref() == inner.active.get(&thread)
                            && named.as_ref().is_some_and(|named| !inner.own.contains(named))
                            && slot.run.as_ref().is_some_and(|run| Some(run) != named.as_ref()) =>
                    {
                        Slot {
                            open,
                            run: named.clone(),
                            parent: parent.or(slot.parent.clone()),
                            ..slot
                        }
                    }
                    Some(slot) => Slot {
                        open,
                        parent: parent.or(slot.parent.clone()),
                        ..slot
                    },
                    None => {
                        // An item the backend tied to a run belongs to it; otherwise to the run going,
                        // or, between runs (read back after its run ended), to the last run.
                        // An ask tied to no run (made on its own) is a card in none: no run's end
                        // closes it while it waits for its answer.
                        let standalone = named.is_none() && body.request().is_some();
                        let run = match (&named, active) {
                            (Some(named), _) => Some(named.clone()),
                            (None, _) if standalone => None,
                            (None, Some(active)) => Some(active.clone()),
                            (None, None) => inner.store.last_run(&thread).map_err(internal)?,
                        };
                        Slot {
                            id: threads::new_item_id(),
                            run,
                            ordinal: inner.next_ordinal(&thread)?,
                            open,
                            started_at: Some(now()),
                            ended_at: None,
                            parent,
                        }
                    }
                };
                // A late or sparse update keeps what the item already has, text appended to it in
                // this batch included.
                let (mut before, mut appended) = (None, Vec::new());
                for event in &events {
                    match event {
                        Event::ItemUpserted { item } if item.id == slot.id => {
                            before = Some(item.body.clone());
                            appended.clear();
                        }
                        Event::ItemTextAppended { item, text, .. } if *item == slot.id => {
                            appended.push(text.as_str());
                        }
                        _ => {}
                    }
                }
                let before = before
                    .or_else(|| inner.store.item(&slot.id).ok().flatten().map(|item| item.body))
                    .map(|mut body| {
                        for text in appended {
                            body.append_text(text);
                        }
                        body
                    });
                let body = match before {
                    Some(before) => threads::merge_body(before, body),
                    None => body,
                };
                let mut item = TurnItem {
                    id: slot.id.clone(),
                    thread: thread.clone(),
                    run: slot.run.clone(),
                    ordinal: slot.ordinal,
                    status,
                    body,
                    parent: slot.parent.clone(),
                    started_at: slot.started_at,
                    ended_at: slot.ended_at.or_else(|| (!open).then(now)),
                };
                let granted = approvals::as_answered(&inner.allowed, &inner.store, &mut item);
                // Approvals: whether the thread waits on the user reads what came before. A request
                // the thread's policy lets through never shows, so it takes no key either.
                let waiting = if item.body.request().is_some() {
                    commit_backend(inner, live, std::mem::take(&mut events), &mut new_keys)?;
                    let running = inner.active.contains_key(&thread);
                    let owner = (&thread, &session);
                    match approvals::arrived(
                        &inner.store,
                        &mut inner.allowed,
                        owner,
                        &slot_key.1,
                        &item,
                        running,
                    ) {
                        approvals::Arrival::Show(status) => status.map(|event| *event),
                        approvals::Arrival::Skip => continue,
                    }
                } else {
                    None
                };
                new_keys.push((slot_key, slot));
                events.push(Event::ItemUpserted { item });
                events.extend(waiting);
                events.extend(granted);
            }
            BackendEventKind::TextDelta { key, text } => {
                let slot_key = (thread.clone(), key);
                if let Some(slot) = find_slot(inner, &new_keys, &slot_key)?.filter(|slot| slot.open) {
                    let event = Event::ItemTextAppended {
                        thread,
                        item: slot.id,
                        text,
                    };
                    push_merged(&mut events, event);
                }
            }
            BackendEventKind::RunFinished { outcome } => {
                // Composer: the run standing in for the backend's own work, if one does.
                let stand_in = inner
                    .unsent
                    .get(&thread)
                    .filter(|run| inner.active.get(&thread) == Some(*run))
                    .cloned();
                // The run it names, if that is going; an unnamed end is the active run's.
                let run = match (&named, inner.active.get(&thread)) {
                    (Some(named), _) if inner.going(&thread, named) => named.clone(),
                    (None, Some(active)) => active.clone(),
                    // Composer: the work that kept the backend busy ended before it showed as a run:
                    // the run standing in for it ends unsent.
                    _ => match &stand_in {
                        Some(run) => run.clone(),
                        None => {
                            // The end of a run that is no longer going: never close another.
                            tracing::debug!(?named, "ignored the end of a run that isn't going");
                            continue;
                        }
                    },
                };
                let stands_in = stand_in.as_ref() == Some(&run);
                // Closing the run reads its open items, so what came before must be in the store.
                commit_backend(inner, live, std::mem::take(&mut events), &mut new_keys)?;
                // Whether the work completed decides if the queue goes on.
                if composer::drains(inner, &thread, &outcome) {
                    drains.push(thread.clone());
                }
                let outcome = if stands_in {
                    RunOutcome::Interrupted {
                        reason: STOOD_IN.into(),
                    }
                } else {
                    match ends {
                        Some(ends) => ends.ended(&inner.store, &thread, &run, outcome),
                        None => outcome,
                    }
                };
                let finish = finish_run(inner, &thread, &run, outcome).map_err(internal)?;
                commit_backend(inner, live, finish, &mut new_keys)?;
                inner.ended(&thread, &run)?;
                // Approvals: a subagent's requests outlive the run.
                let going = inner.active.contains_key(&thread);
                let waiting = approvals::status_now(&inner.store, &thread, going)
                    .into_iter()
                    .collect();
                commit_backend(inner, live, waiting, &mut new_keys)?;
            }
            BackendEventKind::RunStarted | BackendEventKind::RunRecovered => {
                // Composer: the backend's own work shows up; the run standing in for it gives way.
                // S4: not for work over already, told from history: it kept nothing busy now.
                if !recovered
                    && let Some(unsent) = inner.unsent.get(&thread).cloned()
                    && inner.going(&thread, &unsent)
                    && named.as_ref() != Some(&unsent)
                {
                    commit_backend(inner, live, std::mem::take(&mut events), &mut new_keys)?;
                    let outcome = RunOutcome::Interrupted {
                        reason: STOOD_IN.into(),
                    };
                    let finish = finish_run(inner, &thread, &unsent, outcome).map_err(internal)?;
                    commit_backend(inner, live, finish, &mut new_keys)?;
                    inner.ended(&thread, &unsent)?;
                }
                if named.as_ref().is_some_and(|named| inner.going(&thread, named))
                    || (named.is_none() && inner.active.contains_key(&thread))
                {
                    continue;
                }
                // Work of the agent's own while a user's run waits for its message to be taken:
                // shown as it happens, and the waiting run is active again once it ends.
                if let Some(waiting) = inner.active.remove(&thread) {
                    inner.keys.retain(|(t, _), _| *t != thread);
                    if !recovered {
                        inner.overtaken.insert(waiting.clone());
                    }
                    inner.waiting.entry(thread.clone()).or_default().push(waiting);
                }
                // The backend started this run itself; it is a run like any other from here.
                commit_backend(inner, live, std::mem::take(&mut events), &mut new_keys)?;
                let mut run = threads::new_run(thread.clone(), now());
                if let Some(named) = named {
                    run.id = named;
                }
                commit_backend(
                    inner,
                    live,
                    vec![Event::RunStarted { run: run.clone() }],
                    &mut new_keys,
                )?;
                inner.own.insert(run.id.clone());
                inner.active.insert(thread, run.id);
                inner.slots.wake();
            }
            BackendEventKind::RequestRecovered { key } => {
                let Some(run) =
                    named.filter(|run| inner.active.get(&thread) == Some(run) && !inner.own.contains(run))
                else {
                    continue;
                };
                // Preserve the decision actually shown, including Always. A
                // policy grant may have answered without ever showing a card.
                commit_backend(inner, live, std::mem::take(&mut events), &mut new_keys)?;
                let slot_key = (thread, key);
                if let Some(mut slot) = find_slot(inner, &new_keys, &slot_key)?
                    && !slot.open
                    && slot.run.is_some()
                    && slot.run.as_ref() != Some(&run)
                    && let Some(mut item) = inner.store.item(&slot.id).map_err(internal)?
                    && item.body.request().is_some()
                {
                    slot.run = Some(run);
                    item.run = slot.run.clone();
                    new_keys.push((slot_key, slot));
                    events.push(Event::ItemUpserted { item });
                }
            }
            BackendEventKind::Renamed { title } => {
                // The backend names a thread only while its title isn't the user's. Once it is,
                // a different backend title, however it got there, is set back to the user's.
                let Ok(Some(current)) = inner.store.thread(&thread) else {
                    continue;
                };
                if current.title == title {
                    continue;
                }
                match current.sidebar.title_source {
                    ftll_protocol::TitleSource::Auto => events.push(Event::ThreadRenamed { thread, title }),
                    ftll_protocol::TitleSource::User => inner.retitle.push(thread),
                }
            }
            // Composer
            BackendEventKind::Usage { context_tokens } => {
                events.push(composer::usage(thread, context_tokens))
            }
            BackendEventKind::NotTaken {
                message,
                error,
                withdrawn,
            } => events.extend(composer::not_taken(inner, thread, &message, error, withdrawn)?),
            // S4: durable with everything the backend reported before it.
            BackendEventKind::Checkpoint { mark } => {
                let before = std::mem::take(&mut events);
                commit_marked(inner, live, before, &mut new_keys, vec![(session, mark)])?;
            }
        }
    }
    commit_backend(inner, live, events, &mut new_keys)
}

fn commit_backend(
    inner: &mut Inner,
    live: &Live,
    events: Vec<Event>,
    new_keys: &mut Vec<((ThreadId, String), Slot)>,
) -> Result<(), RpcError> {
    commit_marked(inner, live, events, new_keys, Vec::new())
}

/// [`commit_backend`], with how far the backend has told sessions, as of these events (S4).
fn commit_marked(
    inner: &mut Inner,
    live: &Live,
    events: Vec<Event>,
    new_keys: &mut Vec<((ThreadId, String), Slot)>,
    marks: Vec<(SessionId, String)>,
) -> Result<(), RpcError> {
    if events.is_empty() && marks.is_empty() {
        return Ok(());
    }
    let keys = new_keys
        .iter()
        .map(|((thread, key), slot)| (thread.clone(), key.clone(), slot.id.clone()))
        .collect();
    inner.commit(
        live,
        Batch {
            events,
            keys,
            marks,
            ..Batch::default()
        },
    )?;
    for (slot_key, slot) in new_keys.drain(..) {
        if !slot.open {
            // The same batch can both open and close a key.
            inner.keys.remove(&slot_key);
        } else if inner.active.contains_key(&slot_key.0) {
            inner.keys.insert(slot_key, slot);
        }
    }
    Ok(())
}

pub use crate::queue::STOOD_IN;

/// Awaits a blocking task, re-raising its panic. A blocking task is only cancelled when its runtime
/// shuts down before the task starts, and then the waiter, on that same runtime, is about to be
/// dropped too: it waits for that instead of panicking on a worker or running on with a made-up
/// result that could be written somewhere.
async fn joined<T>(task: tokio::task::JoinHandle<T>) -> T {
    match task.await {
        Ok(value) => value,
        Err(error) => match error.try_into_panic() {
            Ok(panic) => std::panic::resume_unwind(panic),
            Err(_cancelled) => {
                tracing::debug!("a blocking task was cancelled: the runtime is shutting down");
                std::future::pending().await
            }
        },
    }
}

#[cfg(test)]
mod joined_tests {
    use futures_util::FutureExt;

    /// A cancelled task (the runtime shutting down; here an abort) leaves its waiter pending
    /// instead of panicking in `JoinError::into_panic`.
    #[tokio::test]
    async fn a_cancelled_task_leaves_its_waiter_pending() {
        let task = tokio::spawn(std::future::pending::<()>());
        task.abort();
        while !task.is_finished() {
            tokio::task::yield_now().await;
        }
        let mut waiter = std::pin::pin!(super::joined(task));
        assert!((&mut waiter).now_or_never().is_none());
    }
}
