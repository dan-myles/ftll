//! A deterministic OpenCode 2.4.6, as plain `opencode serve` runs it: sessions, busy periods that
//! take prompts, write text, run tools and ask permission, the event stream, and the HTTP API, all
//! in process and driven by the simulation's seed.
//!
//! What it models, from OpenCode's source, because each has broken FTLL before:
//! - A busy period (an "execution") runs from `session.execution.started` to one terminal event. It
//!   is a series of model steps, each with its own assistant message. Prompts wait in the session's
//!   durable inbox (`session.inbox.enqueued`) and are taken (`session.inbox.delivered`) only where
//!   a step begins; the period goes on while its inbox holds input. A step can fail, ending the
//!   period as failed. A rejected ask fails its tool, with FTLL's feedback, and the model goes on
//!   (OpenCode's `CorrectedError`); it rejects the asks waiting from the same message too. FTLL's
//!   client sends "once" for an "always allow" (Approvals).
//! - After its terminal event a period settles: the session still counts as active, and nothing
//!   durable marks the end of settling. A prompt admitted meanwhile (or one an interrupt resumes)
//!   starts the next period once it has settled.
//! - Admission is idempotent by prompt id and wakes the session: an idle session starts a period.
//!   OpenCode's own wake-ups (finished background work) go through the inbox the same way.
//! - Lifecycle events carry no ids. Durable events carry a per-session `durable.seq`; text deltas
//!   and permission events are ephemeral. The session's log (on plain `serve`) reports only its
//!   current sequence number.
//! - An interrupt stops whatever the session is running when it arrives (a period settling has
//!   nothing to stop), and answers before the period's end is published; pending prompts then go
//!   on (`resume`). Withdrawing a prompt (`DELETE .../inbox/{id}`) answers 204 whether or not it
//!   was still pending.
//! - Permission asks come from a step's tools, naming the step's message, or are made on their
//!   own (`POST /session/{id}/permission`), naming none.
//! - Requests take a while, both ways: the effect lands after the first delay and the answer after
//!   the second, so answers come back out of order and reads go stale. FTLL gives up on a read
//!   after its request deadline, though the server may still serve it; it never gives up on a
//!   request with an effect (a prompt, an interrupt, a withdrawal), so those answer or die with
//!   their server.
//! - OpenCode stores a change before it publishes the event for it (`outbox`).
//! - The stream drops and comes back; what is published meanwhile is lost.
//! - The server dies and a new one starts. Plain `serve` resumes nothing: what was running stops
//!   without an idle marker, and asks die with it. Stored messages, sequence numbers and the inbox
//!   survive, and nothing wakes the session for what the inbox still holds.
//!
//! - Subagents (transcript), as OpenCode 2.4.6's `subagent` tool runs them: a call names a child
//!   (a new one, made with `session.created` and its parent, or an existing one to follow up), in
//!   steps with yields between: its progress names the child (`metadata.sessionID`, ephemeral), its
//!   prompt is admitted to the child's inbox (taken at the running period's next step, or waiting
//!   for the call to start it), the call starts the child unless it runs, and it returns at once.
//!   The child works in the background, past the call and past its parent's period, with its own
//!   sequence numbers. After each of its periods ends it reports to its parent (a synthetic inbox
//!   entry with `metadata.source` "subagent" and its `childID`), which wakes the parent.
//! - Shells (transcript): a tool runs as a shell (`shell.created`, `shell.exited`) whose output
//!   grows while it runs and can be read from a cursor.
//!
//! It also checks what only the server can see: no prompt goes out while an interrupt for that
//! session is unanswered, and no shell reader keeps reading a server that is gone.
//!
//! Composer: every message taken into a period is counted, in order, for the exactly-once and
//! order checks, and a prompt meant to start a run that lands on a busy session whose period FTLL
//! had been told of is a violation.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ftll_backend::{BackendError, Result, SessionId};
use ftll_opencode::api::{Api, Call};
use ftll_opencode::routes::Lookup;
use ftll_protocol::{ApprovalDecision, ApprovalId};
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};

use crate::simulation::rng::Rng;

/// When FTLL gives up on a read. (Its real deadline is longer; what matters is that the answer
/// comes after it, or not at all.)
const READ_DEADLINE: Duration = Duration::from_secs(3);

/// What reaches the session tasks, in order: what the stream reader and the supervisor say.
pub enum Frame {
    Event(Value),
    Up,
    Down,
    ServerDown,
    ServerUp(Arc<dyn Api>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ending {
    Completed,
    /// An interrupt stopped it.
    Interrupted,
    /// A model step failed.
    Failed,
    /// Its server died.
    Killed,
}

#[derive(Debug, Clone)]
enum Step {
    TextStart,
    Delta(String),
    TextEnd,
    ToolStart {
        id: String,
        command: String,
    },
    /// Asks permission for the tool: `action` on its command, offering `save` patterns for
    /// "always allow".
    Ask {
        id: String,
        command: String,
        action: String,
        save: Vec<String>,
    },
    ToolDone {
        id: String,
    },
    /// More output of a running shell.
    ShellChunk {
        id: String,
        piece: String,
    },
    /// A `subagent` call: its input, naming a child to follow up or none for a new one.
    SubagentCall {
        id: String,
    },
    /// The call's child exists (made now if new) and its progress names it.
    SubagentProgress {
        id: String,
    },
    /// The call's prompt is admitted to the child: taken at its running period's next step, or
    /// waiting for the call to start it.
    SubagentPrompt {
        id: String,
    },
    /// The call starts its child's period, unless one runs already.
    SubagentStart {
        id: String,
    },
    /// The call returns: the child works on in the background.
    SubagentDone {
        id: String,
    },
}

/// One busy period of a session.
#[derive(Debug)]
pub struct Execution {
    pub session: String,
    /// The texts of the prompts it took, in order.
    pub prompts: Vec<String>,
    /// Its model steps' messages, in order.
    pub assistants: Vec<String>,
    /// Model steps still to come.
    plan: VecDeque<Vec<Step>>,
    /// What is left of the step going.
    step: VecDeque<Step>,
    in_step: bool,
    /// It took something (a prompt or a notice): with nothing, it ends at once.
    took: bool,
    /// Its next model step fails as it begins.
    fail_next: bool,
    pub final_text: String,
    /// Tool id, command, and whether it finished.
    pub tools: Vec<(String, String, bool)>,
    /// Permission ids asked, and whether they were answered.
    pub asks: Vec<(String, bool)>,
    /// It asked before it took a prompt: FTLL showed it as OpenCode's own by then, so the user's
    /// run joins it rather than being it.
    pub asked_first: bool,
    blocked: Option<String>,
    pub ending: Option<Ending>,
    /// Done settling: the session no longer counts it as active.
    pub settled: bool,
    /// Its `session.execution.started` went out on the stream, as announcement number `n`.
    announced: Option<u64>,
    /// Its announcement may have been lost with the stream before FTLL read it.
    unheard: bool,
    /// What it took first wasn't a user's prompt: OpenCode's own work, which may take one of
    /// FTLL's later.
    pub self_started: bool,
    /// Composer: killed when the satellite restarted, taking its server with it. The daemon that heard
    /// of it is gone, so how it ended is known only if a replay finds it.
    pub restart_killed: bool,
    /// Composer: it existed when the satellite restarted, so the new daemon learns of it only from a replay
    /// of its message that went out.
    pub before_restart: bool,
    /// Transcript: a child session's period.
    pub child: bool,
    /// Approvals: asks by id, with the tool each asked for.
    ask_tools: BTreeMap<String, String>,
    /// Approvals: tools whose ask was rejected: they fail, and the model goes on.
    pub rejected: BTreeSet<String>,
}

/// Transcript: one `subagent` call.
#[derive(Debug, Clone)]
pub struct SubagentCall {
    /// The execution that made it.
    pub caller: usize,
    pub child: String,
    /// A follow-up to a child that existed. Read only through `Debug`, in a failing seed's trace;
    /// in the merged test binary, rustc's dead-code pass sees that.
    #[expect(dead_code, reason = "read only through `Debug`, in a failing seed's trace")]
    pub followup: bool,
    /// Its prompt's inbox id, once admitted to the child.
    pub prompt: Option<String>,
    /// The child's period that took its prompt.
    pub served_by: Option<usize>,
    /// The child's period running when its progress named the child.
    pub bound_during: Option<usize>,
    /// How many periods had started (in any session) when its progress named the child.
    pub named_at: Option<usize>,
    /// When its progress named the child, and its prompt was admitted, on the world's clock.
    pub named: Option<u64>,
    pub admitted: Option<u64>,
    /// It returned (its tool succeeded).
    pub done: bool,
    /// Its prompt was taken only after its caller's period ended (a later period of the child
    /// took what the call left in its inbox).
    pub late: bool,
}

/// Transcript: a child's report to its parent, waiting to be delivered after its period's end.
#[derive(Debug, Clone)]
struct Report {
    parent: String,
    child: String,
    state: &'static str,
    text: String,
}

/// Transcript: a running (or finished) shell.
struct Shell {
    output: String,
}

impl Execution {
    pub fn output(command: &str) -> String {
        format!("ran {command}")
    }

    fn assistant(&self) -> Option<&String> {
        self.assistants.last()
    }
}

/// An inbox entry: a prompt, or one of OpenCode's own notices.
#[derive(Debug, Clone)]
struct Entry {
    id: String,
    text: String,
    user: bool,
    /// Transcript: the subagent call that sent it.
    call: Option<String>,
}

#[derive(Default)]
struct Session {
    /// Oldest first.
    messages: Vec<Value>,
    /// The period occupying the session, settling included.
    running: Option<usize>,
    permissions: Vec<Value>,
    /// Durable: survives the server.
    inbox: VecDeque<Entry>,
    /// A wake came while a period occupied the session: the next one starts once it settles.
    wake: bool,
    /// The durable event sequence number.
    seq: u64,
    /// A period ran on the current server: background work it left can wake the session. (A
    /// restarted server has none: jobs die with their server.)
    woken: bool,
    pub title: Option<String>,
    /// Transcript: the session that started it, for a child session.
    parent: Option<String>,
}

/// Where a held request waits.
#[derive(Debug, Clone, Copy)]
pub enum Hold {
    /// Before its effect: an interrupt the server hasn't acted on yet.
    Interrupts,
    /// After its snapshot: a read-back answer still on its way.
    Messages,
}

pub struct World {
    pub rng: Rng,
    /// Random request delays; off for scripted scenarios, which time things themselves.
    pub jitter: bool,
    pub epoch: u64,
    pub server_up: bool,
    pub stream_up: bool,
    next_id: u64,
    sessions: BTreeMap<String, Session>,
    pub executions: Vec<Execution>,
    /// Asks made on their own: id, session, and whether they were answered.
    pub standalone: Vec<(String, String, bool)>,
    /// Stored, not yet published.
    outbox: VecDeque<Value>,
    frames: mpsc::UnboundedSender<Frame>,
    /// Interrupts sent and not yet answered, by session and the server they went to: one to a
    /// server that died (with the satellite, say) is moot.
    interrupts_out: BTreeMap<(String, u64), u32>,
    hold_interrupts: watch::Sender<bool>,
    hold_messages: watch::Sender<bool>,
    pub violations: Vec<String>,
    pub trace: Vec<String>,
    /// For scripted scenarios: every execution runs this many tools first, with no asks.
    pub fixed_tools: Option<u64>,
    /// For scripted scenarios: with `fixed_tools`, each tool asks permission first.
    pub fixed_asks: bool,
    /// Prompts withdrawn before a period took them, by text.
    pub withdrawn: BTreeSet<String>,
    /// Approvals: every permission reply the server took, by request id.
    pub replies: BTreeMap<String, ApprovalDecision>,
    /// Approvals: the server each reply went to, by request id.
    pub reply_servers: BTreeMap<String, u64>,
    /// Approvals: requests OpenCode rejected with a sibling the user rejected.
    pub batch_rejected: BTreeSet<String>,
    /// Approvals: the answer OpenCode applied to each request.
    pub applied: BTreeMap<String, ApprovalDecision>,
    /// Approvals: replies OpenCode refused because the request was already answered (one whose
    /// answer was lost with its server, say).
    pub refused: BTreeSet<String>,
    /// Approvals: replies that landed after FTLL gave up on them.
    pub late_replies: BTreeSet<String>,
    /// A request FTLL gave up on is landing now.
    landing_late: bool,
    /// Title writes FTLL made, per session.
    pub title_writes: BTreeMap<String, u64>,
    // Transcript
    /// For scripted scenarios: each root period first calls a subagent, reusing a child of its
    /// session if `true` and there is one.
    pub fixed_subagent: Option<bool>,
    shells: BTreeMap<String, Shell>,
    /// Shell output reads so far.
    pub shell_reads: u64,
    /// When the current server replaced the last one.
    replaced_at: Option<tokio::time::Instant>,
    /// Child sessions made so far.
    children: u64,
    /// Calls to the server not answered yet.
    pub in_flight: usize,
    /// Subagent calls, by call id.
    pub calls: BTreeMap<String, SubagentCall>,
    /// Children's reports waiting to reach their parents.
    reports: VecDeque<Report>,
    /// Composer: how many times each message (by text) was taken into a period.
    pub taken: BTreeMap<String, u32>,
    /// Prompts the server recognized by id on a later send, by text.
    pub replayed: BTreeSet<String>,
    /// The order messages were taken in, per session.
    pub taken_order: BTreeMap<String, Vec<String>>,
    /// Starts sent while a period FTLL had been told of was open, by text and session.
    pub starts_into_open: Vec<(String, String)>,
    /// Periods announced on the stream so far, and how many of them FTLL has surely read: every
    /// task that could run has run since (see `Sim::taken_in`). One announced later may still be
    /// on its way to the session's task, which may decide on a start before reading it.
    announcements: u64,
    pub read_through: u64,
}

pub type Shared = Arc<Mutex<World>>;

pub fn lock(world: &Shared) -> MutexGuard<'_, World> {
    world.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The feedback FTLL's reject carries, as the tool's error.
const REJECTED: &str = "The user rejected this.";

/// Events OpenCode doesn't keep.
fn ephemeral(kind: &str) -> bool {
    matches!(
        kind,
        "session.text.delta" | "permission.asked" | "permission.replied" | "session.tool.progress"
    )
}

impl World {
    pub fn new(seed: u64, jitter: bool, sessions: &[SessionId]) -> (Shared, mpsc::UnboundedReceiver<Frame>) {
        let (frames, receiver) = mpsc::unbounded_channel();
        let world = World {
            rng: Rng::new(seed),
            jitter,
            epoch: 0,
            server_up: true,
            stream_up: false,
            next_id: 0,
            sessions: sessions
                .iter()
                .map(|s| (s.0.clone(), Session::default()))
                .collect(),
            executions: Vec::new(),
            standalone: Vec::new(),
            outbox: VecDeque::new(),
            frames,
            interrupts_out: BTreeMap::new(),
            title_writes: BTreeMap::new(),
            hold_interrupts: watch::channel(false).0,
            hold_messages: watch::channel(false).0,
            violations: Vec::new(),
            trace: Vec::new(),
            fixed_tools: None,
            fixed_asks: false,
            withdrawn: BTreeSet::new(),
            replies: BTreeMap::new(),
            reply_servers: BTreeMap::new(),
            batch_rejected: BTreeSet::new(),
            applied: BTreeMap::new(),
            refused: BTreeSet::new(),
            late_replies: BTreeSet::new(),
            landing_late: false,
            fixed_subagent: None,
            shells: BTreeMap::new(),
            shell_reads: 0,
            replaced_at: None,
            children: 0,
            in_flight: 0,
            calls: BTreeMap::new(),
            reports: VecDeque::new(),
            taken: BTreeMap::new(),
            replayed: BTreeSet::new(),
            taken_order: BTreeMap::new(),
            starts_into_open: Vec::new(),
            announcements: 0,
            read_through: 0,
        };
        (Arc::new(Mutex::new(world)), receiver)
    }

    pub fn api(world: &Shared) -> Arc<dyn Api> {
        let epoch = lock(world).epoch;
        Arc::new(Server {
            world: world.clone(),
            epoch,
        })
    }

    fn id(&mut self, prefix: &str) -> String {
        self.next_id += 1;
        format!("{prefix}_{:08}", self.next_id)
    }

    fn now(&self) -> u64 {
        self.next_id
    }

    /// Approvals: whether FTLL couldn't tell a reply went: its server has since died, or it
    /// landed after FTLL gave up on it.
    pub fn reply_lost(&self, approval: &str) -> bool {
        self.late_replies.contains(approval)
            || self
                .reply_servers
                .get(approval)
                .is_some_and(|epoch| *epoch != self.epoch)
    }

    fn serves(&self, epoch: u64) -> bool {
        self.server_up && self.epoch == epoch
    }

    fn delays(&mut self) -> (Duration, Duration) {
        if !self.jitter {
            return (Duration::from_millis(1), Duration::from_millis(1));
        }
        let mut one = || {
            let ms = match self.rng.weighted(&[60, 30, 10]) {
                0 => self.rng.below(20),
                1 => 20 + self.rng.below(180),
                _ => 200 + self.rng.below(1800),
            };
            Duration::from_millis(ms)
        };
        (one(), one())
    }

    /// Whether a read is answered only after FTLL gave up on it.
    fn read_times_out(&mut self) -> bool {
        self.jitter && self.rng.below(200) == 0
    }

    /// Commits an event: durable ones get the session's next sequence number.
    fn publish(&mut self, kind: &str, data: Value) {
        let session = data["sessionID"].as_str().unwrap_or_default().to_owned();
        let mut event = json!({ "type": kind, "data": data });
        if !ephemeral(kind)
            && let Some(state) = self.sessions.get_mut(&session)
        {
            state.seq += 1;
            event["durable"] = json!({ "aggregateID": session, "seq": state.seq });
        }
        self.outbox.push_back(event);
    }

    fn state(&mut self, session: &str) -> &mut Session {
        self.sessions.get_mut(session).expect("a known session")
    }

    // --- what the simulation does to the server ---------------------------------------------

    /// Publishes up to `n` stored events; with no stream they are lost.
    pub fn flush(&mut self, n: usize) {
        for _ in 0..n {
            let Some(event) = self.outbox.pop_front() else {
                return;
            };
            if self.stream_up {
                if event["type"] == "session.execution.started"
                    && let Some(session) = event["data"]["sessionID"].as_str()
                    && let Some(execution) = self
                        .executions
                        .iter_mut()
                        .find(|e| e.session == session && e.announced.is_none())
                {
                    self.announcements += 1;
                    execution.announced = Some(self.announcements);
                }
                let _ = self.frames.send(Frame::Event(event));
            }
        }
    }

    /// Everything announced so far has been read: the backend went idle since, with no call to the
    /// server waiting on an answer (routing holds a child's events while it looks its root up).
    pub fn read_all(&mut self) {
        if self.in_flight == 0 {
            self.read_through = self.announcements;
        }
    }

    pub fn outbox_len(&self) -> usize {
        self.outbox.len()
    }

    pub fn outbox_empty(&self) -> bool {
        self.outbox.is_empty()
    }

    pub fn stream_down(&mut self) {
        if self.stream_up {
            self.trace.push("stream down".into());
            self.stream_up = false;
            // A period announced since FTLL last surely read the stream may be lost with it: FTLL
            // learns of it from its read-back instead, so it no longer counts as known.
            let read = self.read_through;
            for execution in &mut self.executions {
                if execution.announced.is_some_and(|n| n > read) {
                    execution.unheard = true;
                }
            }
            let _ = self.frames.send(Frame::Down);
        }
    }

    pub fn stream_up(&mut self) {
        if self.server_up && !self.stream_up {
            self.trace.push("stream up".into());
            self.stream_up = true;
            let _ = self.frames.send(Frame::Up);
        }
    }

    pub fn server_down(&mut self) {
        if !self.server_up {
            return;
        }
        self.trace.push("server down".into());
        self.server_up = false;
        self.epoch += 1;
        self.outbox.clear();
        // Shells die with their server, and reports not yet delivered with them.
        self.shells.clear();
        self.reports.clear();
        for session in self.sessions.values_mut() {
            if let Some(index) = session.running.take() {
                let execution = &mut self.executions[index];
                if execution.ending.is_none() {
                    execution.ending = Some(Ending::Killed);
                }
                execution.settled = true;
                execution.blocked = None;
            }
            // Process state dies; the inbox is durable, and nothing wakes the session for it.
            session.permissions.clear();
            session.wake = false;
            session.woken = false;
        }
        let _ = self.frames.send(Frame::ServerDown);
        if self.stream_up {
            self.stream_up = false;
            let _ = self.frames.send(Frame::Down);
        }
    }

    pub fn server_up(world: &Shared) {
        let api = {
            let mut w = lock(world);
            if w.server_up {
                return;
            }
            w.trace.push("server up".into());
            w.server_up = true;
            w.replaced_at = Some(tokio::time::Instant::now());
            drop(w);
            World::api(world)
        };
        let _ = lock(world).frames.send(Frame::ServerUp(api));
    }

    pub fn hold(&mut self, hold: Hold, on: bool) {
        match hold {
            Hold::Interrupts => self.hold_interrupts.send_replace(on),
            Hold::Messages => self.hold_messages.send_replace(on),
        };
    }

    /// Selecting a model writes history even in an idle session.
    pub fn select_model(&mut self, session: &str) {
        let id = self.id("msg");
        let now = self.now();
        let model = json!({"providerID": "gateway", "id": "next"});
        self.state(session).messages.push(json!({
            "id": id, "type": "model-switched", "time": {"created": now}, "model": model
        }));
        self.publish(
            "session.model.selected",
            json!({"sessionID": session, "model": model}),
        );
    }

    /// OpenCode renames `session` (it titles sessions after their first exchanges).
    pub fn rename(&mut self, session: &str) {
        if !self.server_up {
            return;
        }
        let title = self.id("title");
        let Some(state) = self.sessions.get_mut(session) else {
            return;
        };
        state.title = Some(title.clone());
        self.trace.push(format!("{session} renamed {title}"));
        self.publish("session.renamed", json!({ "sessionID": session, "title": title }));
    }

    /// FTLL sets the session's title (`PATCH /session/{id}`); OpenCode publishes the change.
    fn set_title(&mut self, session: &str, title: String) -> Result<()> {
        let state = self
            .sessions
            .get_mut(session)
            .ok_or_else(|| BackendError::Other("no such session".into()))?;
        state.title = Some(title.clone());
        *self.title_writes.entry(session.to_owned()).or_default() += 1;
        self.trace.push(format!("{session} titled {title:?} by FTLL"));
        self.publish("session.renamed", json!({ "sessionID": session, "title": title }));
        Ok(())
    }

    /// Each session's title, by session id.
    pub fn titles(&self) -> BTreeMap<String, Option<String>> {
        self.sessions
            .iter()
            .map(|(id, s)| (id.clone(), s.title.clone()))
            .collect()
    }

    /// Periods occupying their sessions, settling ones included.
    pub fn running(&self) -> Vec<usize> {
        self.sessions.values().filter_map(|s| s.running).collect()
    }

    /// Whether execution `index` waits for a permission.
    pub fn blocked(&self, index: usize) -> bool {
        self.executions[index].blocked.is_some()
    }

    /// Runs every child session's period until it ends or waits for a permission.
    pub fn finish_children(&mut self) {
        for _ in 0..400 {
            let Some(index) = self.running().into_iter().find(|i| {
                self.executions[*i].child
                    && !self.executions[*i].settled
                    && self.executions[*i].blocked.is_none()
            }) else {
                return;
            };
            self.advance(index);
        }
    }

    /// No child's report waits to reach its parent.
    pub fn reports_idle(&self) -> bool {
        self.reports.is_empty()
    }

    /// Whether call `id` named its child side by side with another call naming the same child:
    /// each named it before the other's prompt was admitted. Admitted prompts carry no call id, so
    /// FTLL pairs them with calls by order of naming, and these two may swap (a known limit).
    pub fn paired_by_order(&self, id: &str) -> bool {
        let Some(call) = self.calls.get(id) else {
            return false;
        };
        let (Some(named), Some(admitted)) = (call.named, call.admitted) else {
            return false;
        };
        self.calls.iter().any(|(other_id, other)| {
            other_id != id
                && other.child == call.child
                && other.named.is_some_and(|n| n < admitted)
                && other.admitted.is_some_and(|a| a > named)
        })
    }

    /// Whether `session` has a period going (not just settling).
    pub fn runs(&self, session: &str) -> bool {
        self.sessions
            .get(session)
            .and_then(|s| s.running)
            .is_some_and(|index| self.executions[index].ending.is_none())
    }

    /// Whether `child` holds prompt `id` in its inbox, not yet taken.
    pub fn waiting(&self, child: &str, id: &str) -> bool {
        self.sessions
            .get(child)
            .is_some_and(|state| state.inbox.iter().any(|entry| entry.id == id))
    }

    pub fn session_of(&self, index: usize) -> &str {
        &self.executions[index].session
    }

    /// Prompts still in an inbox, by text: admitted and never taken or withdrawn.
    pub fn inbox_prompts(&self) -> Vec<String> {
        self.sessions
            .values()
            .filter(|s| s.parent.is_none())
            .flat_map(|s| s.inbox.iter())
            .filter(|entry| entry.user && entry.call.is_none())
            .map(|entry| entry.text.clone())
            .collect()
    }

    /// OpenCode wakes itself in `session` (finished background work, say): its notice goes through
    /// the inbox like a prompt, into the period going or a new one.
    pub fn self_start(&mut self, session: &str) {
        if !self.server_up || !self.sessions.get(session).is_some_and(|s| s.woken) {
            return;
        }
        let id = self.id("msg");
        self.trace.push(format!("wake in {session}"));
        self.admit(
            session,
            Entry {
                id,
                text: "a background task finished".into(),
                user: false,
                call: None,
            },
        );
    }

    /// OpenCode asks permission in `session` on its own, outside any period's tools.
    pub fn standalone_ask(&mut self, session: &str) {
        if !self.server_up {
            return;
        }
        let id = self.id("per");
        let request = json!({
            "id": id, "sessionID": session, "action": "shell", "resources": [format!("cmd-{id}")],
            "save": ["cmd-*"]
        });
        self.trace.push(format!("standalone ask {id} in {session}"));
        self.state(session).permissions.push(request.clone());
        self.standalone.push((id, session.to_owned(), false));
        self.publish("permission.asked", request);
    }

    /// The next model step of the period going in `session` fails as it begins.
    pub fn fail_next_step(&mut self, session: &str) {
        if let Some(index) = self.sessions.get(session).and_then(|s| s.running)
            && self.executions[index].ending.is_none()
        {
            self.executions[index].fail_next = true;
        }
    }

    /// Admits an inbox entry and wakes the session.
    fn admit(&mut self, session: &str, entry: Entry) {
        self.publish(
            "session.inbox.enqueued",
            json!({ "sessionID": session, "inboxID": entry.id }),
        );
        self.state(session).inbox.push_back(entry);
        self.wake(session);
    }

    /// The coordinator's doorbell: an idle session starts a period; an occupied one starts the
    /// next once this one settles (a period still running takes the input at its next step).
    fn wake(&mut self, session: &str) {
        let state = self.state(session);
        if state.running.is_some() {
            state.wake = true;
        } else {
            self.start(session);
        }
    }

    fn plan(&mut self, index: usize) -> VecDeque<Vec<Step>> {
        let session = self.executions[index].session.clone();
        // Fixed width, so no reply's start is another's.
        let final_text = format!("[{index:05}] reply in {session}");
        let mut text = vec![Step::TextStart];
        let mut rest = final_text.as_str();
        while !rest.is_empty() {
            let take = (1 + self.rng.index(8)).min(rest.len());
            let (piece, tail) = rest.split_at(take);
            text.push(Step::Delta(piece.to_owned()));
            rest = tail;
        }
        text.push(Step::TextEnd);
        let mut steps = Vec::new();
        let count = self.fixed_tools.unwrap_or_else(|| self.rng.below(3));
        for _ in 0..count {
            let id = self.id("tool");
            let command = format!("cmd-{id}");
            let mut step = vec![Step::ToolStart {
                id: id.clone(),
                command: command.clone(),
            }];
            // Its output, a piece at a time, while it runs.
            if self.fixed_tools.is_none() && self.rng.chance(50) {
                let output = Execution::output(&command);
                let cut = 1 + self.rng.index(output.len() - 1);
                step.push(Step::ShellChunk {
                    id: id.clone(),
                    piece: output[..cut].to_owned(),
                });
                step.push(Step::ShellChunk {
                    id: id.clone(),
                    piece: output[cut..].to_owned(),
                });
            }
            if (self.fixed_tools.is_none() && self.rng.chance(40)) || self.fixed_asks {
                let ask = self.id("per");
                // Approvals: random runs vary what is asked.
                let random = self.fixed_tools.is_none();
                let action = if random && self.rng.chance(20) {
                    "read"
                } else {
                    "shell"
                };
                let save = if random && self.rng.chance(50) {
                    vec!["cmd-*".to_owned()]
                } else {
                    Vec::new()
                };
                step.push(Step::Ask {
                    id: ask,
                    command: command.clone(),
                    action: action.to_owned(),
                    save,
                });
            }
            step.push(Step::ToolDone { id: id.clone() });
            self.executions[index].tools.push((id, command, false));
            steps.push(step);
        }
        // A root's period may hand work to subagents, in a model step of its own: each call's
        // steps in order, two calls' interleaved, as OpenCode runs a step's tool calls side by side.
        // A period a child's report woke doesn't call another in scripted scenarios, which would
        // never settle.
        let child = self.executions[index].child;
        let woken = self
            .sessions
            .get(&session)
            .and_then(|s| s.inbox.front())
            .is_some_and(|entry| !entry.user);
        let calls = if child {
            0
        } else if self.fixed_subagent.is_some() {
            usize::from(!woken)
        } else if self.fixed_tools.is_none() && self.rng.chance(35) {
            1 + usize::from(self.rng.chance(30))
        } else {
            0
        };
        let mut lanes: Vec<VecDeque<Step>> = Vec::new();
        for _ in 0..calls {
            let id = self.id("call");
            lanes.push(VecDeque::from([
                Step::SubagentCall { id: id.clone() },
                Step::SubagentProgress { id: id.clone() },
                Step::SubagentPrompt { id: id.clone() },
                Step::SubagentStart { id: id.clone() },
                Step::SubagentDone { id },
            ]));
        }
        if !lanes.is_empty() {
            let mut merged = Vec::new();
            while lanes.iter().any(|lane| !lane.is_empty()) {
                let open: Vec<usize> = (0..lanes.len()).filter(|i| !lanes[*i].is_empty()).collect();
                let pick = if self.fixed_subagent.is_some() {
                    open[0]
                } else {
                    open[self.rng.index(open.len())]
                };
                merged.extend(lanes[pick].pop_front());
            }
            let at = if self.fixed_subagent.is_some() {
                0
            } else {
                self.rng.index(steps.len() + 1)
            };
            steps.insert(at, merged);
        }
        self.executions[index].final_text = final_text;
        let mut plan = VecDeque::new();
        if self.fixed_tools.is_none() && self.rng.chance(50) {
            plan.push_back(text);
            plan.extend(steps);
        } else {
            plan.extend(steps);
            plan.push_back(text);
        }
        plan
    }

    /// A new busy period in idle `session`; it takes what the inbox holds as its first step begins.
    fn start(&mut self, session: &str) {
        let index = self.executions.len();
        self.executions.push(Execution {
            session: session.to_owned(),
            prompts: Vec::new(),
            assistants: Vec::new(),
            plan: VecDeque::new(),
            step: VecDeque::new(),
            in_step: false,
            took: false,
            fail_next: false,
            final_text: String::new(),
            tools: Vec::new(),
            asks: Vec::new(),
            asked_first: false,
            blocked: None,
            ending: None,
            settled: false,
            child: self.sessions.get(session).is_some_and(|s| s.parent.is_some()),
            ask_tools: BTreeMap::new(),
            rejected: BTreeSet::new(),
            announced: None,
            unheard: false,
            self_started: false,
            restart_killed: false,
            before_restart: false,
        });
        let plan = self.plan(index);
        self.executions[index].plan = plan;
        self.trace.push(format!("{index}: starts in {session}"));
        let state = self.state(session);
        state.running = Some(index);
        state.wake = false;
        state.woken = true;
        self.publish("session.execution.started", json!({ "sessionID": session }));
    }

    fn assistant_message(&mut self, index: usize) -> Option<&mut Value> {
        let session = self.executions[index].session.clone();
        let assistant = self.executions[index].assistant()?.clone();
        self.state(&session)
            .messages
            .iter_mut()
            .find(|m| m["id"] == assistant)
    }

    fn content(&mut self, index: usize) -> &mut Vec<Value> {
        self.assistant_message(index)
            .expect("its step's message")
            .get_mut("content")
            .and_then(Value::as_array_mut)
            .expect("content")
    }

    /// Moves execution `index` on by one step, unless it waits for a permission: a period settling
    /// settles; where a model step begins, what the inbox holds is taken first.
    pub fn advance(&mut self, index: usize) {
        // Children's reports reach their parents in their own time; scripted scenarios deliver
        // them with an action of their own.
        if self.jitter && self.rng.chance(50) {
            self.deliver_reports();
        }
        if self.executions[index].settled {
            return;
        }
        if self.executions[index].ending.is_some() {
            self.settle(index);
            return;
        }
        if self.executions[index].blocked.is_some() {
            return;
        }
        if self.executions[index].step.is_empty() {
            self.boundary(index);
            return;
        }
        let session = self.executions[index].session.clone();
        let assistant = self.executions[index].assistant().cloned().unwrap_or_default();
        let Some(step) = self.executions[index].step.pop_front() else {
            return;
        };
        self.trace.push(format!("{index}: {step:?}"));
        let at = json!({ "sessionID": session, "assistantMessageID": assistant, "ordinal": 0 });
        match step {
            Step::TextStart => {
                self.content(index).push(json!({ "type": "text", "text": "" }));
                self.publish("session.text.started", at);
            }
            Step::Delta(piece) => {
                let parts = self.content(index);
                let part = parts
                    .iter_mut()
                    .rev()
                    .find(|p| p["type"] == "text")
                    .expect("a text part");
                let text = format!("{}{piece}", part["text"].as_str().unwrap_or_default());
                part["text"] = json!(text);
                let mut data = at;
                data["delta"] = json!(piece);
                self.publish("session.text.delta", data);
            }
            Step::TextEnd => {
                let mut data = at;
                data["text"] = json!(self.executions[index].final_text.clone());
                self.publish("session.text.ended", data);
            }
            Step::ToolStart { id, command } => {
                self.content(index).push(json!({
                    "type": "tool", "id": id, "name": "shell",
                    "state": { "status": "running", "input": { "command": command }, "metadata": {} }
                }));
                self.publish(
                    "session.tool.input.started",
                    json!({ "sessionID": session, "assistantMessageID": assistant, "id": id, "name": "shell" }),
                );
                self.publish(
                    "session.tool.called",
                    json!({ "sessionID": session, "assistantMessageID": assistant, "id": id, "input": { "command": command } }),
                );
                // It runs as a shell, read while it runs.
                let shell = format!("sh_{id}");
                self.shells.insert(
                    shell.clone(),
                    Shell {
                        output: String::new(),
                    },
                );
                self.publish(
                    "shell.created",
                    json!({ "info": { "id": shell, "status": "running", "command": command,
                                      "metadata": { "sessionID": session, "callID": id } } }),
                );
            }
            Step::ShellChunk { id, piece } => {
                if let Some(shell) = self.shells.get_mut(&format!("sh_{id}")) {
                    shell.output.push_str(&piece);
                }
            }
            Step::SubagentCall { id } => self.subagent_call(index, &id),
            Step::SubagentProgress { id } => self.subagent_progress(index, &id),
            Step::SubagentPrompt { id } => self.subagent_prompt(&id),
            Step::SubagentStart { id } => self.subagent_start(&id),
            Step::SubagentDone { id } => self.subagent_done(index, &id),
            Step::Ask {
                id,
                command,
                action,
                save,
            } => {
                let request = json!({
                    "id": id, "sessionID": session, "action": action, "resources": [command],
                    "save": save, "source": { "type": "tool", "messageID": assistant }
                });
                let tool = self.executions[index]
                    .tools
                    .iter()
                    .find(|t| t.1 == command)
                    .map(|t| t.0.clone())
                    .unwrap_or_default();
                self.executions[index].ask_tools.insert(id.clone(), tool);
                self.state(&session).permissions.push(request.clone());
                self.executions[index].asks.push((id.clone(), false));
                self.executions[index].blocked = Some(id);
                self.publish("permission.asked", request);
            }
            Step::ToolDone { id } if self.executions[index].rejected.contains(&id) => {
                // Rejected with FTLL's feedback: the tool fails, and the model goes on.
                let command = self.executions[index]
                    .tools
                    .iter()
                    .find(|t| t.0 == id)
                    .map(|t| t.1.clone())
                    .unwrap_or_default();
                let error = json!({ "type": "corrected", "message": REJECTED });
                for part in self.content(index).iter_mut() {
                    if part["id"] == id {
                        part["state"] = json!({
                            "status": "error", "input": { "command": command }, "error": error
                        });
                    }
                }
                if let Some(tool) = self.executions[index].tools.iter_mut().find(|t| t.0 == id) {
                    tool.2 = true;
                }
                self.publish(
                    "session.tool.failed",
                    json!({ "sessionID": session, "assistantMessageID": assistant, "id": id, "error": error }),
                );
            }
            Step::ToolDone { id } => {
                let command = self.executions[index]
                    .tools
                    .iter()
                    .find(|t| t.0 == id)
                    .map(|t| t.1.clone())
                    .unwrap_or_default();
                let result = json!([{ "type": "text", "text": Execution::output(&command) }]);
                for part in self.content(index).iter_mut() {
                    if part["id"] == id {
                        part["state"] = json!({
                            "status": "completed", "input": { "command": command },
                            "content": result, "metadata": { "exit": 0 }
                        });
                    }
                }
                if let Some(tool) = self.executions[index].tools.iter_mut().find(|t| t.0 == id) {
                    tool.2 = true;
                }
                let shell = format!("sh_{id}");
                if self.shells.contains_key(&shell) {
                    self.publish(
                        "shell.exited",
                        json!({ "id": shell, "exit": 0, "status": "exited" }),
                    );
                }
                self.publish(
                    "session.tool.success",
                    json!({ "sessionID": session, "assistantMessageID": assistant, "id": id, "content": result, "metadata": { "exit": 0 } }),
                );
            }
        }
    }

    /// Between model steps: the step that ended is complete, the inbox is taken, and the next step
    /// begins (or fails); with nothing left to do, the period ends.
    fn boundary(&mut self, index: usize) {
        let now = self.now();
        if self.executions[index].in_step {
            self.executions[index].in_step = false;
            if let Some(message) = self.assistant_message(index) {
                message["time"]["completed"] = json!(now);
            }
        }
        let session = self.executions[index].session.clone();
        // A step can fail as it is prepared, before it takes anything from the inbox.
        if self.executions[index].took && std::mem::take(&mut self.executions[index].fail_next) {
            self.trace.push(format!("{index}: step failed"));
            self.end(index, Ending::Failed);
            return;
        }
        let mut took = 0;
        while let Some(entry) = self.state(&session).inbox.pop_front() {
            self.deliver(index, entry);
            took += 1;
        }
        if !self.executions[index].took {
            // Woken with nothing to take (it was withdrawn meanwhile): the period ends at once,
            // having done nothing.
            let execution = &mut self.executions[index];
            execution.plan.clear();
            execution.tools.clear();
            execution.final_text.clear();
            self.finish(index);
            return;
        }
        let next = match self.executions[index].plan.pop_front() {
            Some(step) => step,
            // What it just took gets a step of its own.
            None if took > 0 => Vec::new(),
            None => {
                self.finish(index);
                return;
            }
        };
        let assistant = self.id("msg");
        self.state(&session)
            .messages
            .push(json!({ "id": assistant, "type": "assistant", "content": [], "time": { "created": now } }));
        let execution = &mut self.executions[index];
        execution.assistants.push(assistant.clone());
        execution.step = next.into();
        execution.in_step = true;
        self.publish(
            "session.step.started",
            json!({ "sessionID": session, "assistantMessageID": assistant }),
        );
    }

    /// A period takes an inbox entry, as a step begins.
    fn deliver(&mut self, index: usize, entry: Entry) {
        let session = self.executions[index].session.clone();
        let now = self.now();
        self.trace.push(format!("{index}: takes {:?}", entry.text));
        let kind = if entry.user { "user" } else { "synthetic" };
        self.state(&session)
            .messages
            .push(json!({ "id": entry.id, "type": kind, "text": entry.text, "time": { "created": now } }));
        self.serve(entry.call.as_deref(), index);
        let execution = &mut self.executions[index];
        execution.self_started |= !execution.took && !entry.user;
        execution.took = true;
        if entry.user {
            execution.asked_first |= !execution.asks.is_empty();
            execution.prompts.push(entry.text.clone());
            self.took(&session, &entry.text);
        }
        self.publish(
            "session.inbox.delivered",
            json!({ "sessionID": session, "inboxID": entry.id }),
        );
    }

    /// Ends execution `index`'s period: idle marker first, then its terminal event. Its asks die
    /// with it. It settles later.
    fn end(&mut self, index: usize, ending: Ending) {
        let session = self.executions[index].session.clone();
        let now = self.now();
        if let Some(message) = self.assistant_message(index) {
            message["time"]["completed"] = json!(now);
        }
        let idle = self.id("msg");
        let outcome = match ending {
            Ending::Completed => "succeeded",
            Ending::Failed => "failed",
            _ => "interrupted",
        };
        let assistants = self.executions[index].assistants.clone();
        let state = self.state(&session);
        state
            .messages
            .push(json!({ "id": idle, "type": "idle", "outcome": outcome, "time": { "created": now } }));
        state.permissions.retain(|p| {
            p.pointer("/source/messageID")
                .and_then(Value::as_str)
                .is_none_or(|m| !assistants.iter().any(|a| a == m))
        });
        let execution = &mut self.executions[index];
        execution.ending = Some(ending);
        execution.blocked = None;
        execution.step.clear();
        // Transcript: a child reports to its parent after its end, and wakes it.
        if let Some(parent) = self.sessions.get(&session).and_then(|s| s.parent.clone()) {
            let (state, text) = match ending {
                Ending::Completed => ("completed", self.executions[index].final_text.clone()),
                Ending::Failed => ("error", "model stream failed".to_owned()),
                _ => ("cancelled", "Subagent cancelled".to_owned()),
            };
            self.reports.push_back(Report {
                parent,
                child: session.clone(),
                state,
                text,
            });
        }
        match ending {
            Ending::Completed => {
                self.publish("session.execution.succeeded", json!({ "sessionID": session }));
            }
            Ending::Failed => self.publish(
                "session.execution.failed",
                json!({ "sessionID": session, "error": { "type": "unknown", "message": "model stream failed" } }),
            ),
            _ => self.publish(
                "session.execution.interrupted",
                json!({ "sessionID": session, "reason": "user" }),
            ),
        }
    }

    /// Settling is done: the session is idle, unless a wake came meanwhile.
    fn settle(&mut self, index: usize) {
        let session = self.executions[index].session.clone();
        self.executions[index].settled = true;
        self.trace.push(format!("{index}: settled"));
        let state = self.state(&session);
        state.running = None;
        let wake = std::mem::take(&mut state.wake) && !state.inbox.is_empty();
        if wake {
            self.start(&session);
        }
    }

    fn finish(&mut self, index: usize) {
        self.trace.push(format!("{index}: succeeded"));
        self.end(index, Ending::Completed);
    }

    // --- transcript: subagents and shells -------------------------------------------------------

    /// Execution `index` calls a subagent: a new child, or a follow-up to one this session made
    /// before, idle or running (OpenCode joins a follow-up to a running child's period).
    fn subagent_call(&mut self, index: usize, id: &str) {
        let session = self.executions[index].session.clone();
        let assistant = self.executions[index].assistant().cloned().unwrap_or_default();
        let reusable: Vec<String> = self
            .sessions
            .iter()
            .filter(|(_, s)| s.parent.as_deref() == Some(session.as_str()))
            .map(|(id, _)| id.clone())
            .collect();
        let reuse = match self.fixed_subagent {
            Some(reuse) => reuse.then(|| reusable.first().cloned()).flatten(),
            None if !reusable.is_empty() && self.rng.chance(40) => {
                Some(reusable[self.rng.index(reusable.len())].clone())
            }
            None => None,
        };
        let followup = reuse.is_some();
        let child = reuse.unwrap_or_else(|| {
            self.children += 1;
            format!("{session}_c{}", self.children)
        });
        let description = format!("call {id}");
        let prompt = format!("task {id}");
        let mut input = json!({ "agent": "explore", "description": description, "prompt": prompt });
        if followup {
            input["sessionID"] = json!(child);
        }
        self.content(index).push(json!({
            "type": "tool", "id": id, "name": "subagent",
            "state": { "status": "running", "input": input, "metadata": {} }
        }));
        self.publish(
            "session.tool.input.started",
            json!({ "sessionID": session, "assistantMessageID": assistant, "id": id, "name": "subagent" }),
        );
        self.publish(
            "session.tool.called",
            json!({ "sessionID": session, "assistantMessageID": assistant, "id": id, "input": input }),
        );
        self.trace.push(format!("{index}: subagent {id} in {child}"));
        self.calls.insert(
            id.to_owned(),
            SubagentCall {
                caller: index,
                child,
                followup,
                prompt: None,
                served_by: None,
                bound_during: None,
                named_at: None,
                named: None,
                admitted: None,
                done: false,
                late: false,
            },
        );
    }

    /// The call's child exists, made now if new, and the call's progress names it.
    fn subagent_progress(&mut self, index: usize, id: &str) {
        let Some(call) = self.calls.get(id).cloned() else {
            return;
        };
        let session = self.executions[index].session.clone();
        let assistant = self.executions[index].assistant().cloned().unwrap_or_default();
        if !self.sessions.contains_key(&call.child) {
            self.sessions.insert(
                call.child.clone(),
                Session {
                    parent: Some(session.clone()),
                    ..Session::default()
                },
            );
            self.publish(
                "session.created",
                json!({ "sessionID": call.child, "parentID": session, "title": format!("call {id}") }),
            );
        }
        let running = self
            .sessions
            .get(&call.child)
            .and_then(|s| s.running)
            .filter(|i| self.executions[*i].ending.is_none());
        let started = self.executions.len();
        let now = self.now();
        if let Some(call) = self.calls.get_mut(id) {
            call.bound_during = running;
            call.named_at = Some(started);
            call.named = Some(now);
        }
        let metadata = json!({ "sessionID": call.child, "status": "running" });
        for part in self.content(index).iter_mut() {
            if part["id"] == id {
                part["state"]["metadata"] = metadata.clone();
            }
        }
        self.publish(
            "session.tool.progress",
            json!({ "sessionID": session, "assistantMessageID": assistant, "id": id, "metadata": metadata }),
        );
    }

    /// The call's prompt is admitted to its child's inbox. A child that runs takes it at its next
    /// step (or the period after); an idle one isn't woken: the call starts it (`resume: false`).
    fn subagent_prompt(&mut self, id: &str) {
        let Some(call) = self.calls.get(id).cloned() else {
            return;
        };
        let Some(state) = self.sessions.get(&call.child) else {
            return;
        };
        let occupied = state.running.is_some();
        let inbox = self.id("msg");
        let now = self.now();
        if let Some(call) = self.calls.get_mut(id) {
            call.admitted = Some(now);
        }
        let entry = Entry {
            id: inbox.clone(),
            text: format!("task {id}"),
            user: true,
            call: Some(id.to_owned()),
        };
        if let Some(call) = self.calls.get_mut(id) {
            call.prompt = Some(inbox);
        }
        if occupied {
            self.admit(&call.child, entry);
        } else {
            self.publish(
                "session.inbox.enqueued",
                json!({ "sessionID": call.child, "inboxID": entry.id }),
            );
            self.state(&call.child).inbox.push_back(entry);
        }
    }

    /// The call starts its child's period, unless one occupies it already.
    fn subagent_start(&mut self, id: &str) {
        let Some(call) = self.calls.get(id).cloned() else {
            return;
        };
        let Some(state) = self.sessions.get(&call.child) else {
            return;
        };
        if state.running.is_none() && !state.inbox.is_empty() {
            self.start(&call.child);
        }
    }

    /// The call returns at once; its card stays running until the child's period that took its
    /// prompt ends.
    fn subagent_done(&mut self, index: usize, id: &str) {
        let Some(call) = self.calls.get(id).cloned() else {
            return;
        };
        if let Some(call) = self.calls.get_mut(id) {
            call.done = true;
        }
        let session = self.executions[index].session.clone();
        let assistant = self.executions[index].assistant().cloned().unwrap_or_default();
        let metadata = json!({ "sessionID": call.child, "status": "running" });
        let result = json!([{ "type": "text", "text": "The subagent is working in the background." }]);
        for part in self.content(index).iter_mut() {
            if part["id"] == id {
                let input = part["state"]["input"].clone();
                part["state"] =
                    json!({ "status": "completed", "input": input, "content": result, "metadata": metadata });
            }
        }
        self.publish(
            "session.tool.success",
            json!({ "sessionID": session, "assistantMessageID": assistant, "id": id, "content": result, "metadata": metadata }),
        );
    }

    /// Execution `index` took the prompt of `call`.
    fn serve(&mut self, call: Option<&str>, index: usize) {
        let Some(call) = call else { return };
        let caller_ended = self
            .calls
            .get(call)
            .is_some_and(|c| self.executions[c.caller].ending.is_some());
        if let Some(call) = self.calls.get_mut(call) {
            call.served_by = Some(index);
            call.late = caller_ended;
        }
    }

    /// Reports of children whose periods ended go to their parents, after the end: each is
    /// admitted to the parent's inbox and wakes it.
    pub fn deliver_reports(&mut self) {
        while let Some(report) = self.reports.pop_front() {
            if !self.server_up || !self.sessions.contains_key(&report.parent) {
                continue;
            }
            let inbox = self.id("msg");
            let text = format!(
                "<background-result kind=\"subagent\" sessionID=\"{}\" state=\"{}\">{}</background-result>",
                report.child, report.state, report.text
            );
            self.trace
                .push(format!("report of {} to {}", report.child, report.parent));
            self.publish(
                "session.inbox.enqueued",
                json!({ "sessionID": report.parent, "inboxID": inbox, "item": {
                    "type": "synthetic",
                    "payload": { "text": text, "metadata": {
                        "source": "subagent", "childID": report.child, "agent": "explore", "state": report.state
                    } },
                    "delivery": "steer"
                } }),
            );
            self.state(&report.parent).inbox.push_back(Entry {
                id: inbox,
                text,
                user: false,
                call: None,
            });
            self.wake(&report.parent);
        }
    }

    /// What `session.get` says of `session`.
    fn parent_of(&self, session: &str) -> Lookup {
        match self.sessions.get(session) {
            Some(state) => match &state.parent {
                Some(parent) => Lookup::Child(parent.clone()),
                None => Lookup::Root,
            },
            None => Lookup::Gone,
        }
    }

    /// A session's whole history, newest first; `None` if there is no such session.
    fn history(&self, session: &str) -> Option<Vec<Value>> {
        let state = self.sessions.get(session)?;
        Some(state.messages.iter().rev().cloned().collect())
    }

    /// A shell's output from `cursor`, and where the next read starts.
    fn shell_output(&mut self, shell: &str, cursor: u64) -> Result<(String, u64)> {
        self.shell_reads += 1;
        let Some(state) = self.shells.get(shell) else {
            return Err(BackendError::Other(format!("opencode has no shell {shell}")));
        };
        let at = (cursor as usize).min(state.output.len());
        Ok((state.output[at..].to_owned(), state.output.len() as u64))
    }

    // --- the API's effects --------------------------------------------------------------------

    fn took(&mut self, session: &str, text: &str) {
        *self.taken.entry(text.to_owned()).or_default() += 1;
        self.taken_order
            .entry(session.to_owned())
            .or_default()
            .push(text.to_owned());
    }

    fn prompt(&mut self, session: &str, id: String, text: String) -> Result<()> {
        let Some(state) = self.sessions.get(session) else {
            return Err(BackendError::Other("no such session".into()));
        };
        // The first admission wins: a prompt with this id pending or taken already is answered
        // as it was, and the session is woken.
        let known =
            state.inbox.iter().any(|e| e.id == id) || state.messages.iter().any(|m| m["id"] == id.as_str());
        if known {
            self.trace.push(format!("prompt {text:?} again in {session}"));
            self.replayed.insert(text);
            self.wake(session);
            return Ok(());
        }
        self.trace.push(format!("prompt {text:?} in {session}"));
        self.admit(
            session,
            Entry {
                id,
                text,
                user: true,
                call: None,
            },
        );
        Ok(())
    }

    fn cancel(&mut self, session: &str, id: &str) -> Result<()> {
        let Some(state) = self.sessions.get_mut(session) else {
            return Ok(());
        };
        if let Some(at) = state.inbox.iter().position(|e| e.id == id) {
            let entry = state.inbox.remove(at).expect("present");
            self.trace.push(format!("withdrawn {:?}", entry.text));
            if entry.user {
                self.withdrawn.insert(entry.text);
            }
            self.publish(
                "session.inbox.cancelled",
                json!({ "sessionID": session, "inboxID": id }),
            );
        }
        Ok(())
    }

    fn interrupt(&mut self, session: &str) -> Result<bool> {
        let running = self.sessions.get(session).and_then(|s| s.running);
        let stopped = match running {
            Some(index) if self.executions[index].ending.is_none() => {
                self.trace.push(format!("{index}: interrupted"));
                self.end(index, Ending::Interrupted);
                true
            }
            _ => {
                self.trace
                    .push(format!("interrupt with nothing running in {session}"));
                false
            }
        };
        // Wakes recorded so far belong to what was stopped; pending prompts go on (`resume`).
        let state = self.state(session);
        state.wake = false;
        if !state.inbox.is_empty() {
            self.wake(session);
        }
        Ok(stopped)
    }

    fn reply(&mut self, session: &str, approval: &str, decision: ApprovalDecision) -> Result<()> {
        let state = self
            .sessions
            .get_mut(session)
            .ok_or_else(|| BackendError::Other("no such session".into()))?;
        // OpenCode answers 404 for a request it no longer has; FTLL's client reads that as gone.
        let Some(at) = state.permissions.iter().position(|p| p["id"] == approval) else {
            if self.applied.contains_key(approval) {
                self.refused.insert(approval.to_owned());
            }
            return Err(BackendError::RequestGone(ApprovalId::from(approval)));
        };
        let request = state.permissions.remove(at);
        let reply = match decision {
            ApprovalDecision::Once => "once",
            ApprovalDecision::Always => "always",
            ApprovalDecision::Reject => "reject",
        };
        self.settle_ask(session, approval, decision);
        self.publish(
            "permission.replied",
            json!({ "sessionID": session, "requestID": approval, "reply": reply }),
        );
        if decision == ApprovalDecision::Reject {
            // As OpenCode's `Permission.reply`: a reject (FTLL's carries feedback) rejects every
            // request waiting from the same session and message too.
            let source = request.pointer("/source/messageID").cloned();
            let state = self.state(session);
            let (batch, rest): (Vec<Value>, Vec<Value>) = std::mem::take(&mut state.permissions)
                .into_iter()
                .partition(|p| p.pointer("/source/messageID").cloned() == source);
            state.permissions = rest;
            for sibling in batch {
                let id = sibling["id"].as_str().unwrap_or_default().to_owned();
                self.settle_ask(session, &id, ApprovalDecision::Reject);
                self.batch_rejected.insert(id.clone());
                self.publish(
                    "permission.replied",
                    json!({ "sessionID": session, "requestID": id, "reply": "reject" }),
                );
            }
        }
        Ok(())
    }

    /// Request `approval` in `session` is answered `decision`: its work goes on, its tool failing
    /// if it was rejected.
    fn settle_ask(&mut self, session: &str, approval: &str, decision: ApprovalDecision) {
        self.applied.entry(approval.to_owned()).or_insert(decision);
        for ask in &mut self.standalone {
            if ask.0 == approval {
                ask.2 = true;
            }
        }
        for execution in &mut self.executions {
            if execution.session != session {
                continue;
            }
            if execution.blocked.as_deref() == Some(approval) {
                execution.blocked = None;
            }
            for ask in &mut execution.asks {
                if ask.0 == approval {
                    ask.1 = true;
                }
            }
            if decision == ApprovalDecision::Reject
                && let Some(tool) = execution.ask_tools.get(approval).cloned()
            {
                execution.rejected.insert(tool);
            }
        }
        self.replies.insert(approval.to_owned(), decision);
        self.reply_servers.insert(approval.to_owned(), self.epoch);
        if self.landing_late {
            self.late_replies.insert(approval.to_owned());
        }
        self.trace.push(format!("{approval} answered {decision:?}"));
    }

    /// Approvals: interrupts subagent sessions `children`, as OpenCode's per-session interrupt
    /// does.
    fn interrupt_children(&mut self, children: &[SessionId]) {
        for child in children {
            if self.sessions.contains_key(&child.0) {
                self.trace.push(format!("subagent {child} stopped"));
                let _ = self.interrupt(&child.0);
            }
        }
    }

    /// Approvals: what waits under `root` (its descendants included), as OpenCode's session tree
    /// reads.
    fn pending_requests(&self, root: &str) -> ftll_opencode::requests::Pending {
        let mut pending = ftll_opencode::requests::Pending::default();
        if let Some(state) = self.sessions.get(root) {
            pending.permissions.extend(state.permissions.iter().cloned());
        }
        for (id, state) in &self.sessions {
            let Some(parent) = state.parent.as_deref() else {
                continue;
            };
            if self.root_of(id) != root {
                continue;
            }
            pending
                .children
                .push((id.clone(), parent.to_owned(), "general".to_owned()));
            pending.permissions.extend(state.permissions.iter().cloned());
            if state.running.is_some() {
                pending.busy = true;
                pending.working.push(id.clone());
            }
        }
        pending
    }

    /// The top-level session `session` works under.
    fn root_of(&self, session: &str) -> String {
        let mut current = session.to_owned();
        for _ in 0..64 {
            match self.sessions.get(&current).and_then(|s| s.parent.clone()) {
                Some(parent) => current = parent,
                None => break,
            }
        }
        current
    }

    /// Approvals: the session under `root` (or `root`) where request `id` waits.
    fn asker(&self, root: &str, id: &str) -> Option<String> {
        self.sessions
            .iter()
            .filter(|(session, _)| self.root_of(session) == root)
            .find(|(_, s)| s.permissions.iter().any(|p| p["id"] == id))
            .map(|(session, _)| session.clone())
    }

    fn active(&self) -> std::collections::HashSet<SessionId> {
        self.sessions
            .iter()
            .filter(|(_, s)| s.running.is_some())
            .map(|(id, _)| SessionId(id.clone()))
            .collect()
    }

    fn messages(&self, session: &str, stop: Option<&str>) -> Vec<Value> {
        let Some(state) = self.sessions.get(session) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for message in state.messages.iter().rev() {
            out.push(message.clone());
            let reached = match stop {
                Some(stop) => message["id"] == stop,
                None => message["type"] == "idle",
            };
            if reached {
                break;
            }
        }
        out
    }

    /// Ask ids pending in the server right now.
    pub fn pending(&self) -> BTreeSet<String> {
        self.sessions
            .values()
            .flat_map(|s| s.permissions.iter())
            .filter_map(|p| p["id"].as_str().map(str::to_owned))
            .collect()
    }
}

/// The API of the server that was current when it was made; once that server is gone, every call
/// fails.
struct Server {
    world: Shared,
    epoch: u64,
}

/// Counts an interrupt request from the moment it is made until its answer is back.
struct Outstanding {
    world: Shared,
    session: String,
    epoch: u64,
}

impl Drop for Outstanding {
    fn drop(&mut self) {
        let mut world = lock(&self.world);
        if let Some(count) = world.interrupts_out.get_mut(&(self.session.clone(), self.epoch)) {
            *count -= 1;
        }
    }
}

/// A call to the server, counted until it is answered or dropped.
struct InFlight(Shared);

impl Drop for InFlight {
    fn drop(&mut self) {
        lock(&self.0).in_flight -= 1;
    }
}

impl Server {
    /// A request FTLL never gives up on: it answers, or its server dies.
    fn call<T: Send + 'static>(
        &self,
        name: &'static str,
        hold: Option<Hold>,
        effect: impl FnOnce(&mut World) -> Result<T> + Send + 'static,
    ) -> Call<T> {
        self.request(name, hold, false, effect)
    }

    /// A request FTLL gives up on after its deadline. The server may still act on it, later.
    fn bounded<T: Send + 'static>(
        &self,
        name: &'static str,
        hold: Option<Hold>,
        effect: impl FnOnce(&mut World) -> Result<T> + Send + 'static,
    ) -> Call<T> {
        self.request(name, hold, true, effect)
    }

    fn request<T: Send + 'static>(
        &self,
        name: &'static str,
        hold: Option<Hold>,
        bounded: bool,
        effect: impl FnOnce(&mut World) -> Result<T> + Send + 'static,
    ) -> Call<T> {
        let world = self.world.clone();
        let epoch = self.epoch;
        let (before, after, mut held, late) = {
            let mut w = lock(&world);
            w.in_flight += 1;
            let (before, after) = w.delays();
            let held = hold.map(|hold| match hold {
                Hold::Interrupts => (hold, w.hold_interrupts.subscribe()),
                Hold::Messages => (hold, w.hold_messages.subscribe()),
            });
            let late = bounded && w.read_times_out();
            (before, after, held, late)
        };
        if late {
            // FTLL gives up at its deadline; the server acts on the request after that.
            let flight = InFlight(world.clone());
            let world = world.clone();
            tokio::spawn(async move {
                let _flight = flight;
                tokio::time::sleep(READ_DEADLINE + before).await;
                let mut w = lock(&world);
                if w.serves(epoch) {
                    w.trace.push(format!("late {name} lands"));
                    w.landing_late = true;
                    let _ = effect(&mut w);
                    w.landing_late = false;
                }
            });
            return Box::pin(async move {
                tokio::time::sleep(READ_DEADLINE).await;
                Err(BackendError::Other(format!("opencode {name}: timed out")))
            });
        }
        let flight = InFlight(world.clone());
        Box::pin(async move {
            let _flight = flight;
            tokio::time::sleep(before).await;
            if let Some((Hold::Interrupts, held)) = &mut held {
                let _ = held.wait_for(|on| !*on).await;
            }
            let result = {
                let mut w = lock(&world);
                if w.serves(epoch) {
                    effect(&mut w)
                } else {
                    Err(BackendError::Other(format!(
                        "opencode {name}: connection refused"
                    )))
                }
            };
            if let Some((Hold::Messages, held)) = &mut held {
                let _ = held.wait_for(|on| !*on).await;
            }
            tokio::time::sleep(after).await;
            if !lock(&world).serves(epoch) {
                return Err(BackendError::Other(format!("opencode {name}: connection reset")));
            }
            result
        })
    }
}

impl Api for Server {
    fn create_session(&self, _: String, _: Option<String>) -> Call<SessionId> {
        Box::pin(async { Err(BackendError::Other("the simulation seeds its sessions".into())) })
    }

    fn prompt(&self, session: SessionId, id: String, prompt: ftll_backend::Prompt) -> Call<()> {
        let text = prompt.text;
        {
            let mut w = lock(&self.world);
            if w.interrupts_out
                .get(&(session.0.clone(), self.epoch))
                .copied()
                .unwrap_or(0)
                > 0
            {
                w.violations.push(format!(
                    "a prompt for {session} went out while an interrupt for it was unanswered"
                ));
            }
            // A start must not go while FTLL had been told of a period open (it would join it).
            let known_open = w
                .sessions
                .get(&session.0)
                .and_then(|state| state.running)
                .is_some_and(|index| {
                    w.executions[index].announced.is_some_and(|n| n <= w.read_through)
                        && !w.executions[index].unheard
                        && w.executions[index].ending.is_none()
                });
            if prompt.intent == ftll_backend::Intent::Start && known_open && !prompt.replay {
                w.starts_into_open.push((text.clone(), session.0.clone()));
            }
        }
        self.call("session.prompt", None, move |w| w.prompt(&session.0, id, text))
    }

    fn compact(&self, session: SessionId) -> Call<()> {
        self.call("session.compact", None, move |w| {
            assert!(!w.runs(&session.0), "compact during a turn");
            w.trace.push(format!("compact {session}"));
            w.self_start(&session.0);
            w.publish(
                "session.compaction.started",
                json!({"sessionID":session.0, "reason":"manual"}),
            );
            w.publish(
                "session.compaction.ended",
                json!({"sessionID":session.0, "reason":"manual", "text":"A shorter history."}),
            );
            Ok(())
        })
    }

    fn interrupt(&self, session: SessionId) -> Call<bool> {
        *lock(&self.world)
            .interrupts_out
            .entry((session.0.clone(), self.epoch))
            .or_default() += 1;
        let outstanding = Outstanding {
            world: self.world.clone(),
            session: session.0.clone(),
            epoch: self.epoch,
        };
        let call = self.call("session.interrupt", Some(Hold::Interrupts), move |w| {
            w.interrupt(&session.0)
        });
        Box::pin(async move {
            let result = call.await;
            drop(outstanding);
            result
        })
    }

    fn cancel_prompt(&self, session: SessionId, id: String) -> Call<()> {
        self.call("session.inbox.cancel", None, move |w| w.cancel(&session.0, &id))
    }

    fn reply_permission(
        &self,
        session: SessionId,
        approval: ApprovalId,
        decision: ApprovalDecision,
    ) -> Call<()> {
        self.bounded("permission.reply", None, move |w| {
            w.reply(&session.0, approval.as_str(), decision)
        })
    }

    fn active_sessions(&self) -> Call<std::collections::HashSet<SessionId>> {
        self.bounded("session.active", None, |w| Ok(w.active()))
    }

    fn session_seq(&self, session: SessionId) -> Call<Option<u64>> {
        self.bounded("session.log", None, move |w| {
            Ok(w.sessions.get(&session.0).map(|s| s.seq).filter(|seq| *seq > 0))
        })
    }

    fn clock(&self) -> f64 {
        lock(&self.world).now() as f64
    }

    fn messages_back_to(&self, session: SessionId, stop: Option<String>) -> Call<Vec<Value>> {
        self.bounded("session.message.list", Some(Hold::Messages), move |w| {
            Ok(w.messages(&session.0, stop.as_deref()))
        })
    }

    fn pending_prompts(&self, session: SessionId) -> Call<Vec<String>> {
        self.bounded("session.inbox.list", None, move |w| {
            Ok(w.sessions
                .get(&session.0)
                .map(|s| s.inbox.iter().map(|entry| entry.id.clone()).collect())
                .unwrap_or_default())
        })
    }

    fn set_title(&self, session: SessionId, title: String) -> Call<()> {
        self.call("session.update", None, move |w| w.set_title(&session.0, title))
    }

    fn session_title(&self, session: SessionId) -> Call<Option<String>> {
        self.bounded("session.get", None, move |w| {
            Ok(w.sessions.get(&session.0).and_then(|s| s.title.clone()))
        })
    }

    // Approvals

    fn pending_requests(&self, root: SessionId) -> Call<ftll_opencode::requests::Pending> {
        self.bounded("session.list", None, move |w| Ok(w.pending_requests(&root.0)))
    }

    fn find_asker(&self, root: SessionId, _kind: &'static str, id: ApprovalId) -> Call<SessionId> {
        self.bounded("session.list", None, move |w| {
            Ok(SessionId(w.asker(&root.0, id.as_str()).unwrap_or(root.0)))
        })
    }

    fn request_waits(&self, asker: SessionId, _kind: &'static str, id: ApprovalId) -> Call<bool> {
        self.bounded("request.get", None, move |w| {
            Ok(w.sessions
                .get(&asker.0)
                .is_some_and(|s| s.permissions.iter().any(|p| p["id"] == id.as_str())))
        })
    }

    fn subagents(&self, root: SessionId) -> Call<Vec<SessionId>> {
        self.bounded("session.list", None, move |w| {
            Ok(w.sessions
                .keys()
                .filter(|id| **id != root.0 && w.root_of(id) == root.0)
                .map(|id| SessionId(id.clone()))
                .collect())
        })
    }

    fn interrupt_children(&self, children: Vec<SessionId>) -> Call<()> {
        self.call("session.interrupt", None, move |w| {
            w.interrupt_children(&children);
            Ok(())
        })
    }

    fn pending_permissions(&self, session: SessionId) -> Call<Vec<Value>> {
        self.bounded("session.permission.list", None, move |w| {
            Ok(w.sessions
                .get(&session.0)
                .map(|s| s.permissions.clone())
                .unwrap_or_default())
        })
    }
    fn session_parent(&self, session: String) -> Call<Lookup> {
        self.bounded("session.get", None, move |w| Ok(w.parent_of(&session)))
    }

    fn messages_all(&self, session: SessionId) -> Call<Option<(Vec<Value>, bool)>> {
        self.bounded("session.message.list", Some(Hold::Messages), move |w| {
            Ok(w.history(&session.0).map(|messages| (messages, true)))
        })
    }

    fn shell_output(&self, shell: String, _: Option<String>, cursor: u64) -> Call<(String, u64)> {
        {
            // A reader still at a server another replaced a while ago outlived it.
            let mut w = lock(&self.world);
            let stale = w.epoch != self.epoch
                && w.replaced_at
                    .is_some_and(|at| tokio::time::Instant::now() > at + Duration::from_secs(10));
            if stale {
                w.violations.push(format!(
                    "a reader of {shell} kept reading a server replaced over 10 s ago"
                ));
            }
        }
        self.bounded("shell.output", None, move |w| w.shell_output(&shell, cursor))
    }
}
