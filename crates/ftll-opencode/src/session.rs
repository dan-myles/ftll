//! One task per OpenCode session owns everything about that session. Every input arrives on one
//! channel and is handled in order; every request it makes is checked against its state before it
//! goes out, and its answer is checked against the server it was for.
//!
//! A run is one busy period of the session: from OpenCode's `session.execution.started` to its
//! single terminal event. OpenCode's run coordinator folds everything that happens while the
//! session is busy into that period (the prompt that woke it, prompts steered in, its own
//! wake-ups), so everything live between the two belongs to it.
//!
//! - **Our prompts.** A Send goes out under a message id FTLL chooses. OpenCode keeps it as the
//!   prompt's inbox id and user message id, and `session.inbox.delivered` names it in the period
//!   that took it: that period is the user's run, and nothing else makes it so. Until then, a
//!   period that opens is held undecided; one that ends without taking the prompt was OpenCode's
//!   own, and the prompt waits for the period that does take it. FTLL refuses a Send while it
//!   shows a period open (OpenCode would steer it into that period). The answer to sending a
//!   prompt is matched to it by its id; no answer means a read decides whether OpenCode has it.
//! - **Asks.** An ask a step's tool makes names the step's message, and belongs to the period
//!   that wrote it. One in an undecided period makes the period OpenCode's own run at once, so it
//!   can be answered; if the period takes our prompt after all, the user's run joins it and ends
//!   as it does. An ask made on its own (no message) is a card in no run: OpenCode doesn't end it
//!   with a period. Any other ask (about a message FTLL can't place, or held while a read-back ran)
//!   shows once a read finds it pending; a read-back shows every pending ask, busy or not, and
//!   closes the card of one shown that is pending no more (answered in a gap).
//! - **Stop** interrupts the session's current period; there is nothing narrower to interrupt. A
//!   prompt not yet taken is withdrawn instead (`session.inbox.cancelled`), and a withdrawal with
//!   no answer is followed by a read, never by an interrupt (which would resume the prompt). No
//!   prompt goes out while an interrupt is unanswered, or until the session is seen idle after one
//!   that stopped something. An interrupt whose answer never came while its server lived may
//!   still land on whatever runs next; no read can show it won't, so prompts wait until that
//!   server is gone.
//! - **Gaps.** Losing the stream (or the server) owes a read-back: a snapshot of the session's
//!   activity, stored messages, pending asks, pending prompts and title, bracketed by its durable
//!   event sequence number so it is a single point in the event order. Stored messages are cut
//!   into periods at their idle markers. A session active with nothing after its last idle marker
//!   is settling the period that marker closed, not running a new one. Live events wait meanwhile;
//!   afterwards, durable ones the snapshot already covers are dropped.
//! - **Server death.** The period going waits for the next server's read-back to say how it ended
//!   (its idle marker), or fails; an interrupt for it would only wake the next server. A prompt
//!   OpenCode still holds after its server died is sent again under its id, which wakes the
//!   session; one whose run ended before OpenCode said it never ran is withdrawn once a read finds
//!   it pending.
//! - A task with nothing to do is evicted after a while; one whose daemon stopped listening ends.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use ftll_backend::{BackendError, BackendEvent, BackendEventKind, EventSink, Result, SessionId};
use ftll_protocol::{ItemStatus, RunId, RunOutcome, TurnItemBody};
use serde_json::{Value, json};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;

use crate::api::{Api, Call};
use crate::coalesce::{Coalescer, FLUSH_EVERY};
use crate::http::Client;
use crate::mapper::{Mapper, periods, recover};

const FIRST_RECOVERY_RETRY: Duration = Duration::from_millis(200);
const MAX_RECOVERY_RETRY: Duration = Duration::from_secs(5);
/// Bracketed reads per snapshot before giving up for now: a session busy without pause keeps
/// moving its sequence number, and is read again later rather than in a loop.
const SNAPSHOT_TRIES: u32 = 4;
/// Live events held during a read-back, at most. Past this they are dropped and the read-back is
/// owed again: never handled out of order.
const HELD_LIMIT: usize = 10_000;
/// How long a run whose server died waits for the next server to say how it ended.
const ORPHAN_LIMIT: Duration = Duration::from_secs(120);

/// What a session's task is told.
pub enum Input {
    /// Start the daemon's run `run` on `text`; `done` gets whether OpenCode admitted it.
    Send {
        run: RunId,
        /// The prompt's id, OpenCode's format, chosen by the daemon.
        id: String,
        text: String,
        done: oneshot::Sender<Result<()>>,
    },
    /// Stop the agent's work, if `run` is the session's run going (or the prompt about to be).
    Stop {
        run: RunId,
        done: oneshot::Sender<Result<()>>,
    },
    /// A decoded event for this session from OpenCode's stream.
    Live(Value),
    Connected,
    Lost,
    /// The server is gone.
    ServerDown {
        message: String,
    },
    /// A restarted server replaced it; `server` counts replacements.
    ServerUp {
        server: u64,
    },
    Dispatched {
        server: u64,
        /// The prompt it answers: a stopped prompt's answer can land after the next one went out.
        prompt: String,
        result: Result<()>,
    },
    Interrupted {
        server: u64,
        result: Result<bool>,
    },
    /// The answer to withdrawing prompt `id`; its events say whether it was withdrawn.
    Withdrawn {
        id: String,
        result: Result<()>,
    },
    Fetched {
        fetch: u64,
        server: u64,
        result: Result<Snapshot>,
    },
}

/// One consistent read of a session: everything stored up to durable sequence number `seq`.
pub struct Snapshot {
    seq: Option<u64>,
    active: bool,
    /// Newest first, back to the cursor (or the newest idle marker without one).
    messages: Vec<Value>,
    permissions: Vec<Value>,
    /// Prompts admitted but not yet taken.
    inbox: Vec<String>,
    title: Option<String>,
}

/// Tuning for session tasks.
#[derive(Debug, Clone, Copy)]
pub struct Options {
    /// How long a prompt may wait for a live stream before its send fails.
    pub wait_limit: Duration,
    /// How long a task with nothing to do lives on.
    pub evict_after: Duration,
    /// Inputs queued per session before senders wait.
    pub inbox: usize,
}

impl Options {
    pub fn for_client(client: &Client) -> Self {
        Self {
            // A failed subscription is retried after a backoff of up to 5 s, so allow for two.
            wait_limit: client.deadlines().subscribe * 2 + Duration::from_secs(5),
            evict_after: Duration::from_secs(300),
            inbox: 1024,
        }
    }
}

/// Where a session's events have been accounted up to; kept after its task is evicted.
#[derive(Debug, Clone, Default)]
struct Mark {
    /// The newest stored message accounted for.
    cursor: Option<String>,
    /// Durable events up to this sequence number are accounted for.
    floor: Option<u64>,
    /// Periods that ended live since the cursor last moved: their idle markers are newer than it.
    markers: u32,
    /// The session's title as last told: a read-back tells a change made in a gap.
    title: Option<String>,
}

/// What every session task shares: where events go, the current server, the stream state, and the
/// sessions known so far.
pub struct Shared {
    sink: EventSink,
    pub connected: watch::Sender<bool>,
    /// Counts server replacements; the stream reader moves to the new server when it changes.
    pub servers: watch::Sender<u64>,
    api: Mutex<Arc<dyn Api>>,
    /// The HTTP client the stream reader uses; `None` when something else drives the inputs.
    client: Mutex<Option<Client>>,
    sessions: Mutex<HashMap<SessionId, mpsc::Sender<Input>>>,
    known: Mutex<BTreeMap<SessionId, Mark>>,
    /// Obligations held per session (see [`Shared::oblige`]).
    obligations: Mutex<BTreeMap<SessionId, usize>>,
    options: Options,
    /// Session task wake-ups, for tests that check idle tasks stay asleep.
    wakeups: AtomicU64,
}

/// Something outside a session's task still needs it; see [`Shared::oblige`]. Dropping it lets
/// the task go once it is idle.
#[must_use = "the task may be evicted once this is dropped"]
pub struct Obligation {
    shared: Weak<Shared>,
    session: SessionId,
}

impl Drop for Obligation {
    fn drop(&mut self) {
        let Some(shared) = self.shared.upgrade() else {
            return;
        };
        let mut obligations = lock(&shared.obligations);
        if let Some(count) = obligations.get_mut(&self.session) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                obligations.remove(&self.session);
            }
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Shared {
    pub fn new(client: Client, sink: EventSink) -> Self {
        let options = Options::for_client(&client);
        let mut shared = Self::with_api(Arc::new(client.clone()), sink, options);
        shared.client = Mutex::new(Some(client));
        shared
    }

    /// Session tasks over `api`, with no stream reader of their own: the caller feeds them
    /// [`Shared::stream_up`], [`Shared::live`] and the rest.
    pub fn with_api(api: Arc<dyn Api>, sink: EventSink, options: Options) -> Self {
        Self {
            sink,
            connected: watch::channel(false).0,
            servers: watch::channel(0).0,
            api: Mutex::new(api),
            client: Mutex::new(None),
            sessions: Mutex::default(),
            known: Mutex::default(),
            obligations: Mutex::default(),
            options,
            wakeups: AtomicU64::new(0),
        }
    }

    pub fn api(&self) -> Arc<dyn Api> {
        lock(&self.api).clone()
    }

    pub fn client(&self) -> Option<Client> {
        lock(&self.client).clone()
    }

    /// Whether the daemon still listens for events.
    pub fn listening(&self) -> bool {
        !self.sink.is_closed()
    }

    pub fn wait_limit(&self) -> Duration {
        self.options.wait_limit
    }

    /// Sessions to keep up to date from now on, though no event for them has come yet: after a
    /// gap they are read back too (a title changed meanwhile, say).
    pub fn know(&self, sessions: impl IntoIterator<Item = SessionId>) {
        let mut known = lock(&self.known);
        for session in sessions {
            known.entry(session).or_default();
        }
    }

    /// Keeps `session`'s task alive until the returned guard is dropped: something outside it
    /// still needs what it knows (an open or unfinished child, a watched request, an open card, a
    /// read on its way). A task is only evicted with none outstanding, its own included (a period
    /// going, a prompt, an ask shown and unanswered).
    pub fn oblige(self: &Arc<Self>, session: &SessionId) -> Obligation {
        *lock(&self.obligations).entry(session.clone()).or_default() += 1;
        Obligation {
            shared: Arc::downgrade(self),
            session: session.clone(),
        }
    }

    /// Whether anything outside `session`'s task still needs it.
    fn obliged(&self, session: &SessionId) -> bool {
        lock(&self.obligations)
            .get(session)
            .is_some_and(|count| *count > 0)
    }

    /// Session tasks running now.
    pub fn tasks(&self) -> usize {
        lock(&self.sessions)
            .values()
            .filter(|inbox| !inbox.is_closed())
            .count()
    }

    /// Session task wake-ups so far.
    pub fn wakeups(&self) -> u64 {
        self.wakeups.load(Ordering::Relaxed)
    }

    /// The task for `session`, started if it isn't running.
    pub fn session(self: &Arc<Self>, session: &SessionId) -> mpsc::Sender<Input> {
        let mut sessions = lock(&self.sessions);
        if let Some(inbox) = sessions.get(session).filter(|inbox| !inbox.is_closed()) {
            return inbox.clone();
        }
        let mark = lock(&self.known).entry(session.clone()).or_default().clone();
        let (inbox, inputs) = mpsc::channel(self.options.inbox);
        let task = Session {
            id: session.clone(),
            shared: Arc::downgrade(self),
            inbox: inbox.downgrade(),
            sink: self.sink.clone(),
            mapper: Mapper::default(),
            coalescer: Coalescer::default(),
            connected: *self.connected.borrow(),
            server: *self.servers.borrow(),
            period: None,
            prompt: None,
            losses: 0,
            owed: None,
            fetches: 0,
            mark,
            held: Vec::new(),
            stale: Vec::new(),
            shown: BTreeMap::new(),
            pending_asks: BTreeSet::new(),
            interrupts: 0,
            quarantine: Quarantine::Clear,
            idle_since: Instant::now(),
            evict_after: self.options.evict_after,
        };
        tokio::spawn(task.run(inputs));
        sessions.insert(session.clone(), inbox.clone());
        inbox
    }

    async fn tell(self: &Arc<Self>, session: &SessionId, input: Input) {
        let _ = self.session(session).send(input).await;
    }

    /// Tells every known session, starting tasks for those that have none.
    async fn tell_all(self: &Arc<Self>, input: impl Fn() -> Input) {
        let known: Vec<SessionId> = lock(&self.known).keys().cloned().collect();
        for session in known {
            self.tell(&session, input()).await;
        }
    }

    /// The event stream is live.
    pub async fn stream_up(self: &Arc<Self>) {
        self.connected.send_replace(true);
        self.tell_all(|| Input::Connected).await;
    }

    /// The event stream dropped.
    pub async fn stream_down(self: &Arc<Self>) {
        self.connected.send_replace(false);
        self.tell_all(|| Input::Lost).await;
    }

    /// An event from the stream, for the session it names.
    pub async fn live(self: &Arc<Self>, event: Value) {
        if let Some(session) = event.pointer("/data/sessionID").and_then(Value::as_str) {
            self.tell(&SessionId(session.to_owned()), Input::Live(event))
                .await;
        }
    }

    /// The server is gone.
    pub async fn server_down(self: &Arc<Self>, message: &str) {
        self.connected.send_replace(false);
        self.tell_all(|| Input::ServerDown {
            message: message.to_owned(),
        })
        .await;
    }

    /// A restarted server replaced the old one; `client` reaches it, `api` stands for it.
    pub async fn server_up(self: &Arc<Self>, api: Arc<dyn Api>, client: Option<Client>) {
        *lock(&self.api) = api;
        *lock(&self.client) = client;
        self.servers.send_modify(|server| *server += 1);
        let server = *self.servers.borrow();
        self.tell_all(|| Input::ServerUp { server }).await;
    }

    /// Removes `session`'s task if it is idle: nothing queued and nobody about to send. Called by
    /// the task itself, which ends when this returns true.
    fn evict(
        &self,
        session: &SessionId,
        inbox: &mpsc::WeakSender<Input>,
        mark: Mark,
        drained: impl FnOnce() -> bool,
    ) -> bool {
        if self.obliged(session) {
            return false;
        }
        let mut sessions = lock(&self.sessions);
        let Some(entry) = sessions.get(session) else {
            return true;
        };
        let Some(own) = inbox.upgrade() else {
            return true;
        };
        // Two strong senders: the map's and the one just upgraded. Anything more is a sender in use.
        // With no other sender, nothing can be queued after this check.
        let unused = own.same_channel(entry) && own.strong_count() == 2 && drained();
        if !unused {
            return false;
        }
        sessions.remove(session);
        lock(&self.known).insert(session.clone(), mark);
        true
    }

    fn remember(&self, session: &SessionId, mark: &Mark) {
        lock(&self.known).insert(session.clone(), mark.clone());
    }
}

/// Whose a busy period is.
enum Owner {
    /// The user's run, from the prompt it took.
    Ours,
    /// OpenCode's own work: reported as a run of its own.
    Backend,
    /// Not known yet: a prompt of ours is out and this period may take it. What it does waits.
    Undecided(Vec<BackendEventKind>),
}

/// The session's current busy period, as far as FTLL knows.
struct Period {
    /// The run it is; for an undecided period, the run it becomes if it is OpenCode's own.
    run: RunId,
    owner: Owner,
    /// A user's run whose prompt OpenCode steered into this period of its own, already reported.
    joined: Option<RunId>,
    /// The user asked to stop it, and the interrupt for it is out or done.
    stop: bool,
    /// Messages it wrote or took, by id: an ask belongs to it only if its source is one of them.
    messages: BTreeSet<String>,
    /// Its server died: what was said, and until when the next server may take to say how it
    /// ended.
    orphaned: Option<(String, Instant)>,
}

enum PromptPhase {
    /// Waiting to go out: for a live stream, an idle session, no interrupt or read-back pending.
    Waiting {
        until: Instant,
    },
    Dispatching,
    /// OpenCode admitted it; the period that takes it is the user's run.
    Admitted,
}

/// A user's prompt not yet taken by a period.
struct Prompt {
    run: RunId,
    /// The message id FTLL chose for it.
    id: String,
    text: String,
    phase: PromptPhase,
    done: Option<oneshot::Sender<Result<()>>>,
    /// Stop was asked before its period was known.
    stop: bool,
    /// Its server died before its period was known: what was said, and until when.
    orphaned: Option<(String, Instant)>,
    /// Admitted, and held by OpenCode with nothing to wake the session for it: sent again under
    /// its id, which wakes it.
    resend: bool,
}

/// Whether prompts may go out, as far as interrupts go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Quarantine {
    Clear,
    /// An interrupt stopped something: not until the session is seen idle.
    UntilIdle,
    /// An interrupt stopped a period whose end may have come already: not until a read shows the
    /// session idle.
    Unknown,
    /// An interrupt's answer never came while its server lived on: it may still land on whatever
    /// runs next, and no read can show it won't. Not until that server is gone.
    Unanswered,
}

enum Recovery {
    /// Due once the stream is live.
    Pending,
    Fetching {
        fetch: u64,
        covers: u64,
    },
    RetryAt(Instant),
}

/// A read-back owed, through stream loss `through`.
struct Owed {
    through: u64,
    state: Recovery,
    backoff: Duration,
    /// Our prompt was admitted before the read in flight began: what the read shows of it counts.
    admitted: bool,
}

struct Session {
    id: SessionId,
    shared: Weak<Shared>,
    inbox: mpsc::WeakSender<Input>,
    sink: EventSink,
    mapper: Mapper,
    coalescer: Coalescer,
    connected: bool,
    /// Which server this session's work is bound to; see [`Input::ServerUp`].
    server: u64,
    period: Option<Period>,
    prompt: Option<Prompt>,
    /// Stream losses so far: what a read-back must cover.
    losses: u64,
    owed: Option<Owed>,
    fetches: u64,
    mark: Mark,
    /// Live events waiting for a read-back.
    held: Vec<Value>,
    /// Interrupt requests out.
    interrupts: u32,
    quarantine: Quarantine,
    /// Our prompts whose runs ended before OpenCode said they would never run: withdrawn when a
    /// read finds them pending, so nothing is left to run unseen.
    stale: Vec<String>,
    /// Asks shown, by id, with the run each was shown in (none for one shown by itself): an
    /// answer to any other is news of nothing FTLL showed.
    shown: BTreeMap<String, Option<RunId>>,
    /// Asks pending at the last read-back.
    pending_asks: BTreeSet<String>,
    idle_since: Instant,
    evict_after: Duration,
}

fn new_run() -> RunId {
    RunId(format!("run_{}", uuid::Uuid::new_v4().simple()))
}

fn kind_of(event: &Value) -> &str {
    event.get("type").and_then(Value::as_str).unwrap_or_default()
}

impl Session {
    async fn run(mut self, mut inputs: mpsc::Receiver<Input>) {
        let mut flush = tokio::time::interval(FLUSH_EVERY);
        flush.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let sink = self.sink.clone();
        loop {
            if let Some(shared) = self.shared.upgrade() {
                shared.wakeups.fetch_add(1, Ordering::Relaxed);
            }
            let due = self.next_due();
            tokio::select! {
                biased;
                input = inputs.recv() => match input {
                    Some(input) => self.handle(input),
                    None => return,
                },
                _ = flush.tick(), if !self.coalescer.is_empty() => self.flush(),
                () = tokio::time::sleep_until(due.unwrap_or_else(Instant::now)), if due.is_some() => {
                    if self.on_timer(&inputs) {
                        return;
                    }
                }
                () = sink.closed() => return,
            }
            self.advance();
            if self.busy() {
                self.idle_since = Instant::now();
            }
        }
    }

    // --- output -----------------------------------------------------------------------------

    fn emit_for(&mut self, run: &RunId, kind: BackendEventKind) {
        let event = BackendEvent {
            session: self.id.clone(),
            run: Some(run.clone()),
            kind,
        };
        for ready in self.coalescer.push(event) {
            let _ = self.sink.send(ready);
        }
    }

    fn flush(&mut self) {
        for ready in self.coalescer.flush() {
            let _ = self.sink.send(ready);
        }
    }

    /// Hands what a period did to its run, or holds it while the period is undecided.
    fn hand_to_period(&mut self, kind: BackendEventKind) {
        let ask = matches!(
            &kind,
            BackendEventKind::Item {
                body: TurnItemBody::ApprovalRequest { decision: None, .. },
                ..
            }
        );
        let undecided = self
            .period
            .as_ref()
            .is_some_and(|period| matches!(period.owner, Owner::Undecided(_)));
        if ask && undecided {
            // It waits on someone's answer; held, nobody could give it. An ask says nothing about
            // whether the period will take our prompt (a failure, a rejection or an interrupt can
            // end it first), so it is OpenCode's own from here, and our prompt stays pending. If
            // the period takes it after all, the user's run joins it.
            self.decide_backend();
        }
        let Some(period) = self.period.as_mut() else {
            return;
        };
        match &mut period.owner {
            Owner::Undecided(held) => held.push(kind),
            _ => {
                let run = period.run.clone();
                self.emit_for(&run, kind);
            }
        }
    }

    fn take_items(&mut self, items: Vec<BackendEventKind>) {
        for kind in items {
            if let BackendEventKind::Item { key, status, body } = &kind {
                // Later live updates for the item build on what was read back.
                self.mapper.hydrate(key, *status, body);
            }
            self.hand_to_period(kind);
        }
    }

    fn api(&self) -> Option<Arc<dyn Api>> {
        Some(self.shared.upgrade()?.api())
    }

    /// Spawns `call` and posts its answer back as an input. False when this session's channel is
    /// gone.
    fn spawn<T: Send + 'static>(
        &self,
        call: Call<T>,
        answer: impl FnOnce(Result<T>) -> Input + Send + 'static,
    ) -> bool {
        let Some(inbox) = self.inbox.upgrade() else {
            return false;
        };
        tokio::spawn(async move {
            let result = call.await;
            let _ = inbox.send(answer(result)).await;
        });
        true
    }

    // --- inputs -----------------------------------------------------------------------------

    fn handle(&mut self, input: Input) {
        match input {
            Input::Send { run, id, text, done } => self.send(run, id, text, done),
            Input::Stop { run, done } => {
                self.stop(&run);
                let _ = done.send(Ok(()));
            }
            Input::Live(event) => self.live(event),
            Input::Connected => self.connected = true,
            Input::Lost => self.lost(),
            Input::ServerDown { message } => self.server_down(&message),
            Input::ServerUp { server } => {
                self.server = server;
                // Whatever was sent to the old server can't land on this one.
                if self.quarantine == Quarantine::Unanswered {
                    self.quarantine = Quarantine::Clear;
                }
            }
            Input::Dispatched {
                server,
                prompt,
                result,
            } => self.dispatched(server, &prompt, result),
            Input::Interrupted { server, result } => self.interrupted(server, result),
            Input::Withdrawn { id, result } => self.withdrawn(&id, result),
            Input::Fetched {
                fetch,
                server,
                result,
            } => self.fetched(fetch, server, result),
        }
    }

    fn busy(&self) -> bool {
        // An ask shown and unanswered is an open card: its answer needs what this task knows.
        !self.shown.is_empty()
            || self.period.is_some()
            || self.prompt.is_some()
            || self.owed.is_some()
            || self.interrupts > 0
            || self.quarantine != Quarantine::Clear
            || !self.held.is_empty()
            || !self.coalescer.is_empty()
    }

    // --- prompts ----------------------------------------------------------------------------

    fn send(&mut self, run: RunId, id: String, text: String, done: oneshot::Sender<Result<()>>) {
        if self.period.is_some() || self.prompt.is_some() {
            // OpenCode would steer it into the work going; FTLL starts runs only when idle.
            let _ = done.send(Err(BackendError::Busy));
            return;
        }
        let until = Instant::now()
            + self
                .shared
                .upgrade()
                .map_or(Duration::ZERO, |shared| shared.wait_limit());
        self.prompt = Some(Prompt {
            run,
            id,
            text,
            phase: PromptPhase::Waiting { until },
            done: Some(done),
            stop: false,
            orphaned: None,
            resend: false,
        });
        if self.mark.cursor.is_none() {
            // Nothing seen here yet: a read first, so what is stored already is known as history.
            self.owe();
        }
    }

    fn may_dispatch(&self) -> bool {
        self.connected
            && self.period.is_none()
            && self.owed.is_none()
            && self.held.is_empty()
            && self.interrupts == 0
            && self.quarantine == Quarantine::Clear
    }

    fn dispatch(&mut self) {
        let waiting = self.prompt.as_ref().is_some_and(|prompt| {
            matches!(prompt.phase, PromptPhase::Waiting { .. })
                || (prompt.resend && !prompt.stop && matches!(prompt.phase, PromptPhase::Admitted))
        });
        if !waiting || !self.may_dispatch() {
            return;
        }
        let Some(api) = self.api() else { return };
        let server = self.server;
        let Some(prompt) = self.prompt.as_mut() else {
            return;
        };
        let id = prompt.id.clone();
        let call = api.prompt(self.id.clone(), id.clone(), prompt.text.clone());
        prompt.phase = PromptPhase::Dispatching;
        prompt.resend = false;
        self.spawn(call, move |result| Input::Dispatched {
            server,
            prompt: id,
            result,
        });
    }

    fn dispatched(&mut self, server: u64, id: &str, result: Result<()>) {
        if server != self.server {
            // Its server died meanwhile; `server_down` took the prompt over.
            return;
        }
        // The answer for this very prompt, still on its way: an earlier prompt's late answer says
        // nothing about it.
        let Some(prompt) = self
            .prompt
            .as_mut()
            .filter(|prompt| prompt.id == id && matches!(prompt.phase, PromptPhase::Dispatching))
        else {
            return;
        };
        match result {
            Ok(()) => {
                prompt.phase = PromptPhase::Admitted;
                if let Some(done) = prompt.done.take() {
                    let _ = done.send(Ok(()));
                }
                // Stopped while on its way: withdrawn now that OpenCode has it.
                if prompt.stop {
                    self.withdraw();
                }
            }
            Err(error) => {
                // Refused, or its effect landed and the answer was lost: the id is ours, so a read
                // shows whether OpenCode stored it or holds it pending. If neither, the run fails
                // with this error.
                if let Some(done) = prompt.done.take() {
                    let _ = done.send(Err(BackendError::InDoubt));
                }
                prompt.phase = PromptPhase::Admitted;
                prompt.orphaned = Some((
                    format!("OpenCode didn't take the message: {error}"),
                    Instant::now() + ORPHAN_LIMIT,
                ));
                self.owe();
            }
        }
    }

    /// Ends the user's run for a prompt no period took.
    fn end_prompt(&mut self, outcome: RunOutcome, error: Option<String>) {
        let Some(prompt) = self.prompt.take() else { return };
        if let Some(done) = prompt.done {
            // Answered with the end it is about to get.
            let _ = done.send(Err(BackendError::InDoubt));
        }
        if let Some(message) = error {
            self.emit_for(
                &prompt.run,
                BackendEventKind::Item {
                    key: format!("error:prompt:{}", prompt.id),
                    status: ItemStatus::Failed,
                    body: TurnItemBody::Error { message },
                },
            );
        }
        self.emit_for(&prompt.run, BackendEventKind::RunFinished { outcome });
    }

    // --- stopping ---------------------------------------------------------------------------

    fn stop(&mut self, named: &RunId) {
        let prompt = self.prompt.as_ref().is_some_and(|prompt| prompt.run == *named);
        if prompt {
            let waiting = self
                .prompt
                .as_ref()
                .is_some_and(|prompt| matches!(prompt.phase, PromptPhase::Waiting { .. }));
            if waiting {
                // Never sent: cancelled, and its run ends here.
                let Some(prompt) = self.prompt.take() else { return };
                if let Some(done) = prompt.done {
                    let _ = done.send(Err(BackendError::Cancelled));
                }
                let outcome = RunOutcome::Interrupted {
                    reason: "stopped before the prompt was sent".into(),
                };
                self.emit_for(&prompt.run, BackendEventKind::RunFinished { outcome });
                return;
            }
            // Sent: withdrawn once admitted, if OpenCode hasn't taken it yet
            // (`session.inbox.cancelled` says so); if it has, its period is stopped once known.
            let admitted = self
                .prompt
                .as_ref()
                .is_some_and(|prompt| !prompt.stop && matches!(prompt.phase, PromptPhase::Admitted));
            if let Some(prompt) = self.prompt.as_mut() {
                prompt.stop = true;
            }
            if admitted {
                self.withdraw();
            }
            return;
        }
        let current = self
            .period
            .as_ref()
            .is_some_and(|period| period.run == *named || period.joined.as_ref() == Some(named));
        if current && let Some(period) = self.period.as_mut() {
            period.stop = true;
            // A period whose server died is over, however the next server's read says it ended;
            // an interrupt to that server would only wake what its inbox still holds.
            if period.orphaned.is_none() {
                self.ask_interrupt();
            }
        }
        // Any other run has ended: nothing to stop.
    }

    /// Asks OpenCode to withdraw our prompt if it hasn't taken it yet.
    fn withdraw(&mut self) {
        let Some(id) = self.prompt.as_ref().map(|prompt| prompt.id.clone()) else {
            return;
        };
        self.withdraw_id(id);
    }

    fn withdraw_id(&mut self, id: String) {
        let Some(api) = self.api() else { return };
        let call = api.cancel_prompt(self.id.clone(), id.clone());
        self.spawn(call, move |result| Input::Withdrawn { id, result });
    }

    /// OpenCode answered a withdrawal. Its events say whether the prompt was withdrawn or already
    /// taken; with no answer, nothing is known, so the session is read and the withdrawal tried
    /// again while the prompt is still pending. Never followed by an interrupt: that would resume
    /// a prompt still pending into a period of its own.
    fn withdrawn(&mut self, id: &str, result: Result<()>) {
        let Err(error) = result else { return };
        tracing::warn!(session = %self.id, %error, "a withdrawal got no answer; reading the session");
        let ours = self
            .prompt
            .as_ref()
            .is_some_and(|prompt| prompt.id == id && prompt.stop);
        let stale = self.stale.iter().any(|stale| stale == id);
        if ours || stale {
            self.owe();
        }
    }

    fn ask_interrupt(&mut self) {
        let Some(api) = self.api() else { return };
        let server = self.server;
        let call = api.interrupt(self.id.clone());
        if self.spawn(call, move |result| Input::Interrupted { server, result }) {
            self.interrupts += 1;
        }
    }

    fn interrupted(&mut self, server: u64, result: Result<bool>) {
        self.interrupts = self.interrupts.saturating_sub(1);
        if server != self.server {
            // A dead server can't carry it out.
            return;
        }
        match result {
            // Stopping: the period's end follows.
            Ok(true) if self.period.is_some() => self.quarantine = Quarantine::UntilIdle,
            // It stopped a period whose end may have come already: a read says when it is idle.
            Ok(true) => {
                self.quarantine = Quarantine::Unknown;
                self.owe();
            }
            // Nothing was running when it landed.
            Ok(false) => {}
            Err(error) => {
                // Received or not, it may still land on whatever runs next, and a read can't show
                // otherwise (OpenCode picks the execution to stop when it acts on it). No prompt
                // goes out until this server is gone.
                tracing::warn!(session = %self.id, %error, "an interrupt's answer was lost");
                self.quarantine = Quarantine::Unanswered;
            }
        }
    }

    // --- live events ------------------------------------------------------------------------

    fn live(&mut self, event: Value) {
        if self.owed.is_some() || !self.held.is_empty() {
            if self.held.len() >= HELD_LIMIT {
                // Too much to hold: drop it all and read the session again.
                self.held.clear();
                self.owe();
            }
            self.held.push(event);
            return;
        }
        self.attribute(&event, false);
    }

    /// Hands a live event to the period it belongs to. `replayed` events were held during a
    /// read-back, which covers what came before it.
    fn attribute(&mut self, event: &Value, replayed: bool) {
        // A durable sequence number counts in its own session's log: an event of another session
        // handed to this task (a subagent's, routed to its thread) is numbered in that session's,
        // which says nothing of this one.
        let session = event
            .pointer("/data/sessionID")
            .or_else(|| event.pointer("/data/form/sessionID"))
            .and_then(Value::as_str);
        let durable = event
            .pointer("/durable/seq")
            .and_then(Value::as_u64)
            .filter(|_| session.is_none_or(|session| session == self.id.0));
        if let Some(seq) = durable {
            if self.mark.floor.is_some_and(|floor| seq <= floor) {
                // Already accounted for by a read-back.
                return;
            }
            self.mark.floor = Some(seq);
        }
        let kind = kind_of(event);
        let data = event.get("data").unwrap_or(&Value::Null);
        match kind {
            "permission.asked" => return self.asked(event, replayed),
            "permission.replied" => return self.replied(event),
            _ => {}
        }
        match kind {
            "session.execution.started" => self.open_period(),
            "session.inbox.cancelled" => {
                let cancelled = data.get("inboxID").and_then(Value::as_str);
                let ours = self
                    .prompt
                    .as_ref()
                    .is_some_and(|prompt| cancelled == Some(prompt.id.as_str()));
                if ours && let Some(mut prompt) = self.prompt.take() {
                    if let Some(done) = prompt.done.take() {
                        let _ = done.send(Err(BackendError::Cancelled));
                    }
                    // Withdrawn before OpenCode took it: the run ends here.
                    let outcome = RunOutcome::Interrupted {
                        reason: "stopped before the agent took the message".into(),
                    };
                    self.emit_for(&prompt.run, BackendEventKind::RunFinished { outcome });
                    // A period held undecided for it is OpenCode's own.
                    self.decide_backend();
                }
            }
            "session.inbox.delivered" => {
                let delivered = data.get("inboxID").and_then(Value::as_str);
                let ours = self
                    .prompt
                    .as_ref()
                    .is_some_and(|prompt| delivered == Some(prompt.id.as_str()));
                if ours {
                    self.claim();
                }
                if let (Some(period), Some(id)) = (self.period.as_mut(), delivered) {
                    period.messages.insert(id.to_owned());
                }
            }
            _ => {}
        }
        let mapped = self.mapper.map(event);
        for event in mapped {
            match event.kind {
                BackendEventKind::RunFinished { outcome } => {
                    // A period whose start a read-back covered (it had written nothing yet): it
                    // ended, and its idle marker counts as one told.
                    if self.period.is_none() && durable.is_some() {
                        self.open_period();
                    }
                    self.close_period(outcome);
                }
                // The session's, not a period's.
                BackendEventKind::Renamed { title } => self.renamed(title),
                kind => {
                    if self.period.is_none() {
                        // Ephemeral news (a delta, an ask) with no period open is stale: real ones
                        // come inside a period, after its durable start, and one that arrives
                        // after a read-back closed its period can't be ordered against the read.
                        if durable.is_none() {
                            tracing::debug!(session = %self.id, replayed, "dropped news for no period");
                            continue;
                        }
                        // Work with no period open: one whose start this task didn't see.
                        self.open_period();
                    }
                    self.hand_to_period(kind);
                }
            }
        }
        // What the period writes is its own: an ask about it belongs to it.
        if let (Some(period), Some(message)) = (
            self.period.as_mut(),
            data.get("assistantMessageID").and_then(Value::as_str),
        ) {
            period.messages.insert(message.to_owned());
        }
    }

    /// A permission ask. One a model's tool makes comes after its period's start and names the
    /// message it came from, so it is the period's only if that message is. One made on its own
    /// (`POST /session/{id}/permission`) names none and is shown all the same: in the period going,
    /// or by itself. Anything else (an ask overtaken by a read-back, or about a message FTLL never
    /// saw) is shown only if a read finds it still pending.
    fn asked(&mut self, event: &Value, replayed: bool) {
        let data = event.get("data").unwrap_or(&Value::Null);
        let Some(id) = data.get("id").and_then(Value::as_str).map(str::to_owned) else {
            return;
        };
        let source = data.pointer("/source/messageID").and_then(Value::as_str);
        let in_period = source.is_some_and(|message| {
            self.period
                .as_ref()
                .is_some_and(|period| period.messages.contains(message))
        });
        let show = if in_period
            || (replayed && self.pending_asks.contains(&id))
            || (source.is_none() && !replayed)
        {
            true
        } else {
            // About a message this task can't place, or held while a read-back ran that didn't
            // see it (the ask may be older than the read, or newer): a read says whether it is
            // pending, and shows it if it is.
            self.owe();
            false
        };
        if !show {
            tracing::debug!(session = %self.id, ask = %id, "an ask no read shows pending; not shown");
            return;
        }
        let kinds: Vec<BackendEventKind> = self.mapper.map(event).into_iter().map(|e| e.kind).collect();
        for kind in kinds {
            self.show_ask(&id, kind, in_period);
        }
    }

    /// Shows an ask. One about the period's own work is the period's, and ends with it. Any other
    /// (made on its own, or about work FTLL can't place) is a card in no run: OpenCode doesn't end
    /// it with a period, so no period's end may close it while it waits for its answer.
    fn show_ask(&mut self, id: &str, kind: BackendEventKind, own: bool) {
        if own && self.period.is_some() {
            self.hand_to_period(kind);
            let run = self.period.as_ref().map(|period| period.run.clone());
            self.shown.insert(id.to_owned(), run);
            return;
        }
        self.emit_session(kind);
        self.shown.insert(id.to_owned(), None);
    }

    /// An answer to an ask: shown where the ask was, and only for an ask FTLL showed.
    fn replied(&mut self, event: &Value) {
        let data = event.get("data").unwrap_or(&Value::Null);
        let Some(id) = data.get("requestID").and_then(Value::as_str) else {
            return;
        };
        let Some(run) = self.shown.remove(id) else {
            return;
        };
        let kinds: Vec<BackendEventKind> = self.mapper.map(event).into_iter().map(|e| e.kind).collect();
        for kind in kinds {
            match &run {
                Some(run) => self.emit_for(run, kind),
                None => self.emit_session(kind),
            }
        }
    }

    /// Reports something of the session's that belongs to no run.
    fn emit_session(&mut self, kind: BackendEventKind) {
        let event = BackendEvent {
            session: self.id.clone(),
            run: None,
            kind,
        };
        for ready in self.coalescer.push(event) {
            let _ = self.sink.send(ready);
        }
    }

    fn renamed(&mut self, title: String) {
        if self.mark.title.as_deref() == Some(title.as_str()) {
            return;
        }
        self.mark.title = Some(title.clone());
        let event = BackendEvent {
            session: self.id.clone(),
            run: None,
            kind: BackendEventKind::Renamed { title },
        };
        for ready in self.coalescer.push(event) {
            let _ = self.sink.send(ready);
        }
    }

    /// A busy period begins (unless one is going already).
    fn open_period(&mut self) {
        if self.period.is_some() {
            return;
        }
        // A prompt still waiting would be steered into it: refused.
        let waiting = self
            .prompt
            .as_ref()
            .is_some_and(|prompt| matches!(prompt.phase, PromptPhase::Waiting { .. }));
        if waiting && let Some(done) = self.prompt.take().and_then(|prompt| prompt.done) {
            let _ = done.send(Err(BackendError::Busy));
        }
        let pending = self.prompt.is_some();
        let run = new_run();
        let owner = if pending {
            Owner::Undecided(Vec::new())
        } else {
            self.emit_for(&run, BackendEventKind::RunStarted);
            Owner::Backend
        };
        self.period = Some(Period {
            run,
            owner,
            joined: None,
            stop: false,
            messages: BTreeSet::new(),
            orphaned: None,
        });
    }

    /// Our prompt was taken: the period going is the user's run.
    fn claim(&mut self) {
        let Some(mut prompt) = self.prompt.take() else {
            return;
        };
        // Taken, so admitted, whether or not the answer to sending it has come back yet.
        if let Some(done) = prompt.done.take() {
            let _ = done.send(Ok(()));
        }
        if self.period.is_none() {
            self.period = Some(Period {
                run: prompt.run.clone(),
                owner: Owner::Ours,
                joined: None,
                stop: false,
                messages: BTreeSet::new(),
                orphaned: None,
            });
        }
        let Some(period) = self.period.as_mut() else {
            return;
        };
        // A Stop asked before the period was known, and not yet sent for it.
        let stop_wanted = prompt.stop && !period.stop;
        match std::mem::replace(&mut period.owner, Owner::Ours) {
            Owner::Undecided(held) => {
                period.run = prompt.run.clone();
                for kind in held {
                    self.emit_for(&prompt.run, kind);
                }
            }
            Owner::Backend => {
                // Steered into work already reported as OpenCode's own: it ends with that.
                period.owner = Owner::Backend;
                period.joined = Some(prompt.run.clone());
            }
            Owner::Ours => {}
        }
        if stop_wanted && let Some(period) = self.period.as_mut() {
            period.stop = true;
            if period.orphaned.is_none() {
                self.ask_interrupt();
            }
        }
    }

    /// A period that turned out not to take our prompt is OpenCode's own.
    fn decide_backend(&mut self) {
        let Some(period) = self.period.as_mut() else {
            return;
        };
        if let Owner::Undecided(held) = std::mem::replace(&mut period.owner, Owner::Backend) {
            let run = period.run.clone();
            self.emit_for(&run, BackendEventKind::RunStarted);
            for kind in held {
                self.emit_for(&run, kind);
            }
        }
    }

    fn close_period(&mut self, outcome: RunOutcome) {
        // Seen idle after the interrupt: prompts may go out again. (Not past one that was never
        // answered: it may still land.)
        if self.quarantine != Quarantine::Unanswered {
            self.quarantine = Quarantine::Clear;
        }
        if self.period.is_none() {
            return;
        }
        self.decide_backend();
        let Some(period) = self.period.take() else { return };
        // Its asks ended with it.
        self.shown.retain(|_, run| run.as_ref() != Some(&period.run));
        self.emit_for(
            &period.run,
            BackendEventKind::RunFinished {
                outcome: outcome.clone(),
            },
        );
        if let Some(joined) = period.joined {
            self.emit_for(&joined, BackendEventKind::RunFinished { outcome });
        }
        self.mark.markers += 1;
        if self.quarantine == Quarantine::UntilIdle {
            self.quarantine = Quarantine::Clear;
        }
    }

    /// Ends the period going as failed, with an error item saying why.
    fn fail_period(&mut self, message: &str) {
        let Some(run) = self.period.as_ref().map(|period| period.run.clone()) else {
            return;
        };
        self.hand_to_period(BackendEventKind::Item {
            key: format!("error:backend:{run}"),
            status: ItemStatus::Failed,
            body: TurnItemBody::Error {
                message: message.to_owned(),
            },
        });
        self.close_period(RunOutcome::Failed {
            message: message.to_owned(),
        });
    }

    // --- gaps -------------------------------------------------------------------------------

    /// Owes a read-back covering every loss so far.
    fn owe(&mut self) {
        self.losses += 1;
        let through = self.losses;
        match self.owed.as_mut() {
            Some(owed) => owed.through = through,
            None => {
                self.owed = Some(Owed {
                    through,
                    state: Recovery::Pending,
                    backoff: FIRST_RECOVERY_RETRY,
                    admitted: false,
                });
            }
        }
    }

    fn lost(&mut self) {
        self.connected = false;
        self.flush();
        self.owe();
    }

    fn server_down(&mut self, message: &str) {
        // What the dead server was streaming died with it; the next server's read covers it.
        self.held.clear();
        // Its asks died with it: nothing will answer them.
        self.shown.clear();
        self.connected = false;
        self.flush();
        self.mapper.forget_open();
        self.owe();
        // Answers from the dead server are void, and it can't carry out an interrupt any more.
        if let Some(owed) = self.owed.as_mut()
            && matches!(owed.state, Recovery::Fetching { .. } | Recovery::RetryAt(_))
        {
            owed.state = Recovery::Pending;
        }
        self.quarantine = Quarantine::Clear;
        let until = Instant::now() + ORPHAN_LIMIT;
        if let Some(period) = self.period.as_mut() {
            // It may have ended before the server died: the next server's read says how.
            period.orphaned = Some((message.to_owned(), until));
        }
        if let Some(prompt) = self.prompt.as_mut() {
            match prompt.phase {
                // Never sent: it goes to the next server.
                PromptPhase::Waiting { .. } => {}
                PromptPhase::Dispatching | PromptPhase::Admitted => {
                    // Whether the server took it before dying shows in what it stored.
                    if let Some(done) = prompt.done.take() {
                        let _ = done.send(Err(BackendError::InDoubt));
                    }
                    prompt.phase = PromptPhase::Admitted;
                    prompt.orphaned = Some((message.to_owned(), until));
                }
            }
        }
    }

    /// Starts the read-back owed, once the stream is live (so what follows it arrives live).
    fn start_fetch(&mut self) {
        if !self.connected {
            return;
        }
        let Some(owed) = self.owed.as_ref() else { return };
        if !matches!(owed.state, Recovery::Pending) {
            return;
        }
        let Some(api) = self.api() else { return };
        self.fetches += 1;
        let (fetch, covers, server) = (self.fetches, self.losses, self.server);
        let (session, stop) = (self.id.clone(), self.mark.cursor.clone());
        let call: Call<Snapshot> = Box::pin(async move {
            for _ in 0..SNAPSHOT_TRIES {
                let before = api.session_seq(session.clone()).await?;
                let active = api.active_sessions().await?.contains(&session);
                let messages = api.messages_back_to(session.clone(), stop.clone()).await?;
                // Asks can be pending with nothing running (made on their own).
                let permissions = api.pending_permissions(session.clone()).await?;
                let inbox = api.pending_prompts(session.clone()).await?;
                let title = api.session_title(session.clone()).await?;
                let after = api.session_seq(session.clone()).await?;
                // Nothing durable happened while reading: one point in the event order.
                if before == after {
                    return Ok(Snapshot {
                        seq: after,
                        active,
                        messages,
                        permissions,
                        inbox,
                        title,
                    });
                }
            }
            Err(BackendError::Other(
                "the session kept changing while it was read".into(),
            ))
        });
        let admitted = self
            .prompt
            .as_ref()
            .is_some_and(|prompt| matches!(prompt.phase, PromptPhase::Admitted));
        if self.spawn(call, move |result| Input::Fetched {
            fetch,
            server,
            result,
        }) && let Some(owed) = self.owed.as_mut()
        {
            owed.state = Recovery::Fetching { fetch, covers };
            owed.admitted = admitted;
        }
    }

    fn fetched(&mut self, fetch: u64, server: u64, result: Result<Snapshot>) {
        let Some(owed) = self.owed.as_mut() else { return };
        let Recovery::Fetching {
            fetch: expected,
            covers,
        } = owed.state
        else {
            return;
        };
        if expected != fetch {
            return;
        }
        if server != self.server {
            owed.state = Recovery::Pending;
            return;
        }
        let snapshot = match result {
            Ok(snapshot) => snapshot,
            Err(error) => {
                // Unknown for now: read again after a while.
                tracing::warn!(session = %self.id, %error, "could not read the session; will retry");
                owed.state = Recovery::RetryAt(Instant::now() + owed.backoff);
                owed.backoff = (owed.backoff * 2).min(MAX_RECOVERY_RETRY);
                return;
            }
        };
        let admitted = owed.admitted;
        if covers >= owed.through {
            self.owed = None;
        } else {
            // A later loss: read again after applying this.
            owed.state = Recovery::Pending;
        }
        self.apply(snapshot, admitted);
    }

    /// Brings the session's runs up to what a snapshot shows.
    /// `admitted`: our prompt was admitted before this read began, so its absence means something.
    fn apply(&mut self, snapshot: Snapshot, admitted: bool) {
        let cursor = self.mark.cursor.clone();
        // An empty cursor stands for the session's start: everything stored is new.
        let start = cursor.as_deref() == Some("");
        let found = start
            || cursor.as_deref().is_some_and(|cursor| {
                snapshot
                    .messages
                    .iter()
                    .any(|m| m.get("id").and_then(Value::as_str) == Some(cursor))
            });
        if cursor.is_some() && !found {
            tracing::warn!(session = %self.id, "the last message seen is gone; treating what is stored as history");
        }
        // Without a cursor (or with one OpenCode no longer has), what came before is history:
        // only a period going counts.
        let baseline = !found;
        // Newer than the cursor, which only ever rests on a final message: a period's idle marker,
        // or the last message of one that died. A period still going is read whole.
        let at = snapshot
            .messages
            .iter()
            .position(|m| cursor.is_some() && m.get("id").and_then(Value::as_str) == cursor.as_deref())
            .unwrap_or(snapshot.messages.len());
        let fresh: Vec<Value> = snapshot.messages[..at].to_vec();
        let (ended, open) = periods(&fresh);
        if !baseline {
            // Periods that ended live since the cursor are told already.
            for period in ended.iter().skip(self.mark.markers as usize) {
                let recovered = recover(period, &[], false);
                self.take_period(period, recovered.items);
                // Its idle marker says how it ended.
                if let Some(outcome) = recovered.outcome {
                    self.close_period(outcome);
                }
            }
        }
        let mut dead_end: Option<String> = None;
        let prompt_stored = self.prompt.as_ref().is_some_and(|prompt| {
            open.iter()
                .any(|m| m.get("id").and_then(Value::as_str) == Some(prompt.id.as_str()))
        });
        let pending = self
            .prompt
            .as_ref()
            .is_some_and(|prompt| snapshot.inbox.contains(&prompt.id));
        // A prompt admitted before this read, stored nowhere and pending nowhere: a Stop withdrew
        // it (its `session.inbox.cancelled` fell in the gap), busy or not.
        let withdrawn = self
            .prompt
            .as_ref()
            .is_some_and(|prompt| prompt.stop && admitted && !prompt_stored && !pending);
        // Admitted while this read ran: the read may predate it, and its events may be ones the
        // read covers. Read again, from a point after it.
        let unclear = self.prompt.as_ref().is_some_and(|prompt| {
            !admitted && matches!(prompt.phase, PromptPhase::Admitted) && !prompt_stored && !pending
        });
        if unclear {
            self.owe();
        }
        if withdrawn && let Some(mut prompt) = self.prompt.take() {
            if let Some(done) = prompt.done.take() {
                let _ = done.send(Err(BackendError::Cancelled));
            }
            let outcome = RunOutcome::Interrupted {
                reason: "stopped before the agent took the message".into(),
            };
            self.emit_for(&prompt.run, BackendEventKind::RunFinished { outcome });
            // A period held undecided for it is OpenCode's own.
            self.decide_backend();
        }
        // Busy, with nothing after the last idle marker and no period known: the period that
        // marker closed is settling (OpenCode counts a session active until its cleanup is done,
        // which writes nothing). Not a new period: new work shows itself.
        let settling = snapshot.active && open.is_empty() && self.period.is_none();
        if settling {
            if self.quarantine == Quarantine::Unknown {
                self.quarantine = Quarantine::Clear;
            }
        } else if snapshot.active {
            let recovered = recover(&open, &[], true);
            if self.period.is_none() {
                self.open_period();
            }
            if prompt_stored {
                self.claim();
            }
            if let Some(period) = self.period.as_mut() {
                period.messages.extend(
                    open.iter()
                        .filter_map(|m| m.get("id").and_then(Value::as_str))
                        .map(str::to_owned),
                );
            }
            self.take_items(recovered.items);
            // Whatever an interrupt did, the session is busy: a Stop still wanted goes again.
            if self.quarantine == Quarantine::Unknown
                && let Some(period) = self.period.as_mut()
                && period.stop
            {
                self.quarantine = Quarantine::Clear;
                self.ask_interrupt();
            }
        } else {
            let died = !open.is_empty() || self.period.is_some();
            if died && !baseline {
                // Work after the last idle marker with nothing running: it stopped without one.
                if self.period.is_none() {
                    self.open_period();
                }
                if prompt_stored {
                    self.claim();
                }
                let recovered = recover(&open, &[], false);
                self.take_items(recovered.items);
                let message = self
                    .period
                    .as_ref()
                    .and_then(|period| period.orphaned.as_ref().map(|(m, _)| m.clone()))
                    .unwrap_or_else(|| "OpenCode stopped before this run finished.".into());
                self.fail_period(&message);
                // Dead, so final: accounted for, though no idle marker closes it.
                dead_end = open
                    .first()
                    .and_then(|m| m.get("id"))
                    .and_then(Value::as_str)
                    .map(str::to_owned);
            }
            // Idle: an interrupt that was answered has done what it will. One that never was may
            // still land, whatever a read shows.
            if self.quarantine != Quarantine::Unanswered {
                self.quarantine = Quarantine::Clear;
            }
        }
        // A prompt whose answer never came (its server died, or the request failed), stored and
        // pending nowhere: OpenCode never took it.
        let lost = self
            .prompt
            .as_ref()
            .is_some_and(|prompt| prompt.orphaned.is_some() && !prompt_stored && !pending);
        if lost {
            let message = self
                .prompt
                .as_ref()
                .and_then(|prompt| prompt.orphaned.as_ref().map(|(m, _)| m.clone()))
                .unwrap_or_default();
            self.end_prompt(
                RunOutcome::Failed {
                    message: message.clone(),
                },
                Some(message),
            );
            // A period held undecided for it is OpenCode's own.
            self.decide_backend();
        }
        if let Some(prompt) = self.prompt.as_mut()
            && prompt_stored
        {
            prompt.orphaned = None;
        }
        if let Some(prompt) = self.prompt.as_mut()
            && pending
        {
            if prompt.stop {
                // A Stop's withdrawal that got no answer (or not yet): tried again while pending.
                if matches!(prompt.phase, PromptPhase::Admitted) {
                    self.withdraw();
                }
            } else if prompt.orphaned.take().is_some() && !snapshot.active {
                // Kept by OpenCode across its server's death, but nothing wakes the session for it
                // (plain `serve` resumes nothing). Sent again under its id: OpenCode answers with
                // the first admission and wakes the session.
                prompt.resend = true;
            }
        }
        // Prompts whose runs ended unconfirmed: withdrawn while OpenCode still holds them.
        for id in std::mem::take(&mut self.stale) {
            if snapshot.inbox.contains(&id) {
                self.withdraw_id(id.clone());
                self.stale.push(id);
            }
        }
        // Asks shown and pending no more were answered (or withdrawn) in the gap: their cards
        // close, with whatever answer is unknown.
        let gone: Vec<String> = self
            .shown
            .keys()
            .filter(|id| {
                !snapshot
                    .permissions
                    .iter()
                    .any(|p| p.get("id").and_then(Value::as_str) == Some(id.as_str()))
            })
            .cloned()
            .collect();
        for id in gone {
            let event = json!({
                "type": "permission.replied",
                "data": { "sessionID": self.id.0, "requestID": id }
            });
            self.replied(&event);
        }
        // Asks pending now, wherever they came from: none goes unshown.
        self.pending_asks = snapshot
            .permissions
            .iter()
            .filter_map(|p| p.get("id").and_then(Value::as_str).map(str::to_owned))
            .collect();
        for permission in &snapshot.permissions {
            let Some(id) = permission.get("id").and_then(Value::as_str).map(str::to_owned) else {
                continue;
            };
            let own = permission
                .pointer("/source/messageID")
                .and_then(Value::as_str)
                .is_some_and(|message| {
                    self.period
                        .as_ref()
                        .is_some_and(|period| period.messages.contains(message))
                });
            let event = json!({ "type": "permission.asked", "data": permission });
            let kinds: Vec<BackendEventKind> = self.mapper.map(&event).into_iter().map(|e| e.kind).collect();
            for kind in kinds {
                self.show_ask(&id, kind, own);
            }
        }
        // Accounted up to the last period that ended: one still going can change anywhere, so it
        // is read whole next time. Without one, the session's start (an empty cursor).
        let last_end = snapshot
            .messages
            .iter()
            .find(|m| crate::mapper::is_idle(m))
            .and_then(|m| m.get("id"))
            .and_then(Value::as_str);
        match dead_end.as_deref().or(last_end) {
            Some(end) => self.mark.cursor = Some(end.to_owned()),
            None if self.mark.cursor.is_none() || baseline => {
                self.mark.cursor = Some(String::new());
            }
            None => {}
        }
        self.mark.markers = 0;
        // A title changed in the gap has no other way back.
        if let Some(title) = snapshot.title {
            self.renamed(title);
        }
        if let Some(seq) = snapshot.seq {
            self.mark.floor = Some(self.mark.floor.map_or(seq, |floor| floor.max(seq)));
        }
    }

    /// Opens (or continues) the period a stored, ended period's messages belong to, and hands it
    /// its items.
    fn take_period(&mut self, messages: &[Value], items: Vec<BackendEventKind>) {
        if self.period.is_none() {
            self.open_period();
        }
        let ours = self.prompt.as_ref().is_some_and(|prompt| {
            messages
                .iter()
                .any(|m| m.get("id").and_then(Value::as_str) == Some(prompt.id.as_str()))
        });
        if ours {
            self.claim();
        }
        self.take_items(items);
    }

    // --- timers -----------------------------------------------------------------------------

    /// After every input: handles held events once read back, sends a Stop that is due, sends what
    /// may go out, starts the read-back owed.
    fn advance(&mut self) {
        if self.owed.is_none() {
            for event in std::mem::take(&mut self.held) {
                self.attribute(&event, true);
            }
        }
        self.dispatch();
        self.start_fetch();
        if let Some(shared) = self.shared.upgrade() {
            shared.remember(&self.id, &self.mark);
        }
    }

    /// The next deadline that has work behind it.
    fn next_due(&self) -> Option<Instant> {
        let waiting = self.prompt.as_ref().and_then(|prompt| match prompt.phase {
            PromptPhase::Waiting { until } => Some(until),
            _ => None,
        });
        let prompt_orphan = self
            .prompt
            .as_ref()
            .and_then(|prompt| prompt.orphaned.as_ref().map(|(_, until)| *until));
        let period_orphan = self
            .period
            .as_ref()
            .and_then(|period| period.orphaned.as_ref().map(|(_, until)| *until));
        let recovery = self.owed.as_ref().and_then(|owed| match owed.state {
            Recovery::RetryAt(at) if self.connected => Some(at),
            _ => None,
        });
        let evict = (!self.busy()).then(|| self.idle_since + self.evict_after);
        [waiting, prompt_orphan, period_orphan, recovery, evict]
            .into_iter()
            .flatten()
            .min()
    }

    /// Handles what is due. True when the task should end.
    fn on_timer(&mut self, inputs: &mpsc::Receiver<Input>) -> bool {
        let now = Instant::now();
        if let Some(prompt) = self.prompt.as_mut()
            && let PromptPhase::Waiting { until } = prompt.phase
            && until <= now
        {
            // Never sent: no run to end. The caller reports the failure.
            let why = if self.quarantine == Quarantine::Unanswered {
                "OpenCode never answered a Stop in this session, which may still land; FTLL sends \
                 nothing more here until OpenCode restarts"
            } else {
                "the opencode event stream is not connected"
            };
            if let Some(done) = self.prompt.take().and_then(|prompt| prompt.done) {
                let _ = done.send(Err(BackendError::Other(why.into())));
            }
            return false;
        }
        if let Some(message) = self
            .period
            .as_ref()
            .and_then(|period| period.orphaned.as_ref())
            .filter(|(_, until)| *until <= now)
            .map(|(message, _)| message.clone())
        {
            // No server said how it ended in time.
            self.fail_period(&message);
            return false;
        }
        if let Some(message) = self
            .prompt
            .as_ref()
            .and_then(|prompt| prompt.orphaned.as_ref())
            .filter(|(_, until)| *until <= now)
            .map(|(message, _)| message.clone())
        {
            // OpenCode may still hold it: withdrawn once a server can say so.
            if let Some(id) = self.prompt.as_ref().map(|prompt| prompt.id.clone()) {
                self.stale.push(id);
                self.owe();
            }
            self.end_prompt(
                RunOutcome::Failed {
                    message: message.clone(),
                },
                Some(message),
            );
            return false;
        }
        if let Some(owed) = self.owed.as_mut()
            && let Recovery::RetryAt(at) = owed.state
            && at <= now
        {
            owed.state = Recovery::Pending;
            return false;
        }
        if !self.busy() && self.idle_since + self.evict_after <= now {
            let Some(shared) = self.shared.upgrade() else {
                return true;
            };
            if shared.evict(&self.id, &self.inbox, self.mark.clone(), || inputs.is_empty()) {
                return true;
            }
            self.idle_since = now;
        }
        false
    }
}
