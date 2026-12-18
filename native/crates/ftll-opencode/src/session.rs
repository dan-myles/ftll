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
//!   server is gone. FTLL retires a server it runs for that once nothing else depends on it
//!   ([`Shared::retirement_due`]). An interrupt that never reached OpenCode, or that OpenCode
//!   answered with an error, is settled: a read shows what it did.
//! - **Gaps.** Losing the stream (or the server) owes a read-back: a snapshot of the session's
//!   activity, stored messages, pending asks, pending prompts and title, bracketed by its durable
//!   event sequence number so it is a single point in the event order. Stored messages are cut
//!   into periods at their idle markers. A session active with nothing after its last idle marker
//!   is settling the period that marker closed, not running a new one. Live events wait meanwhile;
//!   afterwards, durable ones the snapshot already covers are dropped.
//! - **Server death.** The period going waits for the next server's read-back to say how it ended
//!   (its idle marker), or fails; an interrupt for it would only wake the next server. What that
//!   read shows stored after the death (on the dead server's clock, [`Api::clock`]) is a later
//!   period's: the next server may start one (a subagent's report wakes the session) before its
//!   read lands, and the dead period has no idle marker to end it. A prompt
//!   OpenCode still holds after its server died is sent again under its id, which wakes the
//!   session; one whose run ended before OpenCode said it never ran is withdrawn once a read finds
//!   it pending.
//! - A task with nothing to do is evicted after a while; one whose daemon stopped listening ends.
//!
//! Approvals: a thread's session also owns its subagents' permission requests and questions
//! ([`crate::requests`]), which the stream reader sends it; they take the place of the asks above.
//! A request asked by the period's own work (a tool's, about a message the period wrote) shows in
//! its run and ends with it; any other (made on its own, or a subagent's, which works in the
//! background) is a card in no run, ended by its own work or answer, and checked with OpenCode
//! when that is unclear. Read-backs read them all, with the session's snapshot. A prompt waits for
//! the session to be made ready (on the server without project config, its project instructions
//! attached), and for any Stop's subagent sweep to finish.
//!
//! Transcript:
//! - Every input from the stream goes through one routing task ([`Routes`]), in order: a subagent's
//!   child session's events, and a shell's, go to the task of the root it belongs to, held while
//!   that isn't known. A child's work belongs to the parent session's current period (held while
//!   that period is undecided); it never opens or closes one, and its durable sequence numbers are
//!   its own session's, so they never move the root's floor.
//! - A running shell's output is read while it runs; each reader belongs to its period and server
//!   ([`Period::shells`]).
//! - A read-back of the root reads what each child its periods' cards name did since the period
//!   started, each on its own, versioned against live work (see [`Session::recover_children`]).
//!
//! Composer:
//! - A run starts on [`Work`]: a prompt (under the id the daemon minted, with its files), a slash
//!   command or a compaction. A command or compaction carries no id OpenCode echoes, so the first
//!   period to open after it is admitted is its run.
//! - A prompt that asks to steer ([`Intent::Steer`]) while a period is open joins it: OpenCode
//!   steers it in, and the period owns what follows. Its answer comes back as [`Input::Joined`].
//!   Anything else meeting an open period is Busy, as above.
//! - A replayed prompt (one the daemon may have sent before a restart) that OpenCode admits again
//!   owes a read back to its id: if OpenCode took it in a period that has ended, that period's
//!   work goes to the replay's run, and a replayed start ends as that period did.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::Duration;

use ftll_backend::{
    BackendError, BackendEvent, BackendEventKind, EventSink, Intent, Prompt as Message, Result, SessionId,
};
use ftll_protocol::{ApprovalId, ItemStatus, RunId, RunOutcome, TurnItemBody};
use ftll_retry::{Backoff, Retry};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;

use crate::api::{Api, Call};
use crate::coalesce::{Coalescer, FLUSH_EVERY};
use crate::held::HeldStore;
use crate::http::Client;
use crate::mapper::{
    ChildHistory, Claim, Mapper, Recovered, calls_naming, periods, recover, recover_child, run_start,
    subagents,
};
use crate::requests::{Pending, Stale};
use crate::routes::{Lookup, Out, Routes};
use crate::shell_output;

/// The waits before reading a session or a subagent back again after a failed or unsettled read.
const RECOVERY_RETRY: Backoff = Backoff {
    first: Duration::from_millis(200),
    max: Duration::from_secs(5),
};
/// Bracketed reads per snapshot before giving up for now: a session busy without pause keeps
/// moving its sequence number, and is read again later rather than in a loop.
const SNAPSHOT_TRIES: u32 = 4;
/// How long a run whose server died waits for the next server to say how it ended.
const ORPHAN_LIMIT: Duration = Duration::from_secs(120);
/// Server deaths a task remembers to split the periods replays find (S4), at most.
const DEATHS_KEPT: usize = 16;
/// Later prompts of periods a replay settled, kept for their own replays (S4), at most.
const STEERED_IN_KEPT: usize = 256;
/// Subagent starts a task remembers for its Stops, at most; past it only the latest periods'.
const BIRTHS_KEPT: usize = 4096;
/// Inputs queued for the routing task before the stream reader waits.
const ROUTING_INBOX: usize = 1024;
/// How many child sessions one read-back follows, nested ones included.
const MAX_RECOVERED_CHILDREN: usize = 64;
/// How many times a child session's read-back is tried before its card says it couldn't be.
const CHILD_ATTEMPTS: u32 = 8;
/// How soon a child read overtaken by live work is asked again.
const STALE_READ_RETRY: Duration = Duration::from_secs(1);
/// Subagent cards whose run is remembered, at most.
const CARDS: usize = 1024;
/// Why a prompt OpenCode admitted never reached the agent.
const WITHDRAWN: &str = "Not sent: stopped before the agent took the message";
const LOST: &str = "OpenCode stopped before the agent took the message";
const IN_DOUBT: &str = "OpenCode stopped before saying whether the agent took the message";

/// What a run starts on.
pub enum Work {
    /// A message, under `id`, the id the daemon minted for it.
    Prompt {
        id: String,
        prompt: Message,
    },
    /// A slash command, by name, with its arguments.
    Command {
        name: String,
        arguments: String,
    },
    Compact,
}

impl Work {
    fn steers(&self) -> bool {
        matches!(self, Work::Prompt { prompt, .. } if prompt.intent == Intent::Steer)
    }

    fn replay(&self) -> bool {
        matches!(self, Work::Prompt { prompt, .. } if prompt.replay)
    }

    /// The id OpenCode will know it by: a prompt's.
    fn id(&self) -> Option<String> {
        match self {
            Work::Prompt { id, .. } => Some(id.clone()),
            _ => None,
        }
    }

    fn call(&self, api: &dyn Api, session: SessionId) -> Call<()> {
        match self {
            Work::Prompt { id, prompt } => api.prompt(session, id.clone(), prompt.clone()),
            Work::Command { name, arguments } => api.command(session, name.clone(), arguments.clone()),
            Work::Compact => api.compact(session),
        }
    }
}

/// What a session's task is told.
pub enum Input {
    /// Start the daemon's run `run` on `work`, or join the period open when it steers; `done` gets
    /// whether OpenCode admitted it.
    Send {
        run: RunId,
        work: Work,
        done: oneshot::Sender<Result<()>>,
    },
    /// The answer to prompt `id` steered into the period open; see [`Work`]. `replay`: it may
    /// have been sent before.
    Joined {
        server: u64,
        run: RunId,
        id: String,
        replay: bool,
        result: Result<()>,
        done: oneshot::Sender<Result<()>>,
    },
    /// Withdraw prompt `id` if OpenCode holds it untaken: once a read finds it there.
    Withdraw {
        id: String,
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
        /// Recovery: when it was found dead, on its clock: no message of its is newer.
        at: f64,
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
    // Transcript
    /// New output of a running shell, read for period `period` from server `server`.
    ShellOutput {
        period: u64,
        server: u64,
        shell: String,
        text: String,
    },
    /// A subagent's child session read back, for its cards' revision `revision`.
    ChildRecovered {
        child: String,
        revision: u64,
        server: u64,
        result: Result<ChildBack>,
    },
    // Approvals
    /// The session is ready for prompt `prompt` (the project's instructions attached), or isn't.
    Prepared {
        prompt: String,
        result: Result<()>,
    },
    /// The subagent sessions a Stop found to stop, for the periods up to `upto`.
    Listed {
        result: Result<Vec<SessionId>>,
        done: oneshot::Sender<Result<()>>,
        upto: u64,
    },
    /// A Stop's subagents are stopped, or some couldn't be.
    Swept {
        result: Result<()>,
        done: oneshot::Sender<Result<()>>,
    },
    /// Whether request `key`, shown with no period open, still waits on the server it was asked on.
    Verified {
        key: String,
        server: u64,
        result: Result<bool>,
    },
    /// Which session asked `request`, if it waits here.
    Asker {
        request: ApprovalId,
        reply: oneshot::Sender<Option<SessionId>>,
    },
}

/// What a read-back found waiting on the user under the session, and what was known when it
/// went out.
pub struct RequestsFound {
    known: crate::requests::Snapshot,
    pending: Pending,
}

/// What reading a child session back found.
pub enum ChildBack {
    /// What it showed.
    Items(ChildSnapshot),
    /// It no longer exists.
    Gone,
    /// Its history is longer than FTLL reads back and doesn't reach the run's start.
    TooLong,
}

/// A child session as read back.
pub struct ChildSnapshot {
    /// Its items under the cards that claim it.
    pub items: Vec<BackendEventKind>,
    /// It was running when read.
    pub active: bool,
    /// The child's sequence number the read stands at, if it was one point in the child's order
    /// (everything up to it is in the items).
    pub covered: Option<u64>,
    /// Recovery: its sequence number stood still while it was read. A read the child kept moving
    /// under is shown, but read again.
    pub consistent: bool,
    /// How its latest period ended, with its last reply.
    pub ended: Option<(ItemStatus, Option<String>)>,
    /// Idle, with prompts in its inbox that a period will take once something starts it.
    pub pending: bool,
    /// Its periods, oldest first.
    pub history: Vec<crate::mapper::PeriodOf>,
    /// The parent's model steps that made the calls naming it, by card.
    pub steps: Vec<(String, (f64, f64))>,
}

/// What the routing task is told, in stream order.
enum Routing {
    Live(Value),
    Up,
    Down,
    ServerDown(String, f64),
    ServerUp(u64),
    /// OpenCode's answer to lookup attempt `.1` about session `.0`.
    Answer(String, u64, Result<Lookup>),
    /// A root's task found the card a child works for.
    Claim(String, SessionId),
}

/// One consistent read of a session: everything stored up to durable sequence number `seq`.
pub struct Snapshot {
    seq: Option<u64>,
    active: bool,
    /// Newest first, back to the cursor (or the newest idle marker without one).
    messages: Vec<Value>,
    /// Recovery: the read got back there, rather than stopping at its bounds.
    whole: bool,
    /// Prompts admitted but not yet taken.
    inbox: Vec<String>,
    title: Option<String>,
    // Approvals
    /// The session's requests and its subagents', read at the same point.
    requests: Option<Box<RequestsFound>>,
    /// Composer: messages newest first back to each replayed prompt's id, to find where it went.
    replayed: Vec<Value>,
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

/// A session the daemon keeps, with the mark its last [`BackendEventKind::Checkpoint`] gave (S4).
pub type Known = (SessionId, Option<String>);

/// Where a session's events have been accounted up to; kept after its task is evicted.
#[derive(Debug, Clone, Default)]
struct Mark {
    /// Calls the cursor can pass before their children finish or their reads return.
    children: Vec<Claim>,
    /// The newest stored message accounted for.
    cursor: Option<String>,
    /// Durable events up to this sequence number are accounted for.
    floor: Option<u64>,
    /// Periods that ended live since the cursor last moved: their idle markers are newer than it.
    markers: u32,
    /// The session's title as last told: a read-back tells a change made in a gap.
    title: Option<String>,
    // S4
    /// Resumed on a server this process started: the server the last daemon drove died by then
    /// (on this clock), and a period it left without an idle marker died with it.
    died_at: Option<f64>,
}

// S4
impl Mark {
    /// What the daemon keeps across restarts: the cursor and the periods told past it. (The floor
    /// and title are what the first read-back after a start reads again.)
    fn encode(&self) -> Option<String> {
        let cursor = self.cursor.as_ref()?;
        Some(
            serde_json::json!({ "cursor": cursor, "markers": self.markers, "children": self.children })
                .to_string(),
        )
    }

    /// A mark [`Mark::encode`] made, or an empty one (a session nothing in which is told yet: all
    /// of it is new); none for anything else (what the session holds then reads as history).
    fn decode(mark: &str) -> Option<Self> {
        if mark.is_empty() {
            return Some(Self {
                cursor: Some(String::new()),
                ..Self::default()
            });
        }
        let value: Value = serde_json::from_str(mark).ok()?;
        Some(Self {
            children: value
                .get("children")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .take(MAX_RECOVERED_CHILDREN)
                .filter_map(|claim| serde_json::from_value(claim.clone()).ok())
                .collect(),
            cursor: Some(value.get("cursor")?.as_str()?.to_owned()),
            markers: u32::try_from(value.get("markers")?.as_u64()?).ok()?,
            ..Self::default()
        })
    }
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
    /// Known sessions not read since this process started: what happened while no daemon
    /// listened (a title changed, a period ended) is read back once their task starts.
    unread: Mutex<HashSet<SessionId>>,
    /// Sessions no thread runs on any more: never kept up to date again, but still roots, so their
    /// late events aren't taken for a subagent's.
    forgotten: Mutex<HashSet<SessionId>>,
    options: Options,
    /// Session task wake-ups, for tests that check idle tasks stay asleep.
    wakeups: AtomicU64,
    // Transcript
    /// Held events and kept bodies of routing and every session task, under one budget.
    pub held: HeldStore,
    /// The routing task's inbox, started on first use; and its own, for answers and claims.
    router: Mutex<Option<(mpsc::Sender<Routing>, mpsc::UnboundedSender<Routing>)>>,
    /// The child session each recent ask came from, so its answer goes there.
    asks: Mutex<(HashMap<String, SessionId>, std::collections::VecDeque<String>)>,
    // Approvals
    /// Every request settled on the stream, wherever it was routed.
    pub settlements: crate::requests::Settlements,
    /// The project instructions attached to each session.
    pub instructions: crate::instructions::Attached,
    // Recovery
    /// Sessions with work on the server a restart would cut (a period, a prompt it holds, an
    /// interrupt or sweep out, a subagent at work, a request waiting on the user).
    holding: Mutex<BTreeSet<SessionId>>,
    /// An interrupt's answer was lost on the server running now: retiring it settles that.
    retire: AtomicBool,
    /// Bumped whenever `holding` or `retire` changes.
    retire_changed: watch::Sender<u64>,
    // Hub core
    /// The hub context each session carries.
    pub context: crate::context::Applied,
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
    /// A synchronous goal control belongs to the daemon's run, even without a model call.
    pub(crate) fn finish_goal_control(&self, session: SessionId, run: RunId, message: String) -> Result<()> {
        for kind in [
            BackendEventKind::Item {
                key: format!("goal-{run}"),
                status: ItemStatus::Completed,
                body: TurnItemBody::SystemNotice { message },
                parent: None,
            },
            BackendEventKind::RunFinished {
                outcome: RunOutcome::Completed,
            },
        ] {
            self.sink
                .send(BackendEvent {
                    session: session.clone(),
                    run: Some(run.clone()),
                    kind,
                })
                .map_err(|_| BackendError::NotRunning("opencode"))?;
        }
        Ok(())
    }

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
            unread: Mutex::default(),
            forgotten: Mutex::default(),
            options,
            wakeups: AtomicU64::new(0),
            held: HeldStore::default(),
            router: Mutex::default(),
            asks: Mutex::default(),
            settlements: crate::requests::Settlements::default(),
            instructions: crate::instructions::Attached::default(),
            holding: Mutex::default(),
            retire: AtomicBool::new(false),
            retire_changed: watch::channel(0).0,
            context: crate::context::Applied::default(),
        }
    }

    // Recovery

    /// Asks for the server running now to be retired: an interrupt's answer was lost on it, and
    /// only its end shows the interrupt won't land on what runs next.
    fn want_retirement(&self) {
        if !self.retire.swap(true, Ordering::SeqCst) {
            self.retire_changed.send_modify(|n| *n += 1);
        }
    }

    /// Whether a retirement is wanted, for tests.
    pub fn retirement_wanted(&self) -> bool {
        self.retire.load(Ordering::SeqCst)
    }

    /// Notes whether `session` has work on the server a restart would cut.
    fn set_holding(&self, session: &SessionId, holding: bool) {
        let changed = {
            let mut sessions = lock(&self.holding);
            if holding {
                sessions.insert(session.clone())
            } else {
                sessions.remove(session)
            }
        };
        if changed {
            self.retire_changed.send_modify(|n| *n += 1);
        }
    }

    /// Returns once the server should be retired: an interrupt's answer was lost on it, and no
    /// session has work on it a restart would cut. Whoever runs the server then replaces it
    /// ([`Shared::server_down`], [`Shared::server_up`]); the replacement settles the interrupt.
    /// Cancel-safe.
    pub async fn retirement_due(&self) {
        let mut changed = self.retire_changed.subscribe();
        loop {
            if self.retire.load(Ordering::SeqCst) && lock(&self.holding).is_empty() {
                return;
            }
            if changed.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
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
    ///
    /// S4: with the mark the daemon kept for each, a session's first read-back picks up where the
    /// last daemon's left off, so what OpenCode did while no daemon listened is told. One with none
    /// (never told, or from before marks) takes what is stored as history.
    ///
    /// `own`: this process started the server, so the one the last daemon drove died by now.
    pub fn know(&self, sessions: impl IntoIterator<Item = Known>, own: bool) {
        let at = own.then(|| self.api().clock());
        let mut known = lock(&self.known);
        let mut unread = lock(&self.unread);
        for (session, mark) in sessions {
            if !known.contains_key(&session) {
                unread.insert(session.clone());
            }
            let entry = known.entry(session).or_default();
            if entry.cursor.is_none()
                && let Some(mark) = mark.as_deref().and_then(Mark::decode)
            {
                *entry = Mark { died_at: at, ..mark };
            }
        }
    }

    /// Whether `session` is one this server's sessions are kept up to date for.
    pub fn knows(&self, session: &SessionId) -> bool {
        lock(&self.known).contains_key(session)
    }

    /// No thread runs on `session` any more: it isn't read back after a gap or a restart again.
    pub fn forget(&self, session: &SessionId) {
        lock(&self.known).remove(session);
        lock(&self.unread).remove(session);
        lock(&self.forgotten).insert(session.clone());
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

    /// The sessions whose tasks run now.
    pub fn task_ids(&self) -> Vec<SessionId> {
        let mut ids: Vec<SessionId> = lock(&self.sessions)
            .iter()
            .filter(|(_, inbox)| !inbox.is_closed())
            .map(|(id, _)| id.clone())
            .collect();
        ids.sort();
        ids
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
        let unread = lock(&self.unread).remove(session);
        let (inbox, inputs) = mpsc::channel(self.options.inbox);
        let mut task = Session::new(self, session, mark, inbox.downgrade());
        if unread {
            task.owe();
        }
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
        self.route(Routing::Up).await;
    }

    /// The event stream dropped.
    pub async fn stream_down(self: &Arc<Self>) {
        self.connected.send_replace(false);
        self.route(Routing::Down).await;
    }

    /// An event from the stream, for the session it belongs to.
    pub async fn live(self: &Arc<Self>, event: Value) {
        self.route(Routing::Live(event)).await;
    }

    /// The server is gone.
    pub async fn server_down(self: &Arc<Self>, message: &str) {
        self.connected.send_replace(false);
        let at = self.api().clock();
        self.route(Routing::ServerDown(message.to_owned(), at)).await;
    }

    /// A restarted server replaced the old one; `client` reaches it, `api` stands for it.
    pub async fn server_up(self: &Arc<Self>, api: Arc<dyn Api>, client: Option<Client>) {
        *lock(&self.api) = api;
        *lock(&self.client) = client;
        // Recovery: whatever was sent to the old server can't land on this one.
        if self.retire.swap(false, Ordering::SeqCst) {
            self.retire_changed.send_modify(|n| *n += 1);
        }
        self.servers.send_modify(|server| *server += 1);
        let server = *self.servers.borrow();
        self.route(Routing::ServerUp(server)).await;
    }

    /// Hands `input` to the routing task, in order with everything before it, starting the task
    /// if it isn't running.
    async fn route(self: &Arc<Self>, input: Routing) {
        let inbox = {
            let mut router = lock(&self.router);
            match router.as_ref().filter(|(inbox, _)| !inbox.is_closed()) {
                Some((inbox, _)) => inbox.clone(),
                None => {
                    let (inbox, inputs) = mpsc::channel(ROUTING_INBOX);
                    let (own, own_inputs) = mpsc::unbounded_channel();
                    tokio::spawn(route_events(
                        Arc::downgrade(self),
                        inputs,
                        own_inputs,
                        own.clone(),
                    ));
                    *router = Some((inbox.clone(), own));
                    inbox
                }
            }
        };
        let _ = inbox.send(input).await;
    }

    /// Tells routing that `child`'s work goes to `root`'s task.
    fn claim(&self, child: String, root: &SessionId) {
        if let Some((_, own)) = lock(&self.router).as_ref() {
            let _ = own.send(Routing::Claim(child, root.clone()));
        }
    }

    /// Approvals: a subagent's new session, on the server without project config, gets its
    /// project's instructions.
    fn subagent_instructions(self: &Arc<Self>, event: &Value) {
        if !self.instructions.enabled()
            || event["type"] != "session.created"
            || !event["data"]["parentID"].is_string()
        {
            return;
        }
        let (Some(child), Some(directory)) = (
            event["data"]["sessionID"].as_str(),
            event.pointer("/data/location/directory").and_then(Value::as_str),
        ) else {
            return;
        };
        let (shared, child, directory) = (self.clone(), SessionId(child.to_owned()), directory.to_owned());
        tokio::spawn(async move {
            if let Err(error) = crate::instructions::attach(&shared, &child, &directory).await {
                tracing::warn!(%child, %error, "a subagent runs without the project's instructions");
            }
        });
    }

    /// The child session that asked `approval`, if a child did.
    pub fn asked_in(&self, approval: &ftll_protocol::ApprovalId) -> Option<SessionId> {
        lock(&self.asks).0.get(approval.as_str()).cloned()
    }

    /// Notes which session asked, for an ask from a child session.
    fn note_ask(&self, event: &Value) {
        if event.get("type").and_then(Value::as_str) != Some("permission.asked") {
            return;
        }
        let data = event.get("data").unwrap_or(&Value::Null);
        let (Some(id), Some(session)) = (
            data.get("id").and_then(Value::as_str),
            data.get("sessionID").and_then(Value::as_str),
        ) else {
            return;
        };
        if self.is_root(session) {
            return;
        }
        self.remember_ask(id, session);
    }

    /// Notes that child `session` asked `id`.
    fn remember_ask(&self, id: &str, session: &str) {
        let mut asks = lock(&self.asks);
        if asks
            .0
            .insert(id.to_owned(), SessionId(session.to_owned()))
            .is_none()
        {
            asks.1.push_back(id.to_owned());
            while asks.1.len() > CARDS {
                if let Some(oldest) = asks.1.pop_front() {
                    asks.0.remove(&oldest);
                }
            }
        }
    }

    /// Whether `session` is one FTLL treats as top-level: it has had a task.
    fn is_root(&self, session: &str) -> bool {
        let session = SessionId(session.to_owned());
        lock(&self.known).contains_key(&session) || lock(&self.forgotten).contains(&session)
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
        self.remember(session, &mark);
        true
    }

    fn remember(&self, session: &SessionId, mark: &Mark) {
        if !lock(&self.forgotten).contains(session) {
            lock(&self.known).insert(session.clone(), mark.clone());
        }
    }
}

/// The routing task: everything from the stream, lookup answers and claims, in order, each to
/// the session task it belongs to. Ends with the backend.
async fn route_events(
    shared: Weak<Shared>,
    mut inputs: mpsc::Receiver<Routing>,
    mut own_inputs: mpsc::UnboundedReceiver<Routing>,
    own: mpsc::UnboundedSender<Routing>,
) {
    let Some(held) = shared.upgrade().map(|s| s.held.clone()) else {
        return;
    };
    let mut routes = Routes::new(held);
    loop {
        let due = routes.next_due();
        let input = tokio::select! {
            biased;
            Some(input) = own_inputs.recv() => Some(input),
            input = inputs.recv() => match input {
                Some(input) => Some(input),
                None => return,
            },
            () = tokio::time::sleep_until(due.unwrap_or_else(Instant::now)), if due.is_some() => None,
        };
        let Some(shared) = shared.upgrade() else { return };
        let owned = |session: &str| shared.is_root(session);
        let now = Instant::now();
        let out = match input {
            None => routes.tick(&owned, now),
            Some(Routing::Live(event)) => {
                shared.note_ask(&event);
                // Approvals: every settlement is noted wherever it goes, and a subagent's session
                // on the server without project config gets the project's instructions.
                shared.settlements.record(&event);
                shared.subagent_instructions(&event);
                routes.route(event, &owned, now)
            }
            Some(Routing::Answer(session, attempt, result)) => {
                let result = result.map_err(|error| {
                    tracing::debug!(%session, %error, "could not look a session up; will ask again");
                });
                routes.answer(&session, attempt, result, &owned, now)
            }
            Some(Routing::Claim(child, root)) => routes.claim(&child, &root.0, &owned, now),
            Some(Routing::Up) => {
                shared.tell_all(|| Input::Connected).await;
                continue;
            }
            Some(Routing::Down) => {
                shared.tell_all(|| Input::Lost).await;
                continue;
            }
            Some(Routing::ServerDown(message, at)) => {
                shared
                    .tell_all(|| Input::ServerDown {
                        message: message.clone(),
                        at,
                    })
                    .await;
                continue;
            }
            Some(Routing::ServerUp(server)) => {
                shared.tell_all(|| Input::ServerUp { server }).await;
                continue;
            }
        };
        for out in out {
            match out {
                Out::Deliver(session, event) => shared.tell(&session, Input::Live(event)).await,
                // A shell's exit names only the shell: each task checks whether it's theirs.
                Out::Broadcast(event) => shared.tell_all(|| Input::Live(event.clone())).await,
                Out::Lookup(session, attempt) => {
                    let (call, own) = (shared.api().session_parent(session.clone()), own.clone());
                    tokio::spawn(async move {
                        let result = call.await;
                        let _ = own.send(Routing::Answer(session, attempt, result));
                    });
                }
            }
        }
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
    /// The user asked to stop it.
    stop: bool,
    /// Messages it wrote or took, by id: an ask belongs to it only if its source is one of them.
    messages: BTreeSet<String>,
    /// The Stop went on past waiting for steers' answers: withdrawals or the interrupt are out.
    interrupting: bool,
    /// Its server died: what was said, and until when the next server may take to say how it
    /// ended.
    orphaned: Option<(String, Instant)>,
    // Transcript
    /// Which period this is, for answers that must be about it: its run can change when it is
    /// claimed.
    serial: u64,
    /// Readers of its running shells, by shell; stopped when the shell exits, the period ends or
    /// the server is replaced, and whenever the period is dropped, for any reason.
    shells: HashMap<String, Reader>,
    // S4
    /// A period a read found over already, told from the session's history: no work that keeps
    /// OpenCode busy now ([`BackendEventKind::RunRecovered`]).
    recovered: bool,
}

/// A shell reader, stopped when dropped.
struct Reader(tokio::task::AbortHandle);

impl Drop for Reader {
    fn drop(&mut self) {
        self.0.abort();
    }
}

enum PromptPhase {
    /// Waiting to go out: for a live stream, an idle session, no interrupt or read-back pending.
    /// Approvals: and for the session to be made ready, under way while `preparing` and done once
    /// `prepared`; the deadline waits for that, and a Stop meanwhile still withdraws the prompt.
    Waiting {
        until: Instant,
        preparing: bool,
        prepared: bool,
    },
    Dispatching,
    /// OpenCode admitted it; the period that takes it is the user's run.
    Admitted,
}

#[derive(PartialEq, Eq)]
enum Discard {
    None,
    /// The admission answer was lost. The server may never have received the message.
    Requested,
    /// We found the message pending and asked OpenCode to withdraw it.
    Withdrawing,
}

/// A user's prompt not yet taken by a period.
struct Prompt {
    run: RunId,
    /// The message id FTLL chose for it; for a command or a compaction, one of FTLL's own that
    /// OpenCode never sees.
    id: String,
    work: Work,
    /// OpenCode will name it (`session.inbox.delivered`); a command or a compaction it won't.
    named: bool,
    phase: PromptPhase,
    done: Option<oneshot::Sender<Result<()>>>,
    /// Stop was asked before its period was known.
    stop: bool,
    /// Discard withdraws a pending attempt but never interrupts one already taken.
    discard: Discard,
    /// Its server died before its period was known: what was said, and until when.
    orphaned: Option<(String, Instant)>,
    /// Admitted, and held by OpenCode with nothing to wake the session for it: sent again under
    /// its id, which wakes it.
    resend: bool,
    /// What a read can say of it: one begun at or after read number `n` shows whether OpenCode
    /// has it. `None` while a steer handed on is still being admitted.
    settled_by: Option<u64>,
    /// A steer a failed period handed on: that failure, the run's end if the prompt is withdrawn
    /// before any period takes it (nothing carried the run on).
    failed: Option<RunOutcome>,
}

impl Prompt {
    /// The daemon was told OpenCode has it (its send was answered, or it was steered into a period
    /// that ended before taking it), so it shows as sent: if it is never taken, it is told so.
    fn told(&self) -> bool {
        self.named && self.done.is_none()
    }

    fn withdrawing(&self) -> bool {
        self.stop || self.discard != Discard::None
    }

    /// How its run ends when it is withdrawn before any period took it.
    fn withdrawn_end(&mut self) -> RunOutcome {
        self.failed.take().unwrap_or_else(|| RunOutcome::Interrupted {
            reason: if self.discard != Discard::None && !self.stop {
                "discarded before the agent took the message"
            } else {
                "stopped before the agent took the message"
            }
            .into(),
        })
    }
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
    retry: Retry,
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
    /// Live events wait for a read-back, in [`Shared::held`] under [`Session::held_key`]: one
    /// budget with every other place events are held (Recovery). Past it some are dropped, and
    /// the read-back is owed again: never handled out of order.
    held: bool,
    /// Approvals: where the held events stood when the latest read-back went out. What those
    /// before it asked, its read of the session's requests covers: an ask among them it doesn't
    /// list is gone.
    held_mark: u64,
    /// Interrupt requests out.
    interrupts: u32,
    /// Approvals: Stops stopping subagents. No prompt goes out until they are done, so a Stop
    /// never reaches work started after it.
    sweeps: u32,
    /// Busy periods opened so far, numbering each.
    periods: u64,
    /// Subagent sessions this task saw start, with the number of the latest period then.
    births: HashMap<String, u64>,
    /// The card each subagent's waiting request was first shown under, by request. Its child may
    /// serve a later call by the time it is answered: it stays under the call that asked.
    request_cards: HashMap<String, String>,
    quarantine: Quarantine,
    /// Our prompts whose runs ended before OpenCode said they would never run: withdrawn when a
    /// read finds them pending, so nothing is left to run unseen.
    stale: Vec<String>,
    idle_since: Instant,
    evict_after: Duration,
    // Transcript
    /// Periods opened so far, for [`Period::serial`].
    serials: u64,
    /// The run each recent subagent card was reported in, for its child's work once its period is
    /// over.
    cards: HashMap<String, RunId>,
    cards_order: std::collections::VecDeque<String>,
    /// Child sessions being read back, by child.
    children: HashMap<String, ChildRead>,
    budget: Budget,
    /// The notice at the top of the thread while children are read back, and how many there were.
    recovering: Option<String>,
    /// Held while a subagent of this session runs, has a card open or asks: its later work,
    /// answers and end still need this task (see [`Shared::oblige`]).
    subagents_held: Option<Obligation>,
    notices: u64,
    // Recovery
    /// Whether [`Shared::set_holding`] was last told this task has work a restart would cut.
    holding: bool,
    /// Interrupts OpenCode refused in a row: the read after the next waits longer.
    refused: u32,
    /// Children whose events a server's death dropped while they were held: read back once the
    /// next server is up, as nothing else may read them again.
    reread: BTreeSet<String>,
    /// When the last server was found dead, on its clock, until the next server's read lands: a
    /// message stored after it is a later period's, on the next server, where one may start
    /// before that read.
    died_at: Option<f64>,
    /// Composer: replayed prompts OpenCode admitted, by run and id, to find where they went, with
    /// the number of the last read begun before: only a later one can tell.
    replays: Vec<(RunId, String, u64)>,
    /// Composer: prompts steered into the period going and not yet taken, oldest first.
    steers: Vec<Steer>,
    /// Withdrawals out that a Stop waits on before it interrupts.
    withdrawing: BTreeSet<String>,
    // S4
    /// The mark last told the daemon ([`BackendEventKind::Checkpoint`]).
    told: Option<String>,
    /// A read-back is being applied: its mark is told once, at its end.
    applying: bool,
    /// Replayed prompts a period took after an earlier replayed prompt it took: that one's run
    /// has the period's work.
    steered_in: HashSet<String>,
    /// When servers this session ran on died, on their clocks, newest last: a period one killed
    /// ends there, and what is stored after is a later period's (S4).
    deaths: Vec<f64>,
    /// Withdrawals out with no answer yet, by prompt id (S4).
    withdrawals_out: BTreeSet<String>,
}

/// One child session being read back.
struct ChildRead {
    /// The cards that claim it, oldest first.
    cards: Vec<Claim>,
    /// When the period started: only its work since then is read back.
    since: Option<f64>,
    /// Bumped when its cards change or live work for it arrives: a read answers only for the
    /// revision it was asked for.
    revision: u64,
    /// The revision being read, while a read is out.
    asked: Option<u64>,
    attempt: u32,
    retry_at: Option<Instant>,
    /// Read while it ran: what was still being written came back as it stood, so it is read
    /// again once it ends (or after a gap, which may have hidden its end).
    after_end: bool,
    /// Where the mapper's cards stood when the read out now was asked.
    clock: u64,
}

impl ChildRead {
    /// Adds a card that names the child, live or read back; a read out now no longer covers it.
    fn claim(&mut self, claim: Claim) {
        if !self.cards.contains(&claim) {
            self.cards.push(claim);
            self.revision += 1;
        }
    }
}

/// How many children one read-back has read, and left out past [`MAX_RECOVERED_CHILDREN`].
#[derive(Default, Clone, Copy)]
struct Budget {
    restored: usize,
    skipped: usize,
}

/// A prompt steered into a period, not yet taken. If the period ends first, OpenCode starts one
/// of its own for it, and the run goes on there.
struct Steer {
    id: String,
    work: Work,
    /// The send returned during or after read `n`. A later read can settle it.
    answered: Option<u64>,
    /// A Stop asked OpenCode to withdraw it.
    withdrawing: bool,
    /// Withdrawn because nothing would run it: no period, the session idle, and the run it was
    /// for ended. It never reached the agent, though no one stopped it.
    stranded: bool,
}

fn new_run() -> RunId {
    RunId(format!("run_{}", uuid::Uuid::new_v4().simple()))
}

fn kind_of(event: &Value) -> &str {
    event.get("type").and_then(Value::as_str).unwrap_or_default()
}

impl Session {
    fn new(shared: &Arc<Shared>, session: &SessionId, mark: Mark, inbox: mpsc::WeakSender<Input>) -> Self {
        let mut mapper = Mapper::for_root(&session.0, shared.held.clone());
        for claim in &mark.children {
            mapper.restore_claim(&session.0, claim);
        }
        for child in mapper.take_adopted() {
            shared.claim(child, session);
        }
        Session {
            id: session.clone(),
            shared: Arc::downgrade(shared),
            inbox,
            sink: shared.sink.clone(),
            mapper,
            coalescer: Coalescer::default(),
            connected: *shared.connected.borrow(),
            server: *shared.servers.borrow(),
            period: None,
            prompt: None,
            losses: 0,
            owed: None,
            fetches: 0,
            held: false,
            held_mark: 0,
            stale: Vec::new(),
            interrupts: 0,
            sweeps: 0,
            periods: 0,
            births: HashMap::new(),
            request_cards: HashMap::new(),
            quarantine: Quarantine::Clear,
            idle_since: Instant::now(),
            evict_after: shared.options.evict_after,
            serials: 0,
            cards: HashMap::new(),
            cards_order: std::collections::VecDeque::new(),
            children: HashMap::new(),
            budget: Budget::default(),
            recovering: None,
            subagents_held: None,
            notices: 0,
            holding: false,
            refused: 0,
            reread: BTreeSet::new(),
            replays: Vec::new(),
            steers: Vec::new(),
            withdrawing: BTreeSet::new(),
            told: mark.encode(),
            died_at: mark.died_at,
            applying: false,
            steered_in: HashSet::new(),
            deaths: mark.died_at.into_iter().collect(),
            withdrawals_out: BTreeSet::new(),
            mark,
        }
    }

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
            self.oblige_for_subagents();
            if self.busy() {
                self.idle_since = Instant::now();
            }
            self.report_holding();
        }
    }

    /// Recovery: tells [`Shared`] whether this session has work on the server a restart would
    /// cut, when that changed.
    fn report_holding(&mut self) {
        let prompt_out = self
            .prompt
            .as_ref()
            .is_some_and(|prompt| !matches!(prompt.phase, PromptPhase::Waiting { .. }));
        let holding = self.period.is_some()
            || prompt_out
            || self.interrupts > 0
            || self.sweeps > 0
            || self.mapper.has_live_children()
            || self.mapper.requests_ref().obligations();
        if holding != self.holding {
            self.holding = holding;
            if let Some(shared) = self.shared.upgrade() {
                shared.set_holding(&self.id, holding);
            }
        }
    }

    // --- output -----------------------------------------------------------------------------

    fn emit_for(&mut self, run: &RunId, kind: BackendEventKind) {
        // Transcript: a card's run, for its child's work once its period is over.
        if let BackendEventKind::Item {
            key,
            body: TurnItemBody::Subagent { .. },
            ..
        } = &kind
            && self.cards.insert(key.clone(), run.clone()).is_none()
        {
            self.cards_order.push_back(key.clone());
            while self.cards_order.len() > CARDS {
                if let Some(oldest) = self.cards_order.pop_front() {
                    self.cards.remove(&oldest);
                }
            }
        }
        self.emit_loose(Some(run.clone()), kind);
    }

    /// Emits with the run it belongs to, if known; the daemon puts an item without one in the run
    /// going, or the last.
    fn emit_loose(&mut self, run: Option<RunId>, kind: BackendEventKind) {
        let event = BackendEvent {
            session: self.id.clone(),
            run,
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

    // S4
    /// Notes that a server this session ran on died at `at`.
    fn note_death(&mut self, at: f64) {
        self.deaths.push(at);
        if self.deaths.len() > DEATHS_KEPT {
            self.deaths.remove(0);
        }
    }

    /// Tells the daemon how far this session is told, if that moved: after everything emitted so
    /// far, which the daemon makes durable first. Not halfway through a read-back.
    fn checkpoint(&mut self) {
        if self.applying {
            return;
        }
        self.mark.children = self
            .mapper
            .exact_claims(|child| self.children.contains_key(child));
        self.mark.children.truncate(MAX_RECOVERED_CHILDREN);
        let Some(mark) = self.mark.encode() else {
            return;
        };
        if self.told.as_ref() == Some(&mark) {
            return;
        }
        self.told = Some(mark.clone());
        self.emit_loose(None, BackendEventKind::Checkpoint { mark });
    }

    /// Hands what a period did to its run, or holds it while the period is undecided.
    fn hand_to_period(&mut self, kind: BackendEventKind) {
        // The root's own ask, not a subagent's: a child's ask says nothing of this period.
        let ask = matches!(
            &kind,
            BackendEventKind::Item {
                key,
                body: TurnItemBody::ApprovalRequest { decision: None, .. },
                ..
            } if !key.contains('/')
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

    /// A notice at the top of the thread: in the period going (held with its work while it is
    /// undecided), or else the last run.
    fn emit_notice(&mut self, kind: BackendEventKind) {
        if self.period.is_some() {
            self.hand_to_period(kind);
        } else {
            self.emit_loose(None, kind);
        }
    }

    fn take_items(&mut self, items: Vec<BackendEventKind>) {
        // Later live updates for the items build on what was read back, children included.
        let recovered = Recovered {
            items,
            outcome: None,
            unsettled: false,
        };
        let replayed = self.mapper.recovered(&self.id, &recovered);
        for kind in recovered.items {
            self.hand_to_period(kind);
        }
        for event in replayed {
            self.emit_child(event.kind);
        }
        self.after_map();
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
            Input::Send { run, work, done } => self.send(run, work, done),
            Input::Joined {
                server,
                run,
                id,
                replay,
                result,
                done,
            } => self.joined(server, run, id, replay, result, done),
            Input::Stop { run, done } => {
                // Approvals: the subagents go too when the Stop reaches the thread's work: the
                // period or prompt it names, or, with nothing of the thread's own going, subagents
                // its last run left working or waiting on the user. A Stop for another run leaves
                // them alone.
                // A prompt sent and not yet taken counts whatever period is open: one a read-back
                // found busy may be its own, still undecided under another run.
                let reaches = match (&self.period, &self.prompt) {
                    (_, Some(prompt)) if prompt.run == run => true,
                    (Some(period), _) => period.run == run || period.joined.as_ref() == Some(&run),
                    (None, Some(_)) => false,
                    (None, None) => self.mapper.requests().watching(),
                };
                self.stop(&run);
                match self.api().filter(|_| reaches) {
                    Some(api) => {
                        // Owned here: prompts wait for it, and it stops only subagents of the
                        // periods up to now.
                        let upto = self.periods;
                        if self.spawn(api.subagents(self.id.clone()), move |result| Input::Listed {
                            result,
                            done,
                            upto,
                        }) {
                            self.sweeps += 1;
                        }
                    }
                    None => {
                        let _ = done.send(Ok(()));
                    }
                }
            }
            Input::Listed { result, done, upto } => match (result, self.api()) {
                (Ok(children), Some(api)) => {
                    let children: Vec<SessionId> = children
                        .into_iter()
                        .filter(|child| self.births.get(&child.0).is_none_or(|born| *born <= upto))
                        .collect();
                    if !self.spawn(api.interrupt_children(children), move |result| Input::Swept {
                        result,
                        done,
                    }) {
                        self.sweeps = self.sweeps.saturating_sub(1);
                    }
                }
                (result, _) => {
                    self.sweeps = self.sweeps.saturating_sub(1);
                    let _ = done.send(result.map(drop));
                }
            },
            Input::Swept { result, done } => {
                self.sweeps = self.sweeps.saturating_sub(1);
                let _ = done.send(result);
            }
            Input::Withdraw { id, done } => {
                // An unconfirmed send can still be this session's prompt.
                // Don't wake its inbox while also trying to withdraw it.
                if let Some(prompt) = self.prompt.as_mut().filter(|prompt| prompt.id == id) {
                    if prompt.discard == Discard::None {
                        prompt.discard = Discard::Requested;
                    }
                } else if !self.stale.contains(&id) {
                    self.stale.push(id);
                }
                self.owe();
                let _ = done.send(Ok(()));
            }
            Input::Live(event) => self.live(event),
            Input::Connected => {
                self.connected = true;
                // Transcript: a gap may have hidden the end of a child read while it ran.
                let due: Vec<String> = self
                    .children
                    .iter()
                    .filter(|(_, read)| read.after_end && read.asked.is_none())
                    .map(|(child, _)| child.clone())
                    .collect();
                for child in due {
                    self.fetch_child(&child);
                }
            }
            Input::Lost => self.lost(),
            Input::ServerDown { message, at } => self.server_down(&message, at),
            Input::ServerUp { server } => {
                // The old server's shells are gone, and their cursors mean nothing to the new one.
                self.server = server;
                if let Some(period) = self.period.as_mut() {
                    period.shells.clear();
                }
                // Whatever was sent to the old server can't land on this one.
                if self.quarantine == Quarantine::Unanswered {
                    self.quarantine = Quarantine::Clear;
                }
                // Recovery: children whose held events the old server's death dropped.
                let claims: Vec<Claim> = std::mem::take(&mut self.reread)
                    .into_iter()
                    .filter_map(|child| {
                        let card = self.mapper.card_of(&child)?;
                        Some(Claim { child, card })
                    })
                    .collect();
                if !claims.is_empty() {
                    self.recover_children(claims, None);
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
            Input::ShellOutput {
                period,
                server,
                shell,
                text,
            } => self.shell_output(period, server, &shell, &text),
            Input::ChildRecovered {
                child,
                revision,
                server,
                result,
            } => self.child_recovered(child, revision, server, result),
            Input::Prepared { prompt, result } => self.prepared(&prompt, result),
            Input::Verified { key, server, result } if server == self.server => match result {
                // Held until OpenCode said: it waits, so it shows, in no run.
                Ok(true) => {
                    for event in self.mapper.requests().reveal(&key) {
                        self.request_event(event.kind);
                    }
                }
                Ok(false) => {
                    for event in self.mapper.requests().expire(&key) {
                        self.request_event(event.kind);
                    }
                }
                // Recovery: unknown, and nothing else would end its card. A read-back reads every
                // pending request and closes a shown card that isn't one; it is owed (and retried
                // with backoff) until it lands.
                Err(error) => {
                    tracing::debug!(session = %self.id, %key, %error, "could not check a request; reading the session");
                    self.owe();
                }
            },
            Input::Verified { .. } => {}
            Input::Asker { request, reply } => {
                let _ = reply.send(self.mapper.requests().asker(&request));
            }
        }
    }

    fn busy(&self) -> bool {
        // Approvals: a request waiting on the user (an open card) or a subagent working needs
        // what this task knows.
        self.working() || self.mapper.requests_ref().obligations()
    }

    /// Busy with work of its own, rather than only keeping track of requests and subagents.
    fn working(&self) -> bool {
        self.period.is_some()
            || self.prompt.is_some()
            || self.owed.is_some()
            || self.interrupts > 0
            || self.sweeps > 0
            || self.quarantine != Quarantine::Clear
            || self.held
            || !self.coalescer.is_empty()
            || !self.children.is_empty()
            || self.mapper.next_deadline().is_some()
            || !self.steers.is_empty()
            || !self.withdrawing.is_empty()
            || !self.withdrawals_out.is_empty()
    }

    /// Keeps this task while a subagent of it may still work or ask, after its parent went idle.
    fn oblige_for_subagents(&mut self) {
        let live = self.mapper.has_live_children();
        if live && self.subagents_held.is_none() {
            self.subagents_held = self.shared.upgrade().map(|shared| shared.oblige(&self.id));
        } else if !live {
            self.subagents_held = None;
        }
    }

    // --- prompts ----------------------------------------------------------------------------

    fn send(&mut self, run: RunId, work: Work, done: oneshot::Sender<Result<()>>) {
        // Sent again: a withdrawal still pending for its id is for an earlier attempt, not this.
        if let Some(id) = work.id() {
            self.stale.retain(|stale| *stale != id);
        }
        if work.steers() {
            // A steer only joins a period FTLL shows open. With none, the run the daemon meant it
            // for is ending: it goes back to the daemon's queue, and goes as a start after.
            // Nor one a Stop is ending, or one whose server died: the next server has no such period.
            // And only the run's own: one OpenCode started after it ended, not yet told, isn't.
            let joinable = self.period.as_ref().is_some_and(|period| {
                !period.stop
                    && period.orphaned.is_none()
                    && (period.run == run || period.joined.as_ref() == Some(&run))
            }) && self.prompt.is_none()
                && self.connected
                && self.interrupts == 0
                && self.quarantine == Quarantine::Clear;
            if joinable {
                self.join(work, done);
            } else {
                self.turned_away(&work);
                let _ = done.send(Err(BackendError::Busy));
            }
            return;
        }
        if self.period.is_some() || self.prompt.is_some() {
            // OpenCode would steer it into the work going; FTLL starts runs only when idle.
            self.turned_away(&work);
            let _ = done.send(Err(BackendError::Busy));
            return;
        }
        let named = work.id().is_some();
        let id = work
            .id()
            .unwrap_or_else(|| format!("cmd_{}", uuid::Uuid::new_v4().simple()));
        let until = Instant::now()
            + self
                .shared
                .upgrade()
                .map_or(Duration::ZERO, |shared| shared.wait_limit());
        // Approvals: a session on the server without project config is made ready first.
        let prepared = !self
            .shared
            .upgrade()
            .is_some_and(|shared| shared.instructions.enabled());
        self.prompt = Some(Prompt {
            run,
            id,
            work,
            named,
            phase: PromptPhase::Waiting {
                until,
                preparing: false,
                prepared,
            },
            done: Some(done),
            stop: false,
            orphaned: None,
            discard: Discard::None,
            resend: false,
            settled_by: Some(0),
            failed: None,
        });
        if self.mark.cursor.is_none() {
            // Nothing seen here yet: a read first, so what is stored already is known as history.
            self.owe();
        }
    }

    /// A replay goes back to the daemon's queue: an earlier attempt may wait in OpenCode's inbox,
    /// where any wake-up would run it behind the queue's back. Withdrawn once a read finds it.
    fn turned_away(&mut self, work: &Work) {
        if work.replay()
            && let Some(id) = work.id()
        {
            self.stale.push(id);
            self.owe();
        }
    }

    fn may_dispatch(&self) -> bool {
        self.connected
            && self.period.is_none()
            && self.owed.is_none()
            // A replay stopped before dispatch can still be in the old server's durable
            // inbox. A new prompt would wake both if it beat the withdrawal there.
            && self.withdrawals_out.is_empty()
            && !self.held
            && self.interrupts == 0
            && self.sweeps == 0
            && self.quarantine == Quarantine::Clear
    }

    fn dispatch(&mut self) {
        let waiting = self.prompt.as_ref().is_some_and(|prompt| {
            matches!(prompt.phase, PromptPhase::Waiting { .. })
                || (prompt.resend && !prompt.withdrawing() && matches!(prompt.phase, PromptPhase::Admitted))
        });
        if !waiting || !self.may_dispatch() {
            return;
        }
        let Some(api) = self.api() else { return };
        let server = self.server;
        let (shared, session, inbox) = (self.shared.upgrade(), self.id.clone(), self.inbox.clone());
        let Some(prompt) = self.prompt.as_mut() else {
            return;
        };
        if let PromptPhase::Waiting {
            preparing,
            prepared: false,
            ..
        } = &mut prompt.phase
        {
            // Approvals: the prompt goes out once the session holds the project's instructions.
            if !std::mem::replace(preparing, true)
                && let (Some(shared), Some(inbox)) = (shared, inbox.upgrade())
            {
                let id = prompt.id.clone();
                tokio::spawn(async move {
                    let result = crate::instructions::refresh(&shared, &session).await;
                    let _ = inbox.send(Input::Prepared { prompt: id, result }).await;
                });
            }
            return;
        }
        let id = prompt.id.clone();
        let call = prompt.work.call(api.as_ref(), self.id.clone());
        prompt.phase = PromptPhase::Dispatching;
        prompt.resend = false;
        self.spawn(call, move |result| Input::Dispatched {
            server,
            prompt: id,
            result,
        });
    }

    /// Approvals: the session is ready for prompt `id`, or couldn't be made so, when the prompt
    /// never goes out and the caller is told why. A prompt a Stop withdrew meanwhile is gone.
    fn prepared(&mut self, id: &str, result: Result<()>) {
        let Some(prompt) = self.prompt.as_mut().filter(|prompt| prompt.id == id) else {
            return;
        };
        let PromptPhase::Waiting {
            preparing, prepared, ..
        } = &mut prompt.phase
        else {
            return;
        };
        *preparing = false;
        match result {
            Ok(()) => *prepared = true,
            Err(error) => {
                if let Some(done) = self.prompt.take().and_then(|prompt| prompt.done) {
                    let _ = done.send(Err(error));
                }
            }
        }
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
                // Sent before, perhaps taken then: a read finds where it went.
                if prompt.work.replay() {
                    let (run, id) = (prompt.run.clone(), prompt.id.clone());
                    self.replays.push((run, id, self.fetches));
                    self.owe();
                }
                // No id to be named by: the period open (or the next) is its run.
                let unnamed = self.prompt.as_ref().is_some_and(|prompt| !prompt.named);
                let undecided = self
                    .period
                    .as_ref()
                    .is_some_and(|period| matches!(period.owner, Owner::Undecided(_)));
                if unnamed && undecided {
                    self.claim();
                    return;
                }
                let Some(prompt) = self.prompt.as_mut() else {
                    return;
                };
                // Stopped while on its way: withdrawn now that OpenCode has it.
                if prompt.withdrawing() {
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
                if prompt.work.replay() {
                    self.replays
                        .push((prompt.run.clone(), prompt.id.clone(), self.fetches));
                    prompt.settled_by = Some(self.fetches + 1);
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
        if prompt.told() {
            self.not_taken(prompt.id.clone(), false, LOST);
        }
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
                    parent: None,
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
                // A replay may already have run before the restart. Never send
                // it again after Stop. Have the usual read-back find the original
                // outcome or withdraw it if it is still in the inbox.
                if let Some(prompt) = self.prompt.as_mut().filter(|p| p.work.replay()) {
                    // Release the sender's queue lock now. A read that was
                    // already out when Stop arrived cannot settle this replay.
                    if let Some(done) = prompt.done.take() {
                        let _ = done.send(Err(BackendError::Cancelled));
                    }
                    prompt.stop = true;
                    prompt.phase = PromptPhase::Admitted;
                    prompt.settled_by = Some(self.fetches + 1);
                    prompt.orphaned = Some((IN_DOUBT.into(), Instant::now() + ORPHAN_LIMIT));
                    self.replays
                        .push((prompt.run.clone(), prompt.id.clone(), self.fetches));
                    self.owe();
                    return;
                }
                // An original prompt still waiting has never been sent.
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
            // Steers its ended period handed on with it (the first goes on as this prompt): with no
            // period open they are all this run's, and the Stop takes them back too.
            if self.period.is_none() {
                let ids: Vec<String> = self
                    .steers
                    .iter_mut()
                    .filter(|steer| !steer.withdrawing && steer.answered.is_some())
                    .map(|steer| {
                        steer.withdrawing = true;
                        steer.id.clone()
                    })
                    .collect();
                for id in ids {
                    self.withdraw_id(id);
                }
            }
            return;
        }
        let current = self
            .period
            .as_ref()
            .is_some_and(|period| period.run == *named || period.joined.as_ref() == Some(named));
        if current && let Some(period) = self.period.as_mut() {
            period.stop = true;
            self.stop_period();
        }
        // Any other run has ended: nothing to stop.
    }

    /// A Stop can withdraw the first steer handed on by an ended period
    /// while the next period takes another. Keep the run until we know
    /// whether any of its remaining steers carried it on.
    fn prompt_withdrawn(&mut self) {
        let Some(mut prompt) = self.prompt.take() else {
            return;
        };
        if prompt.told() && prompt.discard == Discard::None {
            self.not_taken(prompt.id.clone(), true, WITHDRAWN);
        }
        if let Some(done) = prompt.done.take() {
            let _ = done.send(Err(BackendError::Cancelled));
        }
        if prompt.work.steers() && !self.steers.is_empty() {
            let next = self.steers.remove(0);
            prompt.id = next.id;
            prompt.work = next.work;
            prompt.settled_by = next.answered.map(|n| n + 1);
            self.prompt = Some(prompt);
            return;
        }
        let outcome = prompt.withdrawn_end();
        self.emit_for(&prompt.run, BackendEventKind::RunFinished { outcome });
        self.decide_backend();
    }

    /// Asks OpenCode to withdraw our prompt if it hasn't taken it yet.
    fn withdraw(&mut self) {
        let Some(prompt) = self.prompt.as_mut() else {
            return;
        };
        if prompt.discard == Discard::Requested {
            prompt.discard = Discard::Withdrawing;
        }
        let id = prompt.id.clone();
        self.withdraw_id(id);
    }

    fn withdraw_id(&mut self, id: String) {
        let Some(api) = self.api() else { return };
        // A read can still see the prompt while its withdrawal is in flight. Keep
        // one request per id so an earlier answer can't release a later send.
        if !self.withdrawals_out.insert(id.clone()) {
            return;
        }
        let call = api.cancel_prompt(self.id.clone(), id.clone());
        self.spawn(call, move |result| Input::Withdrawn { id, result });
    }

    /// OpenCode answered a withdrawal. Its events say whether the prompt was withdrawn or already
    /// taken; with no answer, nothing is known, so the session is read and the withdrawal tried
    /// again while the prompt is still pending. Never followed by an interrupt: that would resume
    /// a prompt still pending into a period of its own. A Stop that withdrew steers first
    /// interrupts once every withdrawal is answered.
    fn withdrawn(&mut self, id: &str, result: Result<()>) {
        let for_stop = self.withdrawing.remove(id);
        self.withdrawals_out.remove(id);
        if let Err(error) = result {
            tracing::warn!(session = %self.id, %error, "a withdrawal got no answer; reading the session");
            let ours = self
                .prompt
                .as_ref()
                .is_some_and(|prompt| prompt.id == id && prompt.withdrawing());
            // S4: any steer being withdrawn, the user's Stop's too: a read tries it again.
            let stale = self.stale.iter().any(|stale| stale == id)
                || self
                    .steers
                    .iter()
                    .any(|steer| steer.id == id && steer.withdrawing);
            if ours || stale || for_stop {
                self.owe();
            }
        }
        if for_stop && self.withdrawing.is_empty() && self.period.as_ref().is_some_and(|period| period.stop) {
            self.ask_interrupt();
        }
    }

    /// Stops the period going. Prompts steered into it and not taken are withdrawn first:
    /// interrupted with them pending, OpenCode would resume them into a period of its own. A
    /// steer whose answer hasn't come yet is waited for. A period whose server died is over,
    /// however the next server's read says it ended: an interrupt to that server would only wake
    /// what its inbox still holds.
    fn stop_period(&mut self) {
        if self
            .period
            .as_ref()
            .is_some_and(|period| period.orphaned.is_some())
        {
            return;
        }
        if self.steers.iter().any(|steer| steer.answered.is_none()) {
            return;
        }
        if let Some(period) = self.period.as_mut() {
            period.interrupting = true;
        }
        let mut ids = Vec::new();
        for steer in self.steers.iter_mut().filter(|steer| !steer.withdrawing) {
            steer.withdrawing = true;
            ids.push(steer.id.clone());
        }
        if ids.is_empty() {
            if self.withdrawing.is_empty() {
                self.ask_interrupt();
            }
            return;
        }
        for id in ids {
            self.withdrawing.insert(id.clone());
            self.withdraw_id(id);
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
        if result.is_ok() {
            self.refused = 0;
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
            Err(BackendError::InDoubt) => {
                // Received or not, it may still land on whatever runs next, and a read can't show
                // otherwise (OpenCode picks the execution to stop when it acts on it). No prompt
                // goes out until this server is gone; FTLL retires one it runs once nothing else
                // depends on it.
                tracing::warn!(session = %self.id, "an interrupt's answer was lost; holding prompts until its server is replaced");
                self.quarantine = Quarantine::Unanswered;
                if let Some(shared) = self.shared.upgrade() {
                    shared.want_retirement();
                }
            }
            Err(error) => {
                // Settled: it never reached OpenCode, or OpenCode answered it. What it stopped, if
                // anything, a read shows; a Stop still wanted on a busy session goes again then.
                tracing::warn!(session = %self.id, %error, "an interrupt failed; reading the session");
                self.quarantine = Quarantine::Unknown;
                self.owe();
                // Not at once: a server refusing every interrupt would be asked in a loop.
                let wait = RECOVERY_RETRY.ceiling(self.refused);
                self.refused = self.refused.saturating_add(1);
                if let Some(owed) = self.owed.as_mut()
                    && matches!(owed.state, Recovery::Pending)
                {
                    owed.state = Recovery::RetryAt(Instant::now() + wait);
                }
            }
        }
    }

    // --- live events ------------------------------------------------------------------------

    fn live(&mut self, event: Value) {
        if self.owed.is_some() || self.held {
            if let Some(shared) = self.shared.upgrade() {
                shared.held.push(&self.held_key(), event);
                self.held = true;
            }
            return;
        }
        self.attribute(&event, false);
    }

    /// Where this session's live events wait for its read-back.
    fn held_key(&self) -> String {
        format!("{}/held", self.id)
    }

    /// Hands a live event to the period it belongs to. `replayed` events were held during a
    /// read-back, which covers what came before it.
    fn attribute(&mut self, event: &Value, replayed: bool) {
        if self.is_side_channel(event) {
            // Transcript: a child being read back has its live events held until the read lands,
            // as the root's are during its own read-back, so nothing older overwrites them.
            let owner = event
                .pointer("/data/sessionID")
                .or_else(|| event.pointer("/data/info/metadata/sessionID"))
                .and_then(Value::as_str);
            if let Some(child) = owner
                && self.children.get(child).is_some_and(|read| !read.after_end)
                && let Some(shared) = self.shared.upgrade()
            {
                // With the card it belongs to now: a later call may reuse the child meanwhile.
                let card = self.mapper.card_of(child);
                let held = serde_json::json!({ "event": event, "card": card });
                shared.held.push(&self.child_key(child), held);
                return;
            }
            self.side_event(event, None);
            return;
        }
        self.attribute_own(event, replayed);
        self.after_map();
    }

    /// A child's (or a shell's) event, mapped with its child bound to `card` if given (as it was
    /// when a held event arrived). Its sequence numbers are its own session's: the root's floor
    /// stays where it is.
    fn side_event(&mut self, event: &Value, card: Option<&str>) {
        let seq = event.pointer("/durable/seq").and_then(Value::as_u64);
        if let (Some(child), Some(seq)) = (event.pointer("/data/sessionID").and_then(Value::as_str), seq)
            && self.mapper.child_covers(child, seq)
        {
            // Already shown by a read-back of the child: mapped now, it would land under
            // whichever call names the child now, not the one whose work it was.
            return;
        }
        match event.pointer("/data/sessionID").and_then(Value::as_str) {
            Some(child) => {
                let child = child.to_owned();
                for mapped in self.mapper.map_as(event, &child, card) {
                    if matches!(
                        mapped.kind,
                        BackendEventKind::RunFinished { .. } | BackendEventKind::RunStarted
                    ) {
                        continue;
                    }
                    self.emit_child(mapped.kind);
                }
            }
            None => self.child_event(event),
        }
        self.after_map();
        // A child read while it ran ended: read it again, as it stands now.
        let kind = event.get("type").and_then(Value::as_str).unwrap_or_default();
        if kind.starts_with("session.execution.")
            && kind != "session.execution.started"
            && let Some(child) = event.pointer("/data/sessionID").and_then(Value::as_str)
            && let Some(read) = self.children.get_mut(child).filter(|read| read.after_end)
        {
            if read.asked.is_some() {
                // A read out now may be from before this end: asked again once it lands.
                read.revision += 1;
            } else {
                let child = child.to_owned();
                self.fetch_child(&child);
            }
        }
    }

    /// Hands a live event of the root session itself to its period.
    fn attribute_own(&mut self, event: &Value, replayed: bool) {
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
        if kind == "session.created"
            && data.get("parentID").is_some()
            && let Some(child) = data.get("sessionID").and_then(Value::as_str)
            && child != self.id.0
        {
            // Approvals: which periods a later Stop's subagent sweep reaches.
            if self.births.len() >= BIRTHS_KEPT {
                let recent = self.periods.saturating_sub(16);
                self.births.retain(|_, born| *born >= recent);
            }
            self.births.entry(child.to_owned()).or_insert(self.periods);
        }
        let inbox = data.get("inboxID").and_then(Value::as_str);
        if matches!(kind, "session.inbox.delivered" | "session.inbox.cancelled")
            && let Some(at) = self
                .steers
                .iter()
                .position(|steer| inbox == Some(steer.id.as_str()))
        {
            let steer = self.steers.remove(at);
            if kind == "session.inbox.cancelled" {
                let error = if steer.stranded { LOST } else { WITHDRAWN };
                self.not_taken(steer.id, true, error);
            } else {
                self.replays.retain(|(_, id, _)| *id != steer.id);
            }
        }
        match kind {
            "session.execution.started" => self.open_period(),
            "session.inbox.cancelled" => {
                let cancelled = data.get("inboxID").and_then(Value::as_str);
                let ours = self
                    .prompt
                    .as_ref()
                    .is_some_and(|prompt| cancelled == Some(prompt.id.as_str()));
                if ours {
                    self.prompt_withdrawn();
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
                    self.mapper.requests().period_message(id);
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
                // Approvals.
                kind if is_request(&kind) => self.request_event(kind),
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
                    self.hand_to_card_or_period(kind);
                }
            }
        }
        // What the period writes is its own: an ask about it belongs to it.
        if let (Some(period), Some(message)) = (
            self.period.as_mut(),
            data.get("assistantMessageID").and_then(Value::as_str),
        ) {
            period.messages.insert(message.to_owned());
            self.mapper.requests().period_message(message);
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

    // --- requests (approvals) ---------------------------------------------------------------

    /// Reports a request item: in the period going if that period's own work asked it, else as a
    /// card of its own, in no run (made on its own, or a subagent's, whose work may outlive the
    /// period). A request shown in no run may be late news of one a read-back already saw gone,
    /// which can't be told apart on arrival: OpenCode is asked about it, and it expires if gone.
    fn request_event(&mut self, mut kind: BackendEventKind) {
        let BackendEventKind::Item {
            key, parent, status, ..
        } = &mut kind
        else {
            return;
        };
        let identity = crate::requests::identity(key).to_owned();
        let running = *status == ItemStatus::Running;
        // A subagent's: shown with its other work, under its card (Transcript).
        if let Some((child, _)) = key.split_once('/') {
            if parent.is_none() {
                *parent = match self.request_cards.get(&identity) {
                    Some(card) => Some(card.clone()),
                    None => self.mapper.card_of(child),
                };
            }
            if running {
                if let Some(card) = parent.as_ref() {
                    self.request_cards
                        .entry(identity.clone())
                        .or_insert_with(|| card.clone());
                }
            } else {
                self.request_cards.remove(&identity);
            }
            if running && self.mapper.requests_ref().unsure(&identity) {
                self.verify(&identity);
            }
            self.emit_child(kind);
            return;
        }
        if self.period.is_some() && self.mapper.requests_ref().in_period(&identity) {
            self.hand_to_period(kind);
            return;
        }
        if running {
            self.verify(&identity);
        }
        self.emit_session(kind);
    }

    /// Checks that request `key`, shown with no period open, still waits: the stream may bring an
    /// ask late, after a read-back already found its period over, and nothing else would end it.
    /// One request is read, and live events go on meanwhile.
    fn verify(&mut self, key: &str) {
        let Some((kind, id)) = key.split_once(':') else {
            return;
        };
        let kind = match kind {
            "approval" => "permission",
            "question" => "form",
            _ => return,
        };
        let id = ApprovalId(id.to_owned());
        let Some(asker) = self.mapper.requests().asker(&id) else {
            return;
        };
        let Some(api) = self.api() else { return };
        let (key, server) = (key.to_owned(), self.server);
        self.spawn(api.request_waits(asker, kind, id), move |result| {
            Input::Verified { key, server, result }
        });
    }

    /// Brings the requests shown on this session in line with what a read-back found: subagents
    /// it learned of join the tree (and, without project config, get the project's instructions),
    /// requests missed show, and ones gone expire.
    fn apply_requests(&mut self, found: RequestsFound) {
        let Some(shared) = self.shared.upgrade() else {
            return;
        };
        let RequestsFound { known, pending } = found;
        if shared.instructions.enabled()
            && let Some(directory) = shared.instructions.directory(&self.id)
        {
            for (child, _, _) in &pending.children {
                let (shared, child, directory) =
                    (shared.clone(), SessionId(child.clone()), directory.clone());
                tokio::spawn(async move {
                    if let Err(error) = crate::instructions::attach(&shared, &child, &directory).await {
                        tracing::warn!(%child, %error, "a subagent runs without the project's instructions");
                    }
                });
            }
        }
        let id = self.id.clone();
        let elsewhere = shared.settlements.since(known.settlements);
        let reconciled = elsewhere.and_then(|elsewhere| {
            self.mapper
                .requests()
                .reconcile(&id, &pending, &known, &elsewhere)
        });
        match reconciled {
            Ok(events) => {
                for event in events {
                    self.request_event(event.kind);
                }
            }
            // Too much settled while it was out to trust it: read again.
            Err(Stale) => self.owe(),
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
    // S4
    /// Opens the period of work a read found over already (it ended, or died with its server). It
    /// holds back no prompt waiting to go: nothing steers one into it. One of ours it took claims
    /// it (a replay waiting, say: OpenCode took the earlier send).
    fn open_recovered(&mut self, messages: &[Value]) {
        self.open_recovered_as(messages, None);
    }

    fn open_recovered_as(&mut self, messages: &[Value], lost: Option<&[BackendEventKind]>) {
        if self.period.is_some() {
            return;
        }
        // A prompt waiting to go that it didn't take goes back, as for any period that opens: an
        // earlier attempt of it may wait in OpenCode's inbox (see `turned_away`).
        let took = self.prompt.as_ref().is_some_and(|prompt| {
            messages
                .iter()
                .any(|m| m.get("id").and_then(Value::as_str) == Some(prompt.id.as_str()))
        });
        if let Some(items) = lost {
            let run = self
                .prompt
                .as_ref()
                .filter(|_| took)
                .map(|p| p.run.clone())
                .unwrap_or_else(new_run);
            self.lost_period(&run, messages, items);
            if !took {
                self.open_named(true, run);
                return;
            }
        } else if !took {
            self.open(true);
            return;
        }
        self.number_period();
        let run = new_run();
        let owner = if self.prompt.is_some() {
            Owner::Undecided(Vec::new())
        } else {
            self.emit_for(&run, BackendEventKind::RunRecovered);
            Owner::Backend
        };
        self.period = Some(Period {
            run,
            owner,
            joined: None,
            stop: false,
            messages: BTreeSet::new(),
            interrupting: false,
            orphaned: None,
            serial: self.next_serial(),
            shells: HashMap::new(),
            recovered: true,
        });
    }

    fn open_period(&mut self) {
        self.open(false);
    }

    /// Opens a period: one going, or (`recovered`) one a read found over already.
    fn open(&mut self, recovered: bool) {
        self.open_named(recovered, new_run());
    }

    fn open_named(&mut self, recovered: bool, run: RunId) {
        if self.period.is_some() {
            return;
        }
        // A prompt still waiting would be steered into it: refused.
        let waiting = self
            .prompt
            .as_ref()
            .is_some_and(|prompt| matches!(prompt.phase, PromptPhase::Waiting { .. }));
        if waiting && let Some(prompt) = self.prompt.take() {
            self.turned_away(&prompt.work);
            if let Some(done) = prompt.done {
                let _ = done.send(Err(BackendError::Busy));
            }
        }
        let pending = self.prompt.is_some();
        self.number_period();
        let owner = if pending {
            Owner::Undecided(Vec::new())
        } else {
            let started = if recovered {
                BackendEventKind::RunRecovered
            } else {
                BackendEventKind::RunStarted
            };
            self.emit_for(&run, started);
            Owner::Backend
        };
        self.period = Some(Period {
            run,
            owner,
            joined: None,
            stop: false,
            messages: BTreeSet::new(),
            interrupting: false,
            orphaned: None,
            serial: self.next_serial(),
            shells: HashMap::new(),
            recovered,
        });
        // A command or a compaction admitted: OpenCode won't name it, and this is its period.
        let unnamed = self
            .prompt
            .as_ref()
            .is_some_and(|prompt| !prompt.named && matches!(prompt.phase, PromptPhase::Admitted));
        if unnamed {
            self.claim();
        }
    }

    /// Steers `work` into the period open; its answer comes back as [`Input::Joined`].
    fn join(&mut self, work: Work, done: oneshot::Sender<Result<()>>) {
        let (Some(api), Some(period)) = (self.api(), self.period.as_ref()) else {
            let _ = done.send(Err(BackendError::Busy));
            return;
        };
        let (run, server) = (period.run.clone(), self.server);
        let Some(id) = work.id() else {
            let _ = done.send(Err(BackendError::Busy));
            return;
        };
        let replay = work.replay();
        let call = work.call(api.as_ref(), self.id.clone());
        let input = {
            let id = id.clone();
            move |result| Input::Joined {
                server,
                run,
                id,
                replay,
                result,
                done,
            }
        };
        // A replay may be one OpenCode took before and drops now: the read back to its id says
        // where it went, so it isn't waited for as a steer.
        if self.spawn(call, input) && !replay {
            self.steers.push(Steer {
                id,
                work,
                answered: None,
                withdrawing: false,
                stranded: false,
            });
        }
    }

    /// A lost admission answer says nothing about whether a later period
    /// already took the steer. Keep its place until a read can tell.
    fn unconfirmed_steer(&mut self, at: usize) {
        let steer = &mut self.steers[at];
        steer.answered = Some(self.fetches);
        self.stale.push(steer.id.clone());
    }

    /// A steered prompt's answer. A replay OpenCode admitted again may have been taken before, in
    /// a period that has ended: a read finds where it went. Its server gone, the run it joined
    /// failed with it, and the answer is in doubt.
    fn joined(
        &mut self,
        server: u64,
        run: RunId,
        id: String,
        replay: bool,
        result: Result<()>,
        done: oneshot::Sender<Result<()>>,
    ) {
        let at = self.steers.iter().position(|steer| steer.id == id);
        if server != self.server {
            if let Some(at) = at {
                self.unconfirmed_steer(at);
                self.owe();
            }
            // Carrying the run on, it went to a server that died: in doubt until a read says.
            if let Some(prompt) = self.prompt.as_mut().filter(|prompt| prompt.id == id) {
                prompt.orphaned = Some((
                    "OpenCode stopped before it answered".into(),
                    Instant::now() + ORPHAN_LIMIT,
                ));
                prompt.settled_by = Some(self.fetches + 1);
                self.owe();
            }
            let _ = done.send(result.and(Err(BackendError::InDoubt)));
            self.stop_waiting_steers();
            return;
        }
        match (&result, at) {
            (Ok(()), Some(at)) => self.steers[at].answered = Some(self.fetches),
            (Err(_), Some(at)) => {
                self.unconfirmed_steer(at);
                self.owe();
            }
            (Ok(()), None) => {
                // The period ended first and the run went on waiting for it: a read from now on
                // shows where it went.
                if let Some(prompt) = self.prompt.as_mut().filter(|prompt| prompt.id == id) {
                    prompt.settled_by = Some(self.fetches + 1);
                }
            }
            (Err(error), None) => {
                // The period ended first and the run went on waiting for it: whether OpenCode has
                // it shows in a read.
                if let Some(prompt) = self.prompt.as_mut().filter(|prompt| prompt.id == id) {
                    prompt.orphaned = Some((
                        format!("OpenCode didn't take the message: {error}"),
                        Instant::now() + ORPHAN_LIMIT,
                    ));
                    prompt.settled_by = Some(self.fetches + 1);
                    self.owe();
                }
            }
        }
        if result.is_ok() && replay {
            self.replays.push((run, id, self.fetches));
            self.owe();
        }
        let _ = done.send(result);
        self.stop_waiting_steers();
    }

    /// Tells the daemon prompt `id`, which it shows as sent, never reached the agent.
    fn not_taken(&mut self, id: String, withdrawn: bool, error: &str) {
        let event = BackendEvent {
            session: self.id.clone(),
            run: None,
            kind: BackendEventKind::NotTaken {
                message: ftll_backend::MessageRef(id),
                error: error.into(),
                withdrawn,
            },
        };
        for ready in self.coalescer.push(event) {
            let _ = self.sink.send(ready);
        }
    }

    /// A Stop that waited on steers' answers goes on once none is out.
    fn stop_waiting_steers(&mut self) {
        let unanswered = self.steers.iter().any(|steer| steer.answered.is_none());
        let stopping = self
            .period
            .as_ref()
            .is_some_and(|period| period.stop && !period.interrupting);
        if stopping && !unanswered {
            self.stop_period();
        }
    }

    /// A busy period opens: what its own work asks from now is its.
    fn number_period(&mut self) {
        self.periods += 1;
        self.mapper.requests().period_opened(self.periods);
    }

    /// Our prompt was taken: the period going is the user's run.
    fn claim(&mut self) {
        let Some(mut prompt) = self.prompt.take() else {
            return;
        };
        // Taken here and now: nothing to find out about a replay of it.
        self.replays.retain(|(_, id, _)| *id != prompt.id);
        // Taken, so admitted, whether or not the answer to sending it has come back yet.
        if let Some(done) = prompt.done.take() {
            let _ = done.send(Ok(()));
        }
        if self.period.is_none() {
            self.number_period();
            self.period = Some(Period {
                run: prompt.run.clone(),
                owner: Owner::Ours,
                joined: None,
                stop: false,
                messages: BTreeSet::new(),
                interrupting: false,
                orphaned: None,
                serial: self.next_serial(),
                shells: HashMap::new(),
                recovered: false,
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
            self.stop_period();
        }
    }

    /// A period that turned out not to take our prompt is OpenCode's own.
    fn decide_backend(&mut self) {
        let Some(period) = self.period.as_mut() else {
            return;
        };
        if let Owner::Undecided(held) = std::mem::replace(&mut period.owner, Owner::Backend) {
            let run = period.run.clone();
            let started = if period.recovered {
                BackendEventKind::RunRecovered
            } else {
                BackendEventKind::RunStarted
            };
            self.emit_for(&run, started);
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
        // Transcript: nothing of it stays open, and no shell of it is read; subagent cards close
        // with it unless their child works on.
        let closed = self.mapper.ended(&outcome);
        let Some(period) = self.period.take() else { return };
        for kind in closed {
            self.emit_for(&period.run, kind);
        }
        // Its own work's requests ended with it (Approvals).
        let id = self.id.0.clone();
        for event in self.mapper.requests().period_ended(&id) {
            if let BackendEventKind::Item { .. } = &event.kind {
                self.emit_for(&period.run, event.kind);
            }
        }
        // S4: told, once what it did is: before its run's end, so a daemon that dies between the
        // two ends the run as restarted rather than the next telling the period again.
        self.mark.markers += 1;
        self.checkpoint();
        // A prompt steered into it and not taken starts a period of its own: the run goes on
        // there, as if the prompt had come a moment sooner.
        let goes_on = self.prompt.is_none() && !self.steers.is_empty();
        if goes_on {
            let steer = self.steers.remove(0);
            // A period that failed (its server died) may have taken its steers down with it: in
            // doubt until a read finds them, or the next server never says.
            let orphaned = match &outcome {
                RunOutcome::Failed { message } => Some((message.clone(), Instant::now() + ORPHAN_LIMIT)),
                _ => None,
            };
            let doubt = orphaned.is_some();
            self.prompt = Some(Prompt {
                run: period.run.clone(),
                id: steer.id,
                work: steer.work,
                named: true,
                phase: PromptPhase::Admitted,
                done: None,
                stop: period.stop,
                orphaned,
                discard: Discard::None,
                resend: false,
                // Admitted before read `n` began: a read from `n + 1` on shows it.
                settled_by: steer.answered.map(|n| n + 1),
                failed: matches!(outcome, RunOutcome::Failed { .. }).then(|| outcome.clone()),
            });
            if doubt {
                self.owe();
            }
        } else {
            self.emit_for(
                &period.run,
                BackendEventKind::RunFinished {
                    outcome: outcome.clone(),
                },
            );
        }
        if let Some(joined) = period.joined {
            self.emit_for(&joined, BackendEventKind::RunFinished { outcome });
        }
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
            parent: None,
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
                    retry: Retry::new(RECOVERY_RETRY),
                    admitted: false,
                });
            }
        }
    }

    fn lost(&mut self) {
        self.connected = false;
        self.flush();
        self.gap();
        self.owe();
    }

    fn server_down(&mut self, message: &str, at: f64) {
        // Approvals: nothing asked on the dead server can be answered.
        for event in self.mapper.requests().expire_all() {
            self.request_event(event.kind);
        }
        // What the dead server was streaming died with it; the next server's read covers it.
        // Recovery: not a child's, whose card may be closed by then: each is read back.
        if std::mem::take(&mut self.held)
            && let Some(shared) = self.shared.upgrade()
            && let Some(taken) = shared.held.take(&self.held_key())
        {
            for (event, _) in taken.events {
                if let Some(child) = event
                    .pointer("/data/sessionID")
                    .and_then(Value::as_str)
                    .filter(|session| *session != self.id.0)
                {
                    self.reread.insert(child.to_owned());
                }
            }
        }
        self.held_mark = 0;
        self.gap();
        // Transcript: so did what children being read back streamed.
        if let Some(shared) = self.shared.upgrade() {
            for child in self.children.keys() {
                shared.held.take(&self.child_key(child));
            }
        }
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
        // Steers it held may have died with it: the next server's read says.
        let until = Instant::now() + ORPHAN_LIMIT;
        if let Some(period) = self.period.as_mut() {
            // It may have ended before the server died: the next server's read says how.
            period.orphaned = Some((message.to_owned(), until));
        }
        // Recovery: what the next server's read shows stored after this is another period's.
        self.died_at = Some(at);
        self.note_death(at);
        if let Some(prompt) = self.prompt.as_mut() {
            match prompt.phase {
                // Never sent: it goes to the next server.
                PromptPhase::Waiting { .. } => {}
                PromptPhase::Dispatching | PromptPhase::Admitted => {
                    // A retry can lose its answer even though the original
                    // ran before the cursor. Read back to that same message.
                    if matches!(prompt.phase, PromptPhase::Dispatching) && prompt.work.replay() {
                        self.replays
                            .push((prompt.run.clone(), prompt.id.clone(), self.fetches));
                        prompt.settled_by = Some(self.fetches + 1);
                    }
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
        // Approvals: the session's requests and its subagents' are read at the same point, in
        // place of OpenCode's list of the session's own.
        let mark = self
            .shared
            .upgrade()
            .map_or(0, |shared| shared.settlements.mark());
        let known = self.mapper.requests().begin_read(mark);
        self.held_mark = self.shared.upgrade().map_or(0, |shared| shared.held.mark());
        let replays: Vec<String> = self.replays.iter().map(|(_, id, _)| id.clone()).collect();
        let call: Call<Snapshot> = Box::pin(async move {
            for _ in 0..SNAPSHOT_TRIES {
                let before = api.session_seq(session.clone()).await?;
                let active = api.active_sessions().await?.contains(&session);
                let (messages, whole) = api.history_back_to(session.clone(), stop.clone()).await?;
                // Approvals: asks (made on their own too) come with the session tree's requests.
                let pending = api.pending_requests(session.clone()).await?;
                let inbox = api.pending_prompts(session.clone()).await?;
                let title = api.session_title(session.clone()).await?;
                // Composer: back to each replayed prompt, wherever it went.
                let mut replayed: Vec<Value> = Vec::new();
                for id in &replays {
                    for message in api.messages_back_to(session.clone(), Some(id.clone())).await? {
                        let seen = replayed.iter().any(|m| m.get("id") == message.get("id"));
                        if !seen {
                            replayed.push(message);
                        }
                    }
                }
                let after = api.session_seq(session.clone()).await?;
                // Nothing durable happened while reading: one point in the event order.
                if before == after {
                    return Ok(Snapshot {
                        seq: after,
                        active,
                        messages,
                        whole,
                        inbox,
                        title,
                        requests: Some(Box::new(RequestsFound {
                            known: known.clone(),
                            pending,
                        })),
                        replayed,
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
        // A read started before a failed steer returned can end its period
        // without showing the steer. Wait for the read after the answer so
        // close_period can't hand an unconfirmed message on as a new prompt.
        if server != self.server
            || self
                .steers
                .iter()
                .any(|steer| steer.answered == Some(fetch) && self.stale.contains(&steer.id))
        {
            owed.state = Recovery::Pending;
            self.mapper.requests().end_read();
            return;
        }
        let mut snapshot = match result {
            Ok(snapshot) => snapshot,
            Err(error) => {
                self.mapper.requests().end_read();
                // Unknown for now: read again after a while.
                tracing::warn!(session = %self.id, %error, "could not read the session; will retry");
                owed.state = Recovery::RetryAt(Instant::now() + owed.retry.next_wait());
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
        let requests = snapshot.requests.take();
        self.apply(snapshot, admitted, fetch);
        // Approvals: after the snapshot, so a period it shows going is open.
        if let Some(requests) = requests {
            self.apply_requests(*requests);
        }
    }

    /// Brings the session's runs up to what a snapshot shows.
    /// `admitted`: our prompt was admitted before this read began, so its absence means something.
    fn apply(&mut self, snapshot: Snapshot, admitted: bool, fetch: u64) {
        // S4: the mark moves once, after everything the read told.
        self.applying = true;
        self.apply_read(snapshot, admitted, fetch);
        self.applying = false;
        self.checkpoint();
    }

    fn apply_read(&mut self, snapshot: Snapshot, admitted: bool, fetch: u64) {
        // Transcript: calls the read shows returned sent their prompts, wherever those went.
        self.mapper.calls_returned(&snapshot.messages);
        let (settled, rest) = self.settle_replays(&snapshot, fetch);
        // A steer admitted before this read, stored and pending nowhere, never reached the agent:
        // withdrawn in the gap, or lost with its server. One stored is taken by the period it is
        // in, below: an ended one, or one after it that it started.
        let mut gone = Vec::new();
        let mut undecided = false;
        self.steers.retain(|steer| {
            let stored = snapshot
                .messages
                .iter()
                .any(|m| m.get("id").and_then(Value::as_str) == Some(steer.id.as_str()));
            // Withdraw an unconfirmed steer still in the inbox. If a period
            // already took it, keep it until that period claims its run.
            if !stored && self.stale.contains(&steer.id) {
                return false;
            }
            let lost =
                !stored && steer.answered.is_some_and(|n| n < fetch) && !snapshot.inbox.contains(&steer.id);
            if lost {
                gone.push((steer.id.clone(), steer.withdrawing, steer.stranded));
            }
            // Admitted while this read was out, and absent from it: the next read says.
            undecided |= !stored && !lost && steer.answered.is_some() && !snapshot.inbox.contains(&steer.id);
            !lost
        });
        if undecided {
            self.owe();
        }
        for (id, withdrawn, stranded) in gone {
            let error = if withdrawn && !stranded { WITHDRAWN } else { LOST };
            self.not_taken(id, withdrawn, error);
        }
        // Hand the run on before attributing even an already ended period.
        // The read above removed withdrawn siblings from the remaining steers.
        if admitted
            && !self.steers.is_empty()
            && self.prompt.as_ref().is_some_and(|prompt| {
                prompt.stop
                    && prompt.work.steers()
                    && prompt.settled_by.is_some_and(|n| n <= fetch)
                    && !snapshot.inbox.contains(&prompt.id)
                    && !snapshot.messages.iter().any(|m| m["id"] == prompt.id)
            })
        {
            self.prompt_withdrawn();
        }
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
        if !snapshot.whole {
            // Recovery: more happened than one read takes; what is older than it isn't shown.
            tracing::warn!(session = %self.id, "the read-back stopped at its bounds; older work isn't shown");
            self.notices += 1;
            let key = format!("history:{}", self.notices);
            self.emit_loose(
                None,
                BackendEventKind::Item {
                    key,
                    status: ItemStatus::Completed,
                    body: TurnItemBody::SystemNotice {
                        message: format!(
                            "OpenCode did more while the connection was down than FTLL reads back at once (its newest {} messages); older work from then isn't shown.",
                            snapshot.messages.len()
                        ),
                    },
                    parent: None,
                },
            );
        } else if cursor.is_some() && !found {
            tracing::warn!(session = %self.id, "the last message seen is gone; treating what is stored as history");
        }
        // Without a cursor (or with one OpenCode no longer has), what came before is history:
        // only a period going counts.
        let baseline = !found;
        // A period still going is read whole, back to the last accounted message.
        let at = snapshot
            .messages
            .iter()
            .position(|m| cursor.is_some() && m.get("id").and_then(Value::as_str) == cursor.as_deref())
            .unwrap_or(snapshot.messages.len());
        // OpenCode stores configuration changes even while idle. They neither
        // start a period nor separate a dead step from its replacement.
        let selection = |message: &Value| {
            matches!(
                message["type"].as_str(),
                Some("model-switched" | "agent-switched" | "location-switched")
            )
        };
        let mut fresh: Vec<Value> = snapshot.messages[..at]
            .iter()
            .filter(|m| !selection(m))
            .cloned()
            .collect();
        // Recovery: a period whose server died, read after the next server ran something in the
        // session (a subagent's report woke it, say): what was stored after the death is later
        // periods', the rest the dead one's. Read as one, the dead one would be carried on by the
        // next and end as it does.
        let died = self.died_at.take();
        self.mark.died_at = None;
        let newer = match died {
            Some(died) => {
                let cut = fresh
                    .iter()
                    .position(|m| {
                        m.pointer("/time/created")
                            .and_then(Value::as_f64)
                            .is_none_or(|created| created <= died)
                    })
                    .unwrap_or(fresh.len());
                // A replacement can take a waiting steer in the same clock
                // tick as the crash. A prompt after an unfinished assistant
                // step starts new work even when their timestamps tie.
                let cut = fresh[cut..]
                    .windows(2)
                    .take_while(|pair| pair[0].pointer("/time/created").and_then(Value::as_f64) == Some(died))
                    .position(|pair| {
                        matches!(pair[0]["type"].as_str(), Some("user" | "synthetic"))
                            && pair[1]["type"] == "assistant"
                            && pair[1].pointer("/time/completed").is_none()
                    })
                    .map_or(cut, |offset| cut + offset + 1);
                let older = fresh.split_off(cut);
                std::mem::replace(&mut fresh, older)
            }
            None => Vec::new(),
        };
        let (ended, open) = periods(&fresh);
        let mut dead_end: Option<String> = None;
        if !baseline {
            // Periods that ended live since the cursor are told already.
            // S4: each told here is counted past the cursor, as one that ended live is, and its
            // checkpoint goes out before its run's end: a daemon that dies mid-read tells it once.
            let told = self.mark.markers;
            for (at_marker, period) in (told..).zip(ended.iter().skip(told as usize)) {
                // Settled as a replay's run already, from the replay's message on.
                let replayed = period.iter().position(|m| {
                    m.get("id")
                        .and_then(Value::as_str)
                        .is_some_and(|id| settled.iter().any(|s| s == id))
                });
                if let Some(at) = replayed {
                    // S4: with no server death between it and the replay's message, what came
                    // before is the same period (OpenCode's own, which took the replay as it ran):
                    // it ends as the period did.
                    let created = |m: &Value| m.pointer("/time/created").and_then(Value::as_f64);
                    let (taken, before) = (created(&period[at]), period.get(at + 1).and_then(created));
                    let died_between = taken.zip(before).is_none_or(|(taken, before)| {
                        self.deaths.iter().any(|death| *death >= before && *death < taken)
                    });
                    let ended = (!died_between)
                        .then(|| recover(period, &[], false).outcome)
                        .flatten();
                    self.take_before_replay(&period[at + 1..], ended);
                    // And what followed the replay's own part, when that part died.
                    let id = period[at].get("id").and_then(Value::as_str).unwrap_or_default();
                    if let Some(later) = rest.get(id) {
                        self.take_ended(later);
                    }
                } else {
                    // Its items, then what its subagents did, each on its own; its idle marker says
                    // how it ended. S4: told once its checkpoint is out, just before its run's end.
                    self.mark.markers = at_marker;
                    self.applying = false;
                    self.take_ended(period);
                    self.applying = true;
                }
                self.mark.markers = at_marker + 1;
            }
        }
        // The new server can be active before it stores its first
        // message. It cannot resume an unfinished step of the old server.
        let restarted = snapshot.active
            && died.is_some_and(|death| {
                open.first().is_some_and(|m| {
                    m.pointer("/time/created")
                        .and_then(Value::as_f64)
                        .is_some_and(|at| at < death)
                })
            });
        let open = if newer.is_empty() && !restarted {
            open
        } else {
            if !baseline {
                // The dead period ends failed, with what it stored; then the later periods.
                if !open.is_empty() || self.period.is_some() {
                    dead_end = self.end_dead(&open);
                }
                let (ended, _) = periods(&newer);
                for period in &ended {
                    let recovered = recover(period, &[], false);
                    let claims = subagents(&recovered.items);
                    self.take_period(period, recovered.items);
                    self.recover_children(claims, run_start(period));
                    if let Some(outcome) = recovered.outcome {
                        self.close_period(outcome);
                    }
                }
                if !ended.is_empty() {
                    // Accounted up to the newest idle marker, past the dead period.
                    dead_end = None;
                }
            }
            periods(&newer).1
        };
        let prompt_stored = self.prompt.as_ref().is_some_and(|prompt| {
            open.iter()
                .any(|m| m.get("id").and_then(Value::as_str) == Some(prompt.id.as_str()))
        });
        let pending = self
            .prompt
            .as_ref()
            .is_some_and(|prompt| snapshot.inbox.contains(&prompt.id));
        // A steer promoted during this read has its own admission boundary.
        let admitted = admitted
            && self
                .prompt
                .as_ref()
                .is_none_or(|prompt| !prompt.work.steers() || prompt.settled_by.is_some_and(|n| n <= fetch));
        // A cancellation can fall in a stream gap. For Discard, absence alone
        // before we tried to withdraw it can also mean admission failed.
        let withdrawn = self.prompt.as_ref().is_some_and(|prompt| {
            (prompt.stop || prompt.discard == Discard::Withdrawing) && admitted && !prompt_stored && !pending
        });
        // Admitted while this read ran: the read may predate it, and its events may be ones the
        // read covers. Read again, from a point after it.
        let unclear = self.prompt.as_ref().is_some_and(|prompt| {
            !admitted && matches!(prompt.phase, PromptPhase::Admitted) && !prompt_stored && !pending
        });
        if unclear {
            self.owe();
        }
        if withdrawn {
            self.prompt_withdrawn();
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
            // Approvals: what the period's own tools asked about these is its.
            for message in open.iter().filter_map(|m| m.get("id").and_then(Value::as_str)) {
                self.mapper.requests().period_message(message);
            }
            let claims = subagents(&recovered.items);
            self.taken_steers(&open);
            self.take_items(recovered.items);
            self.recover_children(claims, run_start(&open));
            // Whatever an interrupt did, the session is busy: a Stop still wanted goes again.
            if self.quarantine == Quarantine::Unknown
                && let Some(period) = self.period.as_mut()
                && period.stop
            {
                self.quarantine = Quarantine::Clear;
                if let Some(period) = self.period.as_mut() {
                    period.interrupting = false;
                }
                self.stop_period();
            }
        } else {
            let died = !open.is_empty() || self.period.is_some();
            if died && !baseline {
                // Work after the last idle marker with nothing running: it stopped without one.
                dead_end = self.end_dead(&open);
            }
            // Idle: an interrupt that was answered has done what it will. One that never was may
            // still land, whatever a read shows.
            if self.quarantine != Quarantine::Unanswered {
                self.quarantine = Quarantine::Clear;
            }
        }
        // The prompt may be new since the top (a steer a period that ended handed on): what the
        // read shows of the prompt there is now.
        let prompt_stored = self.prompt.as_ref().is_some_and(|prompt| {
            snapshot
                .messages
                .iter()
                .any(|m| m.get("id").and_then(Value::as_str) == Some(prompt.id.as_str()))
        });
        let pending = self
            .prompt
            .as_ref()
            .is_some_and(|prompt| snapshot.inbox.contains(&prompt.id));
        // A prompt whose answer never came (its server died, or the request failed), stored and
        // pending nowhere: OpenCode never took it. Unless the read began before OpenCode admitted
        // it (a steer handed on): the next read says.
        let readable = self
            .prompt
            .as_ref()
            .is_none_or(|prompt| prompt.settled_by.is_some_and(|n| n <= fetch));
        let lost = self
            .prompt
            .as_ref()
            .is_some_and(|prompt| prompt.orphaned.is_some() && !prompt_stored && !pending && readable);
        if !readable && self.prompt.as_ref().is_some_and(|p| p.orphaned.is_some()) {
            self.owe();
        }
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
            if prompt.withdrawing() {
                // A Stop's withdrawal that got no answer (or not yet): tried again while pending.
                if matches!(prompt.phase, PromptPhase::Admitted) {
                    self.withdraw();
                }
            } else {
                let orphaned = prompt.orphaned.take().is_some();
                // Kept by OpenCode across its server's death, but nothing wakes the session for it
                // (plain `serve` resumes nothing). Sent again under its id: OpenCode answers with
                // the first admission and wakes the session. So is one a period handed on that
                // ended before taking it, its server dying before the next period could start:
                // pending with the session idle and no period, nothing runs it.
                let stranded = self.period.is_none() && matches!(prompt.phase, PromptPhase::Admitted);
                if !snapshot.active && (orphaned || stranded) {
                    prompt.resend = true;
                }
            }
        }
        // Steers OpenCode holds with nothing to run them: no period, the session idle, and no
        // prompt of the run's own to wake it (or one the user stopped). Withdrawn, so nothing runs
        // later behind the queue's back; the cancellation (or a read no longer finding them) tells
        // the daemon they never reached the agent.
        let stranded =
            !snapshot.active && self.period.is_none() && self.prompt.as_ref().is_none_or(Prompt::withdrawing);
        if stranded {
            let ids: Vec<String> = self
                .steers
                .iter_mut()
                .filter(|steer| {
                    !steer.withdrawing && steer.answered.is_some() && snapshot.inbox.contains(&steer.id)
                })
                .map(|steer| {
                    steer.withdrawing = true;
                    steer.stranded = true;
                    steer.id.clone()
                })
                .collect();
            for id in ids {
                self.withdraw_id(id);
            }
        }
        // S4: a steer's withdrawal that got no answer (its server died with it out) leaves it
        // pending, with nothing to run it but whatever wakes the session next: tried again.
        let again: Vec<String> = self
            .steers
            .iter()
            .filter(|steer| {
                steer.withdrawing
                    && steer.answered.is_some()
                    && !self.withdrawals_out.contains(&steer.id)
                    && snapshot.inbox.contains(&steer.id)
            })
            .map(|steer| steer.id.clone())
            .collect();
        for id in again {
            self.withdraw_id(id);
        }
        // Prompts whose runs ended unconfirmed: withdrawn while OpenCode still holds them.
        for id in std::mem::take(&mut self.stale) {
            if snapshot.inbox.contains(&id) {
                self.withdraw_id(id.clone());
                self.stale.push(id);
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
        // An idle read accounts for a trailing selection too. Keep it as
        // the cursor so the next read needn't cross it again.
        let newest = snapshot
            .messages
            .first()
            .filter(|m| !snapshot.active && (baseline || selection(m)))
            .and_then(|m| m.get("id"))
            .and_then(Value::as_str);
        match newest.or(dead_end.as_deref()).or(last_end) {
            Some(end) => self.mark.cursor = Some(end.to_owned()),
            None if self.mark.cursor.is_none() || baseline => {
                self.mark.cursor = Some(String::new());
            }
            None => {}
        }
        self.mark.markers = 0;
        // Stored in a period told before: taken.
        self.taken_steers(&snapshot.messages);
        // A title changed in the gap has no other way back.
        if let Some(title) = snapshot.title {
            self.renamed(title);
        }
        if let Some(seq) = snapshot.seq {
            self.mark.floor = Some(self.mark.floor.map_or(seq, |floor| floor.max(seq)));
        }
        // Transcript: a gap may also have hidden how a child's period ended, whether or not a
        // period read here names it: each child not known to be over is read back, its latest
        // period.
        for claim in self.mapper.unfinished_children() {
            self.recover_children(vec![claim], None);
        }
    }

    /// Identify an unfinished period before publishing any recovered items or
    /// opening a historical run. The satellite knows which items it committed.
    fn lost_period(&mut self, run: &RunId, messages: &[Value], items: &[BackendEventKind]) {
        let messages = messages
            .iter()
            .filter(|m| m["type"] == "user")
            .filter_map(|m| m["id"].as_str().map(str::to_owned))
            .collect();
        let keys = items
            .iter()
            .filter_map(|item| match item {
                BackendEventKind::Item { key, .. } => Some(key.clone()),
                _ => None,
            })
            .collect();
        self.emit_for(run, BackendEventKind::PeriodLost { messages, keys });
    }

    /// Ends the period `messages` (newest first) stored, which stopped without an idle marker (its
    /// server died), as failed: what it did shows, its calls send nothing more and their children
    /// are read for how they ended. Returns its last message, where it is accounted to.
    fn end_dead(&mut self, messages: &[Value]) -> Option<String> {
        // Several servers can die before a checkpoint lands. A new inbox
        // drain after an unfinished assistant step starts another period,
        // even when neither server wrote an idle marker. Read oldest first.
        let mut end = messages.len();
        for (at, pair) in messages.windows(2).enumerate().rev() {
            if matches!(pair[0]["type"].as_str(), Some("user" | "synthetic"))
                && pair[1]["type"] == "assistant"
                && pair[1].pointer("/time/completed").is_none()
            {
                self.end_dead_period(&messages[at + 1..end]);
                end = at + 1;
            }
        }
        self.end_dead_period(&messages[..end]);
        messages.first().and_then(|m| m["id"].as_str()).map(str::to_owned)
    }

    fn end_dead_period(&mut self, messages: &[Value]) {
        let recovered = recover(messages, &[], false);
        if self.period.is_none() {
            self.open_recovered_as(messages, Some(&recovered.items));
        }
        self.claim_stored(messages);
        // Composer: steers it took are its.
        self.taken_steers(messages);
        let claims = subagents(&recovered.items);
        self.take_items(recovered.items);
        // Its calls send nothing more; their children are read for how they ended.
        self.mapper.cards_died(&claims);
        self.recover_children(claims, run_start(messages));
        let message = self
            .period
            .as_ref()
            .and_then(|period| period.orphaned.as_ref().map(|(m, _)| m.clone()))
            .unwrap_or_else(|| "OpenCode stopped before this run finished.".into());
        self.fail_period(&message);
    }

    /// A replay lookup stops at its prompt. The checkpoint read can also
    /// show a child report that started this same period before the prompt.
    fn joined_background_work(&self, fresh: &[Value], id: &str) -> bool {
        let Some(at) = fresh.iter().position(|m| m["id"] == id) else {
            return false;
        };
        let older = &fresh[at + 1..];
        let earlier = older.split(crate::mapper::is_idle).next().unwrap_or_default();
        let Some(first) = earlier.last().filter(|m| m["type"] == "synthetic") else {
            return false;
        };
        // An earlier user owns its own work. An unfinished step or a
        // server death can mean the idle marker between periods is missing.
        let created = |m: &Value| m.pointer("/time/created").and_then(Value::as_f64);
        !earlier.iter().any(|m| {
            m["type"] == "user" || (m["type"] == "assistant" && m.pointer("/time/completed").is_none())
        }) && created(first)
            .zip(created(&fresh[at]))
            .is_some_and(|(before, taken)| {
                !self.deaths.iter().any(|death| *death >= before && *death < taken)
            })
    }

    /// Composer: where each replayed prompt OpenCode admitted again went. Still pending, it is taken
    /// as usual; in the period going, that period owns it. In a period that has ended (it was taken
    /// before the restart), that period's work goes to the replay's run, and a replayed start ends
    /// as that period did. Found nowhere, a replayed start fails: OpenCode has no record of it.
    /// Returns the ids of the replays settled in an ended period.
    fn settle_replays(
        &mut self,
        snapshot: &Snapshot,
        fetch: u64,
    ) -> (Vec<String>, HashMap<String, Vec<Value>>) {
        let mut settled = Vec::new();
        // What follows a replay's own part of the period that took it, when that part ended there
        // (it died, and OpenCode's later work joined it for want of an idle marker): by replay id,
        // newest first. Its own period, taken by the read like any other.
        let mut rest: HashMap<String, Vec<Value>> = HashMap::new();
        let (ended, open) = periods(&snapshot.replayed);
        let has = |messages: &[Value], id: &str| {
            messages
                .iter()
                .any(|m| m.get("id").and_then(Value::as_str) == Some(id))
        };
        // A period with no end before the cursor died with its server (a period going is read
        // whole, from before its start): it was failed already, and a replay it took fails too,
        // even if a period runs now after it with no idle marker between. One past the cursor is
        // the read's to fail.
        let dead = Some(&open);
        // Past the cursor: what the read itself goes over.
        let cursor = self.mark.cursor.as_deref();
        let at = snapshot
            .messages
            .iter()
            .position(|m| cursor.is_some() && m.get("id").and_then(Value::as_str) == cursor)
            .unwrap_or(snapshot.messages.len());
        let fresh = &snapshot.messages[..at];
        let checkpoint_known = cursor == Some("") || at < snapshot.messages.len();
        let (unread, replays): (Vec<_>, Vec<_>) = std::mem::take(&mut self.replays)
            .into_iter()
            .partition(|(_, _, before)| *before >= fetch);
        // Admitted after this read began: the next one says.
        self.replays = unread;
        for (run, id, _) in replays {
            let died = dead.is_some_and(|open| has(open, &id)) && !has(fresh, &id);
            if snapshot.inbox.contains(&id) || (has(&open, &id) && !died) {
                continue;
            }
            let start = self.prompt.as_ref().is_some_and(|prompt| prompt.id == id);
            let period = ended
                .iter()
                .find(|period| has(period, &id))
                .or(dead.filter(|_| died));
            match period {
                Some(period) => {
                    // From the replay's own message on (newest first): with no idle marker between,
                    // what came before it may be another period that died.
                    let from = period
                        .iter()
                        .position(|m| m.get("id").and_then(Value::as_str) == Some(id.as_str()))
                        .map_or(period.len(), |at| at + 1);
                    // Taken by a period that died, which a later one joins for want of an idle
                    // marker between: the next message after it is another user's (it died before
                    // another step), or one of its replies never completed (a period that ends
                    // completes them). Its period goes from its message to the next user's or idle
                    // marker, and failed.
                    let kind = |m: &Value| m.get("type").and_then(Value::as_str).map(str::to_owned);
                    let newer = &period[..from.saturating_sub(1)];
                    let next = newer
                        .iter()
                        .rev()
                        .find(|m| matches!(kind(m).as_deref(), Some("user" | "assistant")));
                    let created = |m: &Value| m.pointer("/time/created").and_then(Value::as_f64);
                    let taken = created(&period[from - 1]);
                    // A single inbox drain can take several users before it
                    // writes the first assistant message. A second user with
                    // the same timestamp isn't evidence of a server death.
                    let mut into_dead = next.is_some_and(|m| {
                        kind(m).as_deref() == Some("user")
                            && !created(m).zip(taken).is_some_and(|(at, taken)| at == taken)
                    });
                    // S4: or the first server death after its message (a satellite restart, say) came
                    // before later work: whatever was stored after it is a later period's.
                    let death = taken.and_then(|taken| {
                        self.deaths
                            .iter()
                            .copied()
                            // A death at the same moment (a coarse clock) may have come first: the
                            // period's work is kept, the safe reading.
                            .filter(|death| *death > taken)
                            .min_by(f64::total_cmp)
                    });
                    let after_death =
                        |m: &Value| death.is_some_and(|death| created(m).is_some_and(|at| at > death));
                    // A retry of an already taken prompt can wake an empty inbox. Its
                    // only new message is an idle marker. The earlier work still
                    // belongs to this run, but that marker can't make it succeed.
                    let late_idle = newer
                        .first()
                        .is_some_and(|m| crate::mapper::is_idle(m) && after_death(m));
                    into_dead |= newer.iter().any(|m| {
                        after_death(m)
                            && matches!(kind(m).as_deref(), Some("user" | "synthetic" | "assistant"))
                    });
                    // Oldest first from just after its message: its own, up to the next period (or
                    // OpenCode's own work, which starts with a synthetic message, a background
                    // result say, taken with it or after it).
                    let own = newer.iter().rev().take_while(|m| {
                        !matches!(kind(m).as_deref(), Some("user" | "synthetic" | "idle")) && !after_death(m)
                    });
                    let unfinished = own.clone().any(|m| {
                        kind(m).as_deref() == Some("assistant") && m.pointer("/time/completed").is_none()
                    });
                    into_dead |= unfinished;
                    // Let take_ended claim the whole period once, including
                    // work OpenCode did before taking this retry. It skips
                    // periods already reported live since the checkpoint.
                    let background = start
                        && checkpoint_known
                        && !into_dead
                        && !late_idle
                        && self.joined_background_work(fresh, &id);
                    if background {
                        let earlier = fresh.iter().rev().take_while(|m| m["id"] != id);
                        let told = self.mark.markers as usize;
                        if earlier.filter(|m| crate::mapper::is_idle(m)).count() >= told {
                            continue;
                        }
                    }
                    settled.push(id.clone());
                    // Past its own part, what a later period did: not the replay's run's.
                    let first = if into_dead { newer.len() - own.count() } else { 0 };
                    if into_dead {
                        let later = &newer[..first];
                        if later
                            .iter()
                            .any(|m| matches!(kind(m).as_deref(), Some("user" | "synthetic" | "assistant")))
                        {
                            rest.insert(id.clone(), later.to_vec());
                        }
                    }
                    // Match closed requests to exactly the messages restored here.
                    // A later period may follow an unfinished reply without an idle marker.
                    let messages = &period[if unfinished { first } else { 0 }..from];
                    let mut recovered = recover(messages, &[], false);
                    if into_dead && !unfinished {
                        recovered.items.clear();
                    }
                    // S4: a later prompt of an ended period that took several (steered in): the
                    // period is its first prompt's, whose run has its work (its replay's, or the
                    // run a read-back told it as); this one joins it and ends as it did.
                    // An idle marker can be missing between two users when the
                    // first server died. Only earlier users on this side of the
                    // death make the replay a steer.
                    let joined = !died
                        && (self.steered_in.remove(&id)
                            || period[from..].iter().any(|m| {
                                kind(m).as_deref() == Some("user")
                                    && !created(m).zip(taken).is_some_and(|(before, taken)| {
                                        self.deaths.iter().any(|death| *death >= before && *death < taken)
                                    })
                            }));
                    if joined || background {
                        // Only the replay needs an outcome. The original
                        // run already owns this period's reply and tools.
                        recovered.items.clear();
                    } else if !died {
                        // Prompts it took after this one: their replays, settled by a later read
                        // that may not reach back here, join it.
                        // Never mark prompts beyond a known break as steers,
                        // even if a new server started in the same clock tick.
                        let later = newer[first..]
                            .iter()
                            .filter(|m| !after_death(m) && kind(m).as_deref() == Some("user"))
                            .filter_map(|m| m.get("id").and_then(Value::as_str));
                        for later in later {
                            if self.steered_in.len() < STEERED_IN_KEPT {
                                self.steered_in.insert(later.to_owned());
                            }
                        }
                    }
                    if died || into_dead || late_idle {
                        if start {
                            self.lost_period(&run, &period[first..from], &recovered.items);
                        }
                        recovered.outcome = Some(RunOutcome::Failed {
                            message: "OpenCode stopped before this run finished.".into(),
                        });
                    }
                    if !recovered.items.is_empty() {
                        for key in self.mapper.requests_ref().closed_for(messages) {
                            self.emit_for(&run, BackendEventKind::RequestRecovered { key });
                        }
                    }
                    // Later live updates for the items build on what was read back.
                    let outcome = recovered.outcome.take();
                    let replayed = self.mapper.recovered(&self.id, &recovered);
                    for kind in recovered.items {
                        self.emit_for(&run, kind);
                    }
                    for event in replayed {
                        self.emit_child(event.kind);
                    }
                    recovered.outcome = outcome;
                    if start && let Some(mut prompt) = self.prompt.take() {
                        if let Some(done) = prompt.done.take() {
                            let _ = done.send(Ok(()));
                        }
                        let outcome = recovered.outcome.unwrap_or(RunOutcome::Completed);
                        self.emit_for(&prompt.run, BackendEventKind::RunFinished { outcome });
                        // A period held undecided for it is OpenCode's own.
                        self.decide_backend();
                    }
                }
                // Leave absent prompts to apply_read. It confirms a withdrawal
                // across a stream gap or reports the original dispatch error
                // when a retry lost its answer.
                None if start
                    && self
                        .prompt
                        .as_ref()
                        .is_some_and(|p| p.withdrawing() || p.orphaned.is_some()) => {}
                None if start => {
                    let message = "OpenCode has no record of the message".to_owned();
                    self.end_prompt(
                        RunOutcome::Failed {
                            message: message.clone(),
                        },
                        Some(message),
                    );
                    self.decide_backend();
                }
                None => {}
            }
        }
        (settled, rest)
    }

    /// What a read shows before a replay's message, in the period that took it (newest first): a
    /// period that died with its server, which the replay's joins for want of an idle marker
    /// between, or the same period's earlier work. Either way OpenCode's own, shown as a run of
    /// its own: failed if a reply of it never completed.
    fn take_before_replay(&mut self, older: &[Value], ended: Option<RunOutcome>) {
        let kind = |m: &Value| m.get("type").and_then(Value::as_str).map(str::to_owned);
        if !older
            .iter()
            .any(|m| matches!(kind(m).as_deref(), Some("user" | "synthetic" | "assistant")))
        {
            return;
        }
        let unfinished = ended.is_none()
            && older
                .iter()
                .any(|m| kind(m).as_deref() == Some("assistant") && m.pointer("/time/completed").is_none());
        let recovered = recover(older, &[], false);
        let claims = subagents(&recovered.items);
        if unfinished && self.period.is_none() {
            self.open_recovered_as(older, Some(&recovered.items));
        }
        self.take_period(older, recovered.items);
        if unfinished {
            // Its calls send nothing more; their children are read for how they ended.
            self.mapper.cards_died(&claims);
            self.recover_children(claims, run_start(older));
            self.fail_period("OpenCode stopped before this run finished.");
        } else {
            self.recover_children(claims, run_start(older));
            self.close_period(ended.or(recovered.outcome).unwrap_or(RunOutcome::Completed));
        }
    }

    /// A stored period that ended (newest first, its idle marker first): its run, its items, its
    /// subagents' work, and how it ended.
    fn take_ended(&mut self, period: &[Value]) {
        let recovered = recover(period, &[], false);
        let claims = subagents(&recovered.items);
        self.take_period(period, recovered.items);
        self.recover_children(claims, run_start(period));
        if let Some(outcome) = recovered.outcome {
            self.close_period(outcome);
        }
    }

    /// Opens (or continues) the period a stored, ended period's messages belong to, and hands it
    /// its items.
    fn take_period(&mut self, messages: &[Value], items: Vec<BackendEventKind>) {
        if self.period.is_none() {
            self.open_recovered(messages);
        }
        self.claim_stored(messages);
        self.taken_steers(messages);
        self.take_items(items);
    }

    /// The period going took our prompt, stored among `messages` (newest first): it is the
    /// prompt's run. S4: unless it is a period over already that took another prompt first (ours
    /// was steered in): that one's, and ours joins it, ending as it does.
    fn claim_stored(&mut self, messages: &[Value]) {
        let id = |m: &Value| m.get("id").and_then(Value::as_str).map(str::to_owned);
        let Some(prompt) = self.prompt.as_ref() else {
            return;
        };
        if !messages
            .iter()
            .any(|m| id(m).as_deref() == Some(prompt.id.as_str()))
        {
            return;
        }
        let first = messages
            .iter()
            .rev()
            .find(|m| m.get("type").and_then(Value::as_str) == Some("user"))
            .and_then(id);
        let recovered = self.period.as_ref().is_some_and(|period| period.recovered);
        if !recovered || first.as_deref() == Some(prompt.id.as_str()) {
            if recovered {
                // Prompts it took after ours: their replays, settled by a later read, join it.
                let later = messages
                    .iter()
                    .filter(|m| m.get("type").and_then(Value::as_str) == Some("user"))
                    .filter_map(id)
                    .filter(|later| *later != prompt.id);
                for later in later.collect::<Vec<_>>() {
                    if self.steered_in.len() < STEERED_IN_KEPT {
                        self.steered_in.insert(later);
                    }
                }
            }
            self.claim();
            return;
        }
        // Taken, so admitted, whatever the answer to sending it said.
        let Some(mut prompt) = self.prompt.take() else {
            return;
        };
        self.replays.retain(|(_, replay, _)| *replay != prompt.id);
        if let Some(done) = prompt.done.take() {
            let _ = done.send(Ok(()));
        }
        self.decide_backend();
        if let Some(period) = self.period.as_mut() {
            period.joined = Some(prompt.run);
        }
    }

    // --- subagents and shells (transcript) ----------------------------------------------------

    /// Whether `event` is outside the root's own run attribution: a child session's work, a shell's
    /// lifecycle, or a note from routing.
    fn is_side_channel(&self, event: &Value) -> bool {
        let kind = event.get("type").and_then(Value::as_str).unwrap_or_default();
        if kind.starts_with("shell.") || kind.starts_with("ftll.") {
            return true;
        }
        event
            .pointer("/data/sessionID")
            .and_then(Value::as_str)
            .is_some_and(|session| session != self.id.0)
    }

    /// A child's (or a shell's) event: mapped, and reported in the run of the card its work sits
    /// under. It never starts or ends a run of the root's.
    fn child_event(&mut self, event: &Value) {
        for mapped in self.mapper.map(event) {
            if matches!(
                mapped.kind,
                BackendEventKind::RunFinished { .. } | BackendEventKind::RunStarted
            ) {
                continue;
            }
            self.emit_child(mapped.kind);
        }
    }

    /// A call can finish while a later prompt is running. Live reports
    /// and delayed child reads both update the card in the call's run.
    fn hand_to_card_or_period(&mut self, kind: BackendEventKind) {
        if let BackendEventKind::Item {
            key,
            body: TurnItemBody::Subagent { .. },
            ..
        } = &kind
            && let Some(run) = self.cards.get(key).cloned()
            && self.period.as_ref().is_some_and(|period| period.run != run)
        {
            self.emit_for(&run, kind);
        } else {
            self.hand_to_period(kind);
        }
    }

    /// A child's item or delta belongs to the parent session's current period (held while that
    /// is undecided). With none open, it goes to its card's run, if known.
    fn emit_child(&mut self, kind: BackendEventKind) {
        if self.period.is_some() {
            self.hand_to_card_or_period(kind);
            return;
        }
        let card = match &kind {
            BackendEventKind::Item {
                parent: Some(card), ..
            } => self.cards.get(card).cloned(),
            _ => None,
        };
        self.emit_loose(card, kind);
    }

    fn next_serial(&mut self) -> u64 {
        self.serials += 1;
        self.serials
    }

    /// Passes on children a card here claimed; adds live calls naming a child being read back to
    /// that read; starts and stops shell readers as the mapper saw shells start and exit.
    fn after_map(&mut self) {
        // Approvals: what a subagent asked ends with its work.
        for event in self.mapper.take_requests_ended() {
            self.request_event(event.kind);
        }
        let adopted = self.mapper.take_adopted();
        if let Some(shared) = self.shared.upgrade() {
            for child in adopted {
                shared.claim(child, &self.id);
            }
        }
        for claim in self.mapper.take_bound() {
            if let Some(read) = self.children.get_mut(&claim.child) {
                read.claim(claim);
            }
        }
        // Cards whose prompt's place a gap (or a server's exit) hid: their child is read.
        let uncertain: Vec<Claim> = self
            .mapper
            .uncertain_children()
            .into_iter()
            .filter(|claim| !self.children.contains_key(&claim.child))
            .collect();
        if !uncertain.is_empty() {
            self.recover_children(uncertain, None);
        }
        let watches = self.mapper.take_shell_watches();
        let finished = self.mapper.take_finished_shells();
        let api = self.api();
        let (server, inbox) = (self.server, self.inbox.clone());
        // Readers belong to the period going; with none open, the shell's output comes with its
        // result.
        let Some(period) = self.period.as_mut() else {
            return;
        };
        for shell in finished {
            period.shells.remove(&shell);
        }
        let Some(api) = api else { return };
        for watch in watches {
            let (serial, shell) = (period.serial, watch.shell.clone());
            let input = move |text| Input::ShellOutput {
                period: serial,
                server,
                shell: shell.clone(),
                text,
            };
            let reader = tokio::spawn(shell_output::read(
                api.clone(),
                watch.clone(),
                inbox.clone(),
                input,
            ));
            period.shells.insert(watch.shell, Reader(reader.abort_handle()));
        }
    }

    /// Output read from a running shell, if its reader still belongs to the period going and the
    /// server.
    fn shell_output(&mut self, serial: u64, server: u64, shell: &str, text: &str) {
        let current = self
            .period
            .as_ref()
            .is_some_and(|period| period.serial == serial && period.shells.contains_key(shell));
        if !current || server != self.server {
            return;
        }
        for mapped in self.mapper.shell_output(shell, text) {
            self.emit_child(mapped.kind);
        }
    }

    /// Reads back what each child session `claims` names did since its period started at `since`,
    /// under its cards, within the read-back's budget. The thread says so while any read is out.
    fn recover_children(&mut self, claims: Vec<Claim>, since: Option<f64>) {
        let mut cards: Vec<(String, Vec<Claim>)> = Vec::new();
        for claim in claims {
            match cards.iter_mut().find(|(c, _)| *c == claim.child) {
                Some((_, list)) => list.push(claim),
                None => cards.push((claim.child.clone(), vec![claim])),
            }
        }
        for (child, cards) in cards {
            if let Some(read) = self.children.get_mut(&child) {
                // Already being read: a read out now is for the old cards, and is asked again.
                for claim in cards {
                    read.claim(claim);
                }
                if read.after_end {
                    // Waiting for its end: read it now, its live events held meanwhile, so none
                    // older than the read lands under a card that came after it.
                    read.after_end = false;
                    read.revision += 1;
                    if read.asked.is_none() {
                        self.fetch_child(&child);
                    }
                }
                continue;
            }
            if self.budget.restored >= MAX_RECOVERED_CHILDREN {
                self.budget.skipped += 1;
                self.note_skipped();
                continue;
            }
            self.budget.restored += 1;
            self.children.insert(
                child.clone(),
                ChildRead {
                    cards,
                    since,
                    revision: 0,
                    asked: None,
                    attempt: 0,
                    retry_at: None,
                    after_end: false,
                    clock: 0,
                },
            );
            self.fetch_child(&child);
        }
        self.note_recovering();
    }

    /// While children are read back, a notice at the top of the thread says so; once none is, it
    /// says the reading is done.
    fn note_recovering(&mut self) {
        self.sync_reading();
        let reading = self.children.values().any(|read| !read.after_end);
        let (key, status, message) = match (&self.recovering, reading) {
            (None, true) => {
                self.notices += 1;
                self.budget = Budget::default();
                let key = format!("recovering:{}", self.notices);
                self.recovering = Some(key.clone());
                (key, ItemStatus::Running, "Recovering subagent work…")
            }
            (Some(key), false) => {
                let key = key.clone();
                self.recovering = None;
                (
                    key,
                    ItemStatus::Completed,
                    "Recovered subagent work after the connection dropped.",
                )
            }
            _ => return,
        };
        self.emit_notice(BackendEventKind::Item {
            key,
            status,
            body: TurnItemBody::SystemNotice {
                message: message.into(),
            },
            parent: None,
        });
    }

    /// Tells the mapper which children are being read back: it can't tell how far one whose live
    /// events are held has got.
    fn sync_reading(&mut self) {
        self.mapper.set_reading(
            self.children
                .iter()
                .filter(|(_, read)| !read.after_end)
                .map(|(child, _)| child.clone())
                .collect(),
        );
    }

    /// Says, at the top of the thread, how many subagents the read-back left out.
    fn note_skipped(&mut self) {
        let Budget { restored, skipped } = self.budget;
        tracing::warn!(session = %self.id, restored, skipped, "read back only some subagents' work");
        self.emit_notice(
            BackendEventKind::Item {
                key: format!("recovery:subagents:{}", self.notices),
                status: ItemStatus::Completed,
                body: TurnItemBody::SystemNotice {
                    message: format!(
                        "Restored {restored} of {} subagents after the connection dropped; the rest of their work isn't shown.",
                        restored + skipped
                    ),
                },
                parent: None,
            },
        );
    }

    /// A note on `card` about reading its child back, when that went wrong.
    fn note_read_back(&mut self, child: &str, card: &str, status: ItemStatus, message: String) {
        self.emit_child(BackendEventKind::Item {
            key: format!("{child}/read-back"),
            status,
            body: TurnItemBody::SystemNotice { message },
            parent: Some(card.to_owned()),
        });
    }

    /// A child that can't be read back: its cards close, as nothing more will be known of them.
    fn give_up_cards(&mut self, child: &str) {
        let busy = self.period.is_some();
        let read = crate::mapper::ReadOf {
            active: false,
            pending: false,
            asked: u64::MAX,
        };
        for kind in self.mapper.child_read(child, read, None, &[], busy) {
            self.emit_child(kind);
        }
    }

    /// Transcript: the stream (or the server) went. Children running may lose events in the gap,
    /// and a child read in flight is from before it: asked again.
    fn gap(&mut self) {
        self.mapper.gap();
        for read in self.children.values_mut() {
            if read.asked.is_some() {
                read.revision += 1;
            }
        }
    }

    /// Where `child`'s live events wait while it is read back.
    fn child_key(&self, child: &str) -> String {
        format!("{}/child/{child}", self.id)
    }

    /// Hands `child`'s held live events on, in order, now that its read has landed: what the read
    /// showed is known, so each merges into it.
    fn release_child(&mut self, child: &str) {
        let Some(held) = self
            .shared
            .upgrade()
            .and_then(|shared| shared.held.take(&self.child_key(child)))
        else {
            return;
        };
        if held.dropped > 0 {
            let missed = serde_json::json!({
                "type": "ftll.missed",
                "data": { "sessionID": child, "count": held.dropped },
            });
            self.child_event(&missed);
        }
        // Each goes under the card it came in under, so a later call reusing the child takes none
        // of the earlier period's work. Once the read or a replayed start moved the child on to
        // the call that followed it up, the card it is bound to now is the one.
        let mut moved = self.mapper.take_rebound(child);
        for (held, _) in held.events {
            let card = held.get("card").and_then(Value::as_str).map(str::to_owned);
            let event = held.get("event").cloned().unwrap_or(Value::Null);
            self.side_event(&event, card.as_deref().filter(|_| !moved));
            moved |= event.get("type").and_then(Value::as_str) == Some("session.execution.started");
        }
    }

    fn fetch_child(&mut self, child: &str) {
        let Some(api) = self.api() else { return };
        let (root, server) = (self.id.clone(), self.server);
        let Some(read) = self.children.get_mut(child) else {
            return;
        };
        read.retry_at = None;
        read.asked = Some(read.revision);
        read.clock = self.mapper.card_clock();
        // Recovery: its live events wait while any read of it is out, also one asked once it ran
        // (after a gap, or its end): passed on, they'd be overwritten by the older read.
        read.after_end = false;
        let (cards, since, child, revision) =
            (read.cards.clone(), read.since, child.to_owned(), read.revision);
        let shown = self.mapper.shown(&child);
        let id = SessionId(child.clone());
        let parent = cards
            .first()
            .map_or(root.clone(), |c| SessionId(c.parent(&root.0)));
        let call: crate::api::Call<ChildBack> = {
            let child = child.clone();
            Box::pin(async move {
                // Bracketed like the root's read-back: if the child's sequence number is the same
                // before and after, the read is one point in its order and everything up to it is
                // in it. A child that kept changing is read as it came back, covering nothing, so
                // its live events still all merge in.
                let mut tries = 0;
                let (messages, whole, active, permissions, pending, covered, consistent) = loop {
                    tries += 1;
                    let before = api.session_seq(id.clone()).await?;
                    let active = api.active_sessions().await?.contains(&id);
                    let Some((messages, whole)) = api.messages_all(id.clone()).await? else {
                        return Ok(ChildBack::Gone);
                    };
                    let pending = !api.pending_prompts(id.clone()).await?.is_empty();
                    // Active with nothing after its last idle marker: the period that marker
                    // closed is settling (OpenCode counts a session active until its cleanup is
                    // done). Not running; what it holds in its inbox comes next.
                    let (ended, open) = periods(&messages);
                    let settling = active && !ended.is_empty() && open.is_empty();
                    let active = active && !settling;
                    // Approvals: a child's requests come with its root's read-back.
                    let permissions = Vec::new();
                    let pending = pending && !active;
                    let after = api.session_seq(id.clone()).await?;
                    if before == after || tries >= SNAPSHOT_TRIES {
                        let consistent = before == after;
                        let covered = if consistent { after } else { None };
                        break (messages, whole, active, permissions, pending, covered, consistent);
                    }
                };
                // A history read only in part that doesn't reach back to the run's start would
                // leave some of this run's work out.
                let reaches = run_start(&messages)
                    .zip(since)
                    .is_some_and(|(oldest, since)| oldest <= since);
                if !whole && !reaches {
                    return Ok(ChildBack::TooLong);
                }
                // Whether one call or more named it, from the parent's history; unknown if that
                // can't be read whole.
                let parent_messages = api.messages_all(parent.clone()).await?;
                let calls = match &parent_messages {
                    Some((parent_messages, true)) => Some(calls_naming(parent_messages, &child)),
                    _ => None,
                };
                // When each call naming it was made, for its card's period.
                let prefix = if parent == root {
                    String::new()
                } else {
                    format!("{}/", parent.0)
                };
                let steps = parent_messages
                    .as_ref()
                    .map(|(m, _)| crate::mapper::call_steps(m, &child, &prefix))
                    .unwrap_or_default();
                let history = ChildHistory {
                    messages: &messages,
                    permissions: &permissions,
                    active,
                };
                let items = recover_child(&child, &cards, calls, history, since, &shown);
                let ended = crate::mapper::child_ending(&messages);
                let history = crate::mapper::child_periods(&messages);
                Ok(ChildBack::Items(ChildSnapshot {
                    items,
                    active,
                    covered,
                    consistent,
                    ended,
                    pending,
                    history,
                    steps,
                }))
            })
        };
        let _ = self.spawn(call, move |result| Input::ChildRecovered {
            child,
            revision,
            server,
            result,
        });
        self.sync_reading();
    }

    fn child_recovered(&mut self, child: String, revision: u64, server: u64, result: Result<ChildBack>) {
        let current = self.server;
        let Some(read) = self
            .children
            .get_mut(&child)
            .filter(|read| read.asked == Some(revision))
        else {
            return;
        };
        read.asked = None;
        // A call can return while its child's read is out, without naming
        // a new card. Keep live events held until a fresh read can place
        // those prompts before choosing the running child's card.
        let overtaken = matches!(&result, Ok(ChildBack::Items(snapshot)) if snapshot.active)
            && self.mapper.read_again(&child, read.clock);
        if read.revision != revision || server != current || overtaken {
            // Live work, its cards or the server changed while it was read: the answer may be
            // older than what is shown. Keep the obligation and read it again shortly.
            read.retry_at = Some(Instant::now() + STALE_READ_RETRY);
            return;
        }
        let newest = read.cards.last().map(|c| c.card.clone()).unwrap_or_default();
        let asked = read.clock;
        let since = read.since;
        match result {
            Ok(ChildBack::Items(ChildSnapshot {
                mut items,
                active,
                covered,
                consistent,
                ended,
                pending,
                history,
                steps,
            })) => {
                self.mapper.calls_made(&steps);
                // Work already shown under a call's card stays there.
                self.mapper.keep_parents(&mut items);
                // Live events it already shows are dropped when they arrive (or are released).
                if let Some(seq) = covered {
                    self.mapper.child_read_to(&child, seq);
                }
                if active || !consistent {
                    // Read again once it ends: until then its live end may be lost to a gap.
                    // Recovery: and one that kept moving under the read is read again soon, its
                    // live events going on meanwhile: that read isn't proof of where it stands.
                    if let Some(read) = self.children.get_mut(&child) {
                        read.after_end = true;
                        if consistent {
                            read.attempt = 0;
                        } else {
                            read.attempt += 1;
                            let wait = RECOVERY_RETRY.ceiling(read.attempt);
                            read.retry_at = Some(Instant::now() + wait);
                        }
                    }
                } else {
                    self.children.remove(&child);
                }
                // Its pending asks are answered in the child.
                if let Some(shared) = self.shared.upgrade() {
                    for item in &items {
                        if let BackendEventKind::Item {
                            body: TurnItemBody::ApprovalRequest { approval, .. },
                            ..
                        } = item
                        {
                            shared.remember_ask(approval.as_str(), &child);
                        }
                    }
                }
                let claims = subagents(&items);
                let recovered = Recovered {
                    items,
                    outcome: None,
                    unsettled: false,
                };
                let replayed = self.mapper.recovered(&self.id, &recovered);
                for kind in recovered.items {
                    self.emit_child(kind);
                }
                for event in replayed {
                    self.emit_child(event.kind);
                }
                // Its cards: still working, or over with how its latest period ended.
                let busy = self.period.is_some();
                let read = crate::mapper::ReadOf {
                    active,
                    pending,
                    asked,
                };
                for kind in self.mapper.child_read(&child, read, ended, &history, busy) {
                    self.emit_child(kind);
                }
                // A card that moved on while it was read is read for again.
                if !active && self.mapper.read_again(&child, asked) {
                    let card = self.mapper.card_of(&child).unwrap_or_default();
                    self.recover_children(
                        vec![Claim {
                            child: child.clone(),
                            card,
                        }],
                        since,
                    );
                }
                self.after_map();
                self.recover_children(claims, since);
            }
            Ok(ChildBack::TooLong) => {
                self.children.remove(&child);
                tracing::warn!(session = %self.id, %child, "a subagent's history is too long to read back");
                let message =
                    "This subagent's history is too long to read back after the connection dropped.".into();
                self.note_read_back(&child, &newest, ItemStatus::Completed, message);
                self.give_up_cards(&child);
            }
            Ok(ChildBack::Gone) => {
                self.children.remove(&child);
                tracing::warn!(session = %self.id, %child, "a subagent's session is gone; its work can't be read back");
                let message = "This subagent's session is gone, so its work can't be shown.".into();
                self.note_read_back(&child, &newest, ItemStatus::Completed, message);
                self.give_up_cards(&child);
            }
            Err(error) if read.attempt + 1 >= CHILD_ATTEMPTS => {
                self.children.remove(&child);
                tracing::warn!(session = %self.id, %child, %error, "gave up reading a subagent's work back");
                let message = format!("Couldn't read this subagent's work back: {error}");
                self.note_read_back(&child, &newest, ItemStatus::Failed, message);
                self.give_up_cards(&child);
            }
            Err(error) => {
                tracing::debug!(session = %self.id, %child, %error, "could not read a subagent back; will retry");
                read.attempt += 1;
                let wait = RECOVERY_RETRY.ceiling(read.attempt);
                read.retry_at = Some(Instant::now() + wait);
            }
        }
        // Its read has landed: what was held meanwhile goes on.
        if !self.children.get(&child).is_some_and(|read| !read.after_end) {
            self.release_child(&child);
        }
        self.note_recovering();
    }

    /// Subagent timers that are due: children no card claimed in time go under a stand-in, and
    /// children whose read failed or was overtaken are read again. True if anything was done.
    fn on_child_timer(&mut self, now: Instant) -> bool {
        let mut done = false;
        if self.mapper.next_deadline().is_some_and(|due| due <= now) {
            for event in self.mapper.expire(now) {
                self.emit_child(event.kind);
            }
            self.after_map();
            done = true;
        }
        if self.connected {
            let due: Vec<String> = self
                .children
                .iter()
                .filter(|(_, read)| read.retry_at.is_some_and(|at| at <= now))
                .map(|(child, _)| child.clone())
                .collect();
            done |= !due.is_empty();
            for child in due {
                self.fetch_child(&child);
            }
        }
        done
    }

    /// The next subagent timer.
    fn next_child_due(&self) -> Option<Instant> {
        let children = self
            .children
            .values()
            .filter_map(|read| read.retry_at)
            .filter(|_| self.connected)
            .min();
        [self.mapper.next_deadline(), children]
            .into_iter()
            .flatten()
            .min()
    }

    /// Steers stored in `messages` were taken: by the period they are in.
    fn taken_steers(&mut self, messages: &[Value]) {
        let stored = |id: &str| {
            messages
                .iter()
                .any(|m| m.get("id").and_then(Value::as_str) == Some(id))
        };
        let taken: Vec<String> = self
            .steers
            .iter()
            .filter(|steer| stored(&steer.id))
            .map(|steer| steer.id.clone())
            .collect();
        self.steers.retain(|steer| !taken.contains(&steer.id));
        self.replays.retain(|(_, id, _)| !taken.contains(id));
    }

    // --- timers -----------------------------------------------------------------------------

    /// After every input: handles held events once read back, sends a Stop that is due, sends what
    /// may go out, starts the read-back owed.
    fn advance(&mut self) {
        // Approvals: requests whose work ended without saying whether they went with it.
        for key in self.mapper.requests().take_unsure() {
            self.verify(&key);
        }
        if self.owed.is_none() && std::mem::take(&mut self.held) {
            let mark = std::mem::take(&mut self.held_mark);
            let taken = self
                .shared
                .upgrade()
                .and_then(|shared| shared.held.take(&self.held_key()))
                .unwrap_or_default();
            if taken.dropped > 0 {
                // Too much to hold: some were dropped, so none can be handled in order. Read the
                // session again; what comes meanwhile is held for that read.
                tracing::warn!(session = %self.id, dropped = taken.dropped, "dropped events held for a read-back; reading again");
                self.owe();
            } else {
                for (event, at) in taken.events {
                    // What the read covered of requests and subagents' work, it read as it stood.
                    if at <= mark
                        && matches!(
                            kind_of(&event),
                            "permission.asked" | "form.created" | crate::requests::SUBAGENT_STARTED
                        )
                    {
                        continue;
                    }
                    self.attribute(&event, true);
                }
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
            PromptPhase::Waiting {
                until,
                preparing: false,
                ..
            } => Some(until),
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
        let evict = (!self.working()).then(|| self.idle_since + self.evict_after);
        let children = self.next_child_due();
        [waiting, prompt_orphan, period_orphan, recovery, evict, children]
            .into_iter()
            .flatten()
            .min()
    }

    /// Handles what is due. True when the task should end.
    fn on_timer(&mut self, inputs: &mpsc::Receiver<Input>) -> bool {
        let now = Instant::now();
        if self.on_child_timer(now) {
            return false;
        }
        if let Some(prompt) = self.prompt.as_mut()
            && let PromptPhase::Waiting {
                until,
                preparing: false,
                ..
            } = prompt.phase
            && until <= now
        {
            // Never sent: no run to end. The caller reports the failure.
            let why = if self.quarantine == Quarantine::Unanswered {
                "OpenCode never answered a Stop in this session, which may still land; FTLL sends \
                 nothing more here until OpenCode restarts, which FTLL does once nothing else runs \
                 on it"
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
            // No server said how it ended in time, nor whether it took what was steered into it.
            for steer in std::mem::take(&mut self.steers) {
                self.not_taken(steer.id, false, IN_DOUBT);
            }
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
            // A period held undecided for it is OpenCode's own.
            self.decide_backend();
            return false;
        }
        if let Some(owed) = self.owed.as_mut()
            && let Recovery::RetryAt(at) = owed.state
            && at <= now
        {
            owed.state = Recovery::Pending;
            return false;
        }
        if !self.working()
            && self.mapper.requests_ref().obligations()
            && self.idle_since + self.evict_after <= now
        {
            // Approvals: kept for a request waiting or a subagent working, and idle that long:
            // read back what still waits and works, in case the news that it ended was missed.
            self.owe();
            self.idle_since = now;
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

/// Whether `kind` is an approval or question item.
fn is_request(kind: &BackendEventKind) -> bool {
    matches!(kind, BackendEventKind::Item { body, .. } if body.request().is_some())
}

/// Recovery (S2, from the transcript review): the session task driven directly, with read answers
/// handed in by the test.
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn task() -> (Session, Arc<Shared>, mpsc::UnboundedReceiver<BackendEvent>) {
        let (sink, events) = mpsc::unbounded_channel();
        let api = Arc::new(Client::new("http://127.0.0.1:1".into(), "x"));
        let options = Options {
            wait_limit: Duration::from_secs(30),
            evict_after: Duration::from_secs(300),
            inbox: 64,
        };
        let shared = Arc::new(Shared::with_api(api, sink, options));
        shared.connected.send_replace(true);
        let (inbox, _inputs) = mpsc::channel(64);
        let id = SessionId("root".into());
        let mut task = Session::new(&shared, &id, Mark::default(), inbox.downgrade());
        // The channel lives as long as the test: answers posted to it are never read.
        std::mem::forget(inbox);
        task.connected = true;
        (task, shared, events)
    }

    #[test]
    fn switching_models_on_restart_is_not_a_dead_run() {
        let (mut task, _shared, mut events) = task();
        task.mark.cursor = Some(String::new());
        task.died_at = Some(10.0);
        let (done, mut answer) = oneshot::channel();
        task.send(
            new_run(),
            Work::Prompt {
                id: "next".into(),
                prompt: "hello".into(),
            },
            done,
        );
        task.apply(
            Snapshot {
                seq: Some(2),
                active: false,
                messages: vec![json!({"id":"switch", "type":"model-switched", "time":{"created":11}})],
                whole: true,
                inbox: Vec::new(),
                title: None,
                requests: None,
                replayed: Vec::new(),
            },
            false,
            1,
        );
        assert!(matches!(
            answer.try_recv(),
            Err(oneshot::error::TryRecvError::Empty)
        ));
        assert!(task.may_dispatch());
        assert_eq!(task.mark.cursor.as_deref(), Some("switch"));
        while let Ok(event) = events.try_recv() {
            assert!(
                matches!(event.kind, BackendEventKind::Checkpoint { .. }),
                "{event:?}"
            );
        }
    }

    /// Folds what `events` show of item `key` into `shown`, as a client does.
    fn fold(events: &mut mpsc::UnboundedReceiver<BackendEvent>, key: &str, shown: &mut String) {
        while let Ok(event) = events.try_recv() {
            match event.kind {
                BackendEventKind::Item {
                    key: at,
                    body: TurnItemBody::AssistantMessage { text, .. },
                    ..
                } if at == key => *shown = text,
                BackendEventKind::TextDelta { key: at, text } if at == key => shown.push_str(&text),
                _ => {}
            }
        }
    }

    fn snapshot(text: &str, active: bool, consistent: bool) -> ChildBack {
        ChildBack::Items(ChildSnapshot {
            items: vec![BackendEventKind::Item {
                key: "child/text:m:0".into(),
                status: if active {
                    ItemStatus::Running
                } else {
                    ItemStatus::Completed
                },
                body: TurnItemBody::AssistantMessage {
                    text: text.into(),
                    streaming: active,
                },
                parent: Some("tool:first".into()),
            }],
            active,
            covered: consistent.then_some(99),
            consistent,
            ended: None,
            pending: false,
            history: Vec::new(),
            steps: Vec::new(),
        })
    }

    /// A child under a card, read once while it ran: waiting to be read again after its end.
    fn reading_child(task: &mut Session) {
        let card = BackendEventKind::Item {
            key: "tool:first".into(),
            status: ItemStatus::Running,
            body: TurnItemBody::Subagent {
                session: "child".into(),
                agent: "explore".into(),
                description: "work".into(),
                prompt: String::new(),
                result: None,
            },
            parent: None,
        };
        let recovered = Recovered {
            items: vec![card],
            outcome: None,
            unsettled: false,
        };
        task.mapper.recovered(&task.id, &recovered);
        task.children.insert(
            "child".into(),
            ChildRead {
                cards: vec![Claim {
                    child: "child".into(),
                    card: "tool:first".into(),
                }],
                since: None,
                revision: 0,
                asked: None,
                attempt: 0,
                retry_at: None,
                after_end: true,
                clock: 0,
            },
        );
    }

    /// A second read of a child, asked after a gap while the first read had left it running, can
    /// come back older than live text that arrives meanwhile. That text waits for the read, so
    /// what shows never goes backwards, and the text's end brings all of it.
    #[tokio::test]
    async fn a_second_child_read_never_takes_back_newer_live_text() {
        let (mut task, _shared, mut events) = task();
        let key = "child/text:m:0";
        let mut shown = String::new();
        let mut seen = Vec::new();
        let mut look = |task: &mut Session, shown: &mut String| {
            task.flush();
            fold(&mut events, key, shown);
            seen.push(shown.clone());
        };
        reading_child(&mut task);
        task.live(json!({"type":"session.text.started","durable":{"seq":99},"data":{"sessionID":"child","assistantMessageID":"m","ordinal":0}}));
        task.live(json!({"type":"session.text.delta","data":{"sessionID":"child","assistantMessageID":"m","ordinal":0,"delta":"old"}}));
        look(&mut task, &mut shown);
        // A gap: the child is read again. Its text grows live before the read's answer, which
        // was taken at "old".
        task.handle(Input::Connected);
        let asked = task.children["child"].asked.expect("read again");
        task.live(json!({"type":"session.text.delta","data":{"sessionID":"child","assistantMessageID":"m","ordinal":0,"delta":" fresh"}}));
        look(&mut task, &mut shown);
        task.child_recovered(
            "child".into(),
            asked,
            task.server,
            Ok(snapshot("old", true, true)),
        );
        look(&mut task, &mut shown);
        task.live(json!({"type":"session.text.ended","durable":{"seq":100},"data":{"sessionID":"child","assistantMessageID":"m","ordinal":0,"text":"old fresh"}}));
        look(&mut task, &mut shown);
        for pair in seen.windows(2) {
            assert!(pair[1].starts_with(pair[0].as_str()), "went back: {seen:?}");
        }
        assert_eq!(shown, "old fresh", "{seen:?}");
    }

    /// A child that kept moving under every bracket of its read is shown as read, but the read
    /// isn't taken as final: it is read again, though the read said it was over.
    #[tokio::test]
    async fn an_inconsistent_child_read_is_read_again() {
        let (mut task, _shared, _events) = task();
        reading_child(&mut task);
        task.fetch_child("child");
        let asked = task.children["child"].asked.unwrap();
        task.child_recovered(
            "child".into(),
            asked,
            task.server,
            Ok(snapshot("done", false, false)),
        );
        let read = task.children.get("child").expect("still owed a read");
        assert!(read.retry_at.is_some() && read.asked.is_none());
    }

    /// Events held for the root's read-back, its children's included, are held under the
    /// backend's one budget, which counts them.
    #[tokio::test]
    async fn events_held_for_a_read_back_obey_the_one_budget() {
        let (mut task, shared, _events) = task();
        task.owe();
        for n in 0..3 {
            task.live(json!({"type":"session.text.ended","data":{"sessionID":"child","assistantMessageID":format!("m{n}"),"text":"x".repeat(3_500_000)}}));
        }
        let held = shared.held.bytes();
        assert!(held > 0, "counted");
        assert!(held <= crate::held::SESSION_BYTES, "{held} bytes held");
        // Some were dropped to stay within it: once the read lands, the session is read again.
        task.owed = None;
        task.advance();
        assert!(task.owed.is_some(), "read again, none handled out of order");
        assert_eq!(shared.held.bytes(), 0);
    }
}
