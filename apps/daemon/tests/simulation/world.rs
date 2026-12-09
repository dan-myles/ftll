//! A deterministic OpenCode 2.4.6, as plain `opencode serve` runs it: sessions, busy periods that
//! take prompts, write text, run tools and ask permission, the event stream, and the HTTP API, all
//! in process and driven by the simulation's seed.
//!
//! What it models, from OpenCode's source, because each has broken FTLL before:
//! - A busy period (an "execution") runs from `session.execution.started` to one terminal event. It
//!   is a series of model steps, each with its own assistant message. Prompts wait in the session's
//!   durable inbox (`session.inbox.enqueued`) and are taken (`session.inbox.delivered`) only where
//!   a step begins; the period goes on while its inbox holds input. A step can fail, ending the
//!   period as failed. A rejected ask ends it as interrupted.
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
//! It also checks what only the server can see: no prompt goes out while an interrupt for that
//! session is unanswered.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use ftll_backend::{BackendError, Result, SessionId};
use ftll_opencode::api::{Api, Call};
use ftll_protocol::{ApprovalDecision, ApprovalId};
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};

use crate::rng::Rng;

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
    /// An interrupt, or a rejected ask, stopped it.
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
    ToolStart { id: String, command: String },
    Ask { id: String, command: String },
    ToolDone { id: String },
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
    epoch: u64,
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
    interrupts_out: BTreeMap<String, u32>,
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
    /// Title writes FTLL made, per session.
    pub title_writes: BTreeMap<String, u64>,
}

pub type Shared = Arc<Mutex<World>>;

pub fn lock(world: &Shared) -> MutexGuard<'_, World> {
    world.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Events OpenCode doesn't keep.
fn ephemeral(kind: &str) -> bool {
    matches!(
        kind,
        "session.text.delta" | "permission.asked" | "permission.replied"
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
                let _ = self.frames.send(Frame::Event(event));
            }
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

    pub fn session_of(&self, index: usize) -> &str {
        &self.executions[index].session
    }

    /// Prompts still in an inbox, by text: admitted and never taken or withdrawn.
    pub fn inbox_prompts(&self) -> Vec<String> {
        self.sessions
            .values()
            .flat_map(|s| s.inbox.iter())
            .filter(|entry| entry.user)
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
            "id": id, "sessionID": session, "action": "shell", "resources": ["standalone"]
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
            if (self.fixed_tools.is_none() && self.rng.chance(40)) || self.fixed_asks {
                let ask = self.id("per");
                step.push(Step::Ask {
                    id: ask,
                    command: command.clone(),
                });
            }
            step.push(Step::ToolDone { id: id.clone() });
            self.executions[index].tools.push((id, command, false));
            steps.push(step);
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
            }
            Step::Ask { id, command } => {
                let request = json!({
                    "id": id, "sessionID": session, "action": "shell", "resources": [command],
                    "source": { "type": "tool", "messageID": assistant }
                });
                self.state(&session).permissions.push(request.clone());
                self.executions[index].asks.push((id.clone(), false));
                self.executions[index].blocked = Some(id);
                self.publish("permission.asked", request);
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
        let execution = &mut self.executions[index];
        execution.took = true;
        if entry.user {
            execution.asked_first |= !execution.asks.is_empty();
            execution.prompts.push(entry.text);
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

    // --- the API's effects --------------------------------------------------------------------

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
            self.wake(session);
            return Ok(());
        }
        self.trace.push(format!("prompt {text:?} in {session}"));
        self.admit(session, Entry { id, text, user: true });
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
        let Some(at) = state.permissions.iter().position(|p| p["id"] == approval) else {
            return Err(BackendError::Other(
                "opencode permission.reply returned HTTP 404".into(),
            ));
        };
        state.permissions.remove(at);
        let reply = match decision {
            ApprovalDecision::Once => "once",
            ApprovalDecision::Always => "always",
            ApprovalDecision::Reject => "reject",
        };
        self.trace.push(format!("{approval} answered {reply}"));
        self.publish(
            "permission.replied",
            json!({ "sessionID": session, "requestID": approval, "reply": reply }),
        );
        for ask in &mut self.standalone {
            if ask.0 == approval {
                ask.2 = true;
            }
        }
        let blocked = self
            .executions
            .iter()
            .position(|e| e.blocked.as_deref() == Some(approval));
        for execution in &mut self.executions {
            for ask in &mut execution.asks {
                if ask.0 == approval {
                    ask.1 = true;
                }
            }
        }
        if let Some(index) = blocked {
            self.executions[index].blocked = None;
            if decision == ApprovalDecision::Reject {
                // The tool fails, and a rejection is the user stopping the turn.
                let tool = self.executions[index].step.iter().find_map(|step| match step {
                    Step::ToolDone { id } => Some(id.clone()),
                    _ => None,
                });
                if let Some(id) = tool {
                    let assistant = self.executions[index].assistant().cloned().unwrap_or_default();
                    self.publish(
                        "session.tool.failed",
                        json!({ "sessionID": session, "assistantMessageID": assistant, "id": id, "error": { "message": "rejected" } }),
                    );
                    if let Some(part) = self.content(index).iter_mut().find(|p| p["id"] == id.as_str()) {
                        part["state"]["status"] = json!("error");
                    }
                }
                self.trace.push(format!("{index}: stopped by a rejection"));
                self.end(index, Ending::Interrupted);
            }
        }
        Ok(())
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
}

impl Drop for Outstanding {
    fn drop(&mut self) {
        let mut world = lock(&self.world);
        if let Some(count) = world.interrupts_out.get_mut(&self.session) {
            *count -= 1;
        }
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
            let world = world.clone();
            tokio::spawn(async move {
                tokio::time::sleep(READ_DEADLINE + before).await;
                let mut w = lock(&world);
                if w.serves(epoch) {
                    w.trace.push(format!("late {name} lands"));
                    let _ = effect(&mut w);
                }
            });
            return Box::pin(async move {
                tokio::time::sleep(READ_DEADLINE).await;
                Err(BackendError::Other(format!("opencode {name}: timed out")))
            });
        }
        Box::pin(async move {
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

    fn prompt(&self, session: SessionId, id: String, text: String) -> Call<()> {
        {
            let mut w = lock(&self.world);
            if w.interrupts_out.get(&session.0).copied().unwrap_or(0) > 0 {
                w.violations.push(format!(
                    "a prompt for {session} went out while an interrupt for it was unanswered"
                ));
            }
        }
        self.call("session.prompt", None, move |w| w.prompt(&session.0, id, text))
    }

    fn interrupt(&self, session: SessionId) -> Call<bool> {
        *lock(&self.world)
            .interrupts_out
            .entry(session.0.clone())
            .or_default() += 1;
        let outstanding = Outstanding {
            world: self.world.clone(),
            session: session.0.clone(),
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

    fn pending_permissions(&self, session: SessionId) -> Call<Vec<Value>> {
        self.bounded("session.permission.list", None, move |w| {
            Ok(w.sessions
                .get(&session.0)
                .map(|s| s.permissions.clone())
                .unwrap_or_default())
        })
    }
}
