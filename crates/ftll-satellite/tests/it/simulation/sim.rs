//! The daemon (orchestrator, inline store) on the OpenCode backend's session tasks over the
//! simulated [`World`], driven by actions: random ones from a seed, or a scripted list.
//!
//! After every action the daemon's new log events are checked against what must always hold;
//! once everything has settled, the whole outcome is checked against what the server did.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use ftll_backend::{BackendEvent, SessionId};
use ftll_opencode::OpenCode;
use ftll_opencode::session::{Options, Shared};
use ftll_protocol::{
    ApprovalDecision, Command, Event, ItemStatus, Project, Reply, RequestId, RpcError, RunId, RunOutcome,
    RuntimeMode, Seq, Thread, ThreadId, ThreadStatus, TitleSource, TurnItem, TurnItemBody, TurnItemId,
};
use ftll_satellite::Orchestrator;
use ftll_satellite::approvals::policy::{self, Verdict};
use ftll_satellite::store::{Batch, Store};
use tokio::sync::mpsc;

use crate::simulation::rng::Rng;
use crate::simulation::world::{self, Ending, Execution, Frame, Hold, World, lock};

pub const SESSIONS: usize = 3;

#[derive(Debug, Clone, Copy)]
pub enum Target {
    /// The thread's running run, as the daemon shows it.
    Current,
    /// The n-th newest run of the thread, running or not.
    Earlier(usize),
}

#[derive(Debug, Clone, Copy)]
pub enum Action {
    Send(usize),
    Stop(usize, Target),
    /// Repeats an earlier request with its id, as a client does after a reconnect.
    Replay(usize),
    /// Answers every pending approval the daemon shows.
    Answer,
    /// Applies up to n queued backend events, as the daemon's store worker does when it gets to them.
    Drain(usize),
    Wait(u64),
    /// Moves one running execution on by a step.
    Advance(usize),
    /// Runs session n's execution until it ends or waits for a permission.
    Finish(usize),
    /// Runs session n's execution to its terminal event (or a permission), and leaves it settling.
    End(usize),
    /// Runs every subagent's period until it ends or waits for a permission (scripted only).
    FinishChildren,
    /// Delivers the reports of children whose periods ended (scripted only).
    Reports,
    /// Publishes up to n stored events.
    Publish(usize),
    /// Publishes all stored events but the last n.
    PublishBut(usize),
    SelfStart(usize),
    /// OpenCode retitles session n.
    Rename(usize),
    /// The next model step in session n fails.
    FailStep(usize),
    /// OpenCode asks permission in session n on its own.
    StandaloneAsk(usize),
    /// The user renames thread n, which makes its title theirs.
    UserRename(usize),
    StreamDown,
    StreamUp,
    ServerDown,
    ServerUp,
    Hold(Hold, bool),
    /// Approvals: sets thread n's runtime mode to mode m of [`RuntimeMode::ALL`].
    Mode(usize, usize),
}

pub struct Report {
    pub violations: Vec<String>,
    /// What happened, for the determinism check.
    pub trace: Vec<String>,
}

type Answer = Result<Reply, RpcError>;

struct Request {
    id: RequestId,
    command: Command,
    answer: Option<Answer>,
    replays: Vec<Option<Answer>>,
}

#[derive(Default)]
struct Client {
    requests: Vec<Request>,
    /// Every run a Stop was issued for.
    stops: BTreeSet<RunId>,
    answered: BTreeSet<String>,
    /// The answer given to each ask, by id.
    decisions: BTreeMap<String, ApprovalDecision>,
    /// Asks answered again while settling.
    retried: BTreeSet<String>,
}

pub struct Sim {
    rng: Rng,
    world: world::Shared,
    shared: Arc<Shared>,
    orchestrator: Arc<Orchestrator<OpenCode>>,
    events: mpsc::UnboundedReceiver<BackendEvent>,
    threads: Vec<(ThreadId, SessionId)>,
    client: Arc<Mutex<Client>>,
    check: Checker,
    counter: usize,
    /// Approvals: what the daemon's policy said of each request when it first arrived, under the
    /// thread's mode and grants at that moment.
    arrivals: BTreeMap<String, Verdict>,
    /// The same, read just after the daemon applied it.
    decided: BTreeMap<String, Verdict>,
    /// Settling: the user answers only cards whose request still waits, so a card left waiting
    /// on a request that is gone shows.
    settling: bool,
    /// The run each request first came with from the backend: its period's, or none for one
    /// that is no period's own.
    first_run: BTreeMap<String, Option<RunId>>,
}

fn threads() -> Vec<(ThreadId, SessionId)> {
    (0..SESSIONS)
        .map(|n| (ThreadId(format!("t{n}")), SessionId(format!("ses_{n}"))))
        .collect()
}

fn store(threads: &[(ThreadId, SessionId)]) -> Store {
    let mut store = Store::open_in_memory().unwrap();
    let project = Project {
        id: "p".into(),
        name: "sim".into(),
        path: "/sim".into(),
        created_at: 0,
        sidebar: Default::default(),
        checkouts: Vec::new(),
        trust: Default::default(),
    };
    store
        .append(Batch {
            events: vec![Event::ProjectAdded { project }],
            ..Batch::default()
        })
        .unwrap();
    for (thread, session) in threads {
        let created = Thread {
            id: thread.clone(),
            project: "p".into(),
            title: thread.0.clone(),
            backend: "opencode".into(),
            model: None,
            status: ThreadStatus::Idle,
            created_at: 0,
            updated_at: 0,
            sidebar: Default::default(),
            workspace: None,
            pr: None,
            machine: None,
            runtime_mode: Default::default(),
            grants: Vec::new(),
            project_config: true,
        };
        store
            .append(Batch {
                events: vec![Event::ThreadCreated { thread: created }],
                session: Some((thread.clone(), "opencode".into(), session.clone())),
                ..Batch::default()
            })
            .unwrap();
    }
    store
}

/// Stands in for the stream reader and the supervisor: hands the world's frames to the session
/// tasks, in order.
async fn pump(shared: Weak<Shared>, mut frames: mpsc::UnboundedReceiver<Frame>) {
    while let Some(frame) = frames.recv().await {
        let Some(shared) = shared.upgrade() else { return };
        match frame {
            Frame::Event(event) => shared.live(event).await,
            Frame::Up => shared.stream_up().await,
            Frame::Down => shared.stream_down().await,
            Frame::ServerDown => {
                shared
                    .server_down("OpenCode stopped unexpectedly; FTLL is restarting it.")
                    .await
            }
            Frame::ServerUp(api) => shared.server_up(api, None).await,
        }
    }
}

impl Sim {
    pub fn world(&self) -> &world::Shared {
        &self.world
    }

    pub fn new(seed: u64, jitter: bool) -> Self {
        let threads = threads();
        let sessions: Vec<SessionId> = threads.iter().map(|(_, s)| s.clone()).collect();
        let (world, frames) = World::new(seed, jitter, &sessions);
        let (sink, events) = mpsc::unbounded_channel();
        let options = Options {
            wait_limit: Duration::from_secs(25),
            evict_after: Duration::from_secs(30),
            inbox: 16,
        };
        let (backend, shared) = OpenCode::with_api(World::api(&world), sink, options);
        // As the daemon does at start: every thread's session.
        backend.know(sessions.iter().cloned());
        tokio::spawn(pump(Arc::downgrade(&shared), frames));
        let orchestrator = Orchestrator::new_inline(store(&threads), Some(Arc::new(backend))).unwrap();
        tokio::spawn(orchestrator.clone().keep_titles());
        lock(&world).stream_up();
        Self {
            rng: Rng::new(seed.wrapping_mul(31).wrapping_add(7)),
            world,
            shared,
            orchestrator,
            events,
            threads,
            client: Arc::default(),
            check: Checker::default(),
            counter: 0,
            arrivals: BTreeMap::new(),
            decided: BTreeMap::new(),
            settling: false,
            first_run: BTreeMap::new(),
        }
    }

    fn issue(&mut self, command: Command) {
        self.counter += 1;
        let id = RequestId(format!("req-{}", self.counter));
        if let Command::RunInterrupt { run, .. } = &command {
            let n = self.check.name(&run.0);
            self.check.trace.push(format!("  stop run {n}"));
            self.client.lock().unwrap().stops.insert(run.clone());
        }
        let index = {
            let mut client = self.client.lock().unwrap();
            client.requests.push(Request {
                id: id.clone(),
                command: command.clone(),
                answer: None,
                replays: Vec::new(),
            });
            client.requests.len() - 1
        };
        let (orchestrator, client) = (self.orchestrator.clone(), self.client.clone());
        tokio::spawn(async move {
            let answer = orchestrator.handle(id, command).await;
            client.lock().unwrap().requests[index].answer = Some(answer);
        });
    }

    fn replay(&mut self, pick: usize) {
        let (id, command, slot) = {
            let mut client = self.client.lock().unwrap();
            if client.requests.is_empty() {
                return;
            }
            let index = pick % client.requests.len();
            let request = &mut client.requests[index];
            request.replays.push(None);
            (
                request.id.clone(),
                request.command.clone(),
                (index, request.replays.len() - 1),
            )
        };
        let (orchestrator, client) = (self.orchestrator.clone(), self.client.clone());
        tokio::spawn(async move {
            let answer = orchestrator.handle(id, command).await;
            client.lock().unwrap().requests[slot.0].replays[slot.1] = Some(answer);
        });
    }

    async fn runs_of(&self, thread: &ThreadId) -> Vec<(RunId, bool)> {
        let thread = thread.clone();
        self.orchestrator
            .read(move |store| {
                let snapshot = store.thread_snapshot(&thread).unwrap().unwrap();
                snapshot
                    .runs
                    .iter()
                    .map(|run| (run.id.clone(), run.ended_at.is_none()))
                    .collect()
            })
            .await
    }

    /// The approvals the daemon shows as waiting, and whether each offers "always allow".
    async fn pending_approvals(&self) -> Vec<(ThreadId, String, bool)> {
        let threads: Vec<ThreadId> = self.threads.iter().map(|(t, _)| t.clone()).collect();
        self.orchestrator
            .read(move |store| {
                let mut out = Vec::new();
                for thread in threads {
                    let snapshot = store.thread_snapshot(&thread).unwrap().unwrap();
                    for item in snapshot.items {
                        if let TurnItemBody::ApprovalRequest {
                            approval,
                            decision: None,
                            always,
                            ..
                        } = item.body
                            && item.status == ItemStatus::Running
                        {
                            out.push((thread.clone(), approval.0, !always.is_empty()));
                        }
                    }
                }
                out
            })
            .await
    }

    pub async fn act(&mut self, action: Action) {
        self.check.trace.push(format!("{action:?}"));
        match action {
            Action::Send(thread) => {
                let thread = self.threads[thread % SESSIONS].0.clone();
                let text = format!("prompt {}", self.counter + 1);
                self.issue(Command::MessageSend { thread, text });
            }
            Action::Stop(thread, target) => {
                let thread = self.threads[thread % SESSIONS].0.clone();
                let runs = self.runs_of(&thread).await;
                let run = match target {
                    Target::Current => runs
                        .iter()
                        .rev()
                        .find(|(_, open)| *open)
                        .map(|(id, _)| id.clone()),
                    Target::Earlier(n) => runs.iter().rev().nth(n).map(|(id, _)| id.clone()),
                };
                if let Some(run) = run {
                    self.issue(Command::RunInterrupt { thread, run });
                }
            }
            Action::Replay(pick) => self.replay(pick),
            Action::Answer => {
                let waiting = lock(&self.world).pending();
                for (thread, approval, offers_always) in self.pending_approvals().await {
                    if self.settling && !waiting.contains(&approval) {
                        continue;
                    }
                    if !self.client.lock().unwrap().answered.insert(approval.clone()) {
                        continue;
                    }
                    // As the UI does: "always allow" only where the request offers it.
                    let decision = match self.rng.below(3) {
                        0 => ApprovalDecision::Once,
                        1 if offers_always => ApprovalDecision::Always,
                        1 => ApprovalDecision::Once,
                        _ => ApprovalDecision::Reject,
                    };
                    self.client
                        .lock()
                        .unwrap()
                        .decisions
                        .insert(approval.clone(), decision);
                    self.issue(Command::ApprovalRespond {
                        thread,
                        approval: approval.as_str().into(),
                        decision,
                    });
                }
            }
            Action::Drain(max) => {
                let mut batch = Vec::new();
                while batch.len() < max {
                    match self.events.try_recv() {
                        Ok(event) => batch.push(event),
                        Err(_) => break,
                    }
                }
                self.note(&batch);
                self.note_arrivals(&batch, false).await;
                if !batch.is_empty() {
                    self.orchestrator.on_backend(batch.clone()).await;
                    self.note_arrivals(&batch, true).await;
                }
            }
            Action::Wait(ms) => tokio::time::sleep(Duration::from_millis(ms)).await,
            Action::Advance(pick) => {
                let mut w = lock(&self.world);
                let running = w.running();
                if !running.is_empty() {
                    let index = running[pick % running.len()];
                    w.advance(index);
                }
            }
            Action::Finish(session) => {
                let mut w = lock(&self.world);
                let session = &self.threads[session % SESSIONS].1.0;
                for _ in 0..200 {
                    let Some(index) = w.running().into_iter().find(|i| w.session_of(*i) == session) else {
                        break;
                    };
                    w.advance(index);
                }
            }
            Action::End(session) => {
                let mut w = lock(&self.world);
                let session = &self.threads[session % SESSIONS].1.0;
                for _ in 0..200 {
                    let Some(index) = w.running().into_iter().find(|i| w.session_of(*i) == session) else {
                        break;
                    };
                    if w.executions[index].ending.is_some() || w.blocked(index) {
                        break;
                    }
                    w.advance(index);
                }
            }
            Action::FinishChildren => lock(&self.world).finish_children(),
            Action::Reports => lock(&self.world).deliver_reports(),
            Action::Publish(n) => lock(&self.world).flush(n),
            Action::PublishBut(n) => {
                let mut w = lock(&self.world);
                let len = w.outbox_len();
                w.flush(len.saturating_sub(n));
            }
            Action::SelfStart(session) => {
                let session = self.threads[session % SESSIONS].1.0.clone();
                lock(&self.world).self_start(&session);
            }
            Action::Rename(session) => {
                let session = self.threads[session % SESSIONS].1.0.clone();
                lock(&self.world).rename(&session);
            }
            Action::FailStep(session) => {
                let session = self.threads[session % SESSIONS].1.0.clone();
                lock(&self.world).fail_next_step(&session);
            }
            Action::StandaloneAsk(session) => {
                let session = self.threads[session % SESSIONS].1.0.clone();
                lock(&self.world).standalone_ask(&session);
            }
            Action::UserRename(thread) => {
                let thread = self.threads[thread % SESSIONS].0.clone();
                let title = format!("user-{}", self.counter + 1);
                self.issue(Command::ThreadRename { thread, title });
            }
            Action::StreamDown => lock(&self.world).stream_down(),
            Action::StreamUp => lock(&self.world).stream_up(),
            Action::ServerDown => lock(&self.world).server_down(),
            Action::ServerUp => World::server_up(&self.world),
            Action::Hold(hold, on) => lock(&self.world).hold(hold, on),
            Action::Mode(thread, mode) => {
                let thread = self.threads[thread % SESSIONS].0.clone();
                let mode = RuntimeMode::ALL[mode % RuntimeMode::ALL.len()];
                self.issue(Command::ThreadRuntimeModeSet { thread, mode });
            }
        }
        self.observe().await;
        // Transcript: what the backend holds stays within its budget.
        let held = self.shared.held.bytes();
        if held > ftll_opencode::held::TOTAL_BYTES {
            self.check
                .violations
                .push(format!("the backend holds {held} bytes, past its budget"));
        }
        // Transcript: a call's card closes only once the child's period that took its prompt has
        // ended (and not while the prompt waits to be taken).
        {
            let w = lock(&self.world);
            for item in self.check.items.values() {
                let TurnItemBody::Subagent { description, .. } = &item.body else {
                    continue;
                };
                let Some(call) = description.strip_prefix("call ").and_then(|id| w.calls.get(id)) else {
                    continue;
                };
                if item.status == ItemStatus::Running {
                    continue;
                }
                let working = call
                    .served_by
                    .filter(|_| !call.late)
                    .is_some_and(|served| w.executions[served].ending.is_none());
                // A prompt waits to be taken only by a child that runs; an idle child's waits for
                // whatever wakes it next, if anything does. Once its call's run is over, a later period
                // that takes it takes a leftover.
                let waiting = call.served_by.is_none()
                    && w.executions[call.caller].ending.is_none()
                    && w.runs(&call.child)
                    && call.prompt.as_ref().is_some_and(|id| w.waiting(&call.child, id));
                let swapped = description
                    .strip_prefix("call ")
                    .is_some_and(|id| w.paired_by_order(id));
                if (working || waiting) && !swapped && !self.check.early_cards.contains(&item.id) {
                    self.check.early_cards.insert(item.id.clone());
                    self.check.violations.push(format!(
                        "{description}'s card closed {:?} while its child {} still {} (period {:?})",
                        item.status,
                        call.child,
                        if working {
                            "works on it"
                        } else {
                            "has its prompt waiting"
                        },
                        call.served_by,
                    ));
                }
            }
        }
        self.check_titles().await;
    }

    /// Each thread's title and who owns it, as the daemon shows them.
    async fn thread_titles(&self) -> Vec<(ThreadId, SessionId, String, TitleSource)> {
        let threads = self.threads.clone();
        self.orchestrator
            .read(move |store| {
                threads
                    .into_iter()
                    .map(|(thread, session)| {
                        let shown = store.thread(&thread).unwrap().unwrap();
                        (thread, session, shown.title, shown.sidebar.title_source)
                    })
                    .collect()
            })
            .await
    }

    /// What the user asked each thread to be called, from the client's own requests: the title of
    /// the newest rename the daemon answered, and those of renames issued after it, not yet
    /// answered, which may have landed already. A thread with no answered rename is absent.
    fn user_titles(&self) -> BTreeMap<ThreadId, (String, Vec<String>)> {
        let client = self.client.lock().unwrap();
        let mut out: BTreeMap<ThreadId, (String, Vec<String>)> = BTreeMap::new();
        for request in &client.requests {
            let Command::ThreadRename { thread, title } = &request.command else {
                continue;
            };
            match &request.answer {
                Some(Ok(_)) => {
                    out.insert(thread.clone(), (title.clone(), Vec::new()));
                }
                None => {
                    if let Some((_, pending)) = out.get_mut(thread) {
                        pending.push(title.clone());
                    }
                }
                Some(Err(_)) => {}
            }
        }
        out
    }

    /// Once the user titled a thread, it stays theirs and shows exactly their newest title: never
    /// one OpenCode chose, nor an older one of theirs.
    async fn check_titles(&mut self) {
        let expected = self.user_titles();
        for (thread, _, title, source) in self.thread_titles().await {
            let Some((latest, pending)) = expected.get(&thread) else {
                continue;
            };
            if source != TitleSource::User {
                self.check.violations.push(format!(
                    "{thread} was titled by the user but its title is {source:?}"
                ));
            }
            if title != *latest && !pending.contains(&title) {
                self.check.violations.push(format!(
                    "{thread} shows {title:?}, but the user's newest title is {latest:?}"
                ));
            }
        }
    }

    /// Approvals: notes what the daemon's policy says of each request in `batch` arriving for the
    /// first time, under its thread's mode and grants now, just before the daemon applies it. The
    /// store runs inline, so nothing changes between this read and the daemon's own.
    ///
    /// The daemon decides as it applies the batch; a mode change the simulation sent may land
    /// between this read and that, so the verdict is read again `after`: the daemon's is one of
    /// the two.
    async fn note_arrivals(&mut self, batch: &[BackendEvent], after: bool) {
        for event in batch {
            if let ftll_backend::BackendEventKind::Item {
                status: ItemStatus::Running,
                body: TurnItemBody::ApprovalRequest { approval, .. },
                ..
            } = &event.kind
                // A subagent's own session task reports it too, but no thread owns that session:
                // the daemon goes by what the thread's session reports.
                && self.threads.iter().any(|(_, s)| *s == event.session)
                && !after
            {
                self.first_run
                    .entry(approval.0.clone())
                    .or_insert_with(|| event.run.clone());
            }
            let ftll_backend::BackendEventKind::Item {
                status: ItemStatus::Running,
                body:
                    TurnItemBody::ApprovalRequest {
                        approval,
                        action,
                        resources,
                        decision: None,
                        ..
                    },
                ..
            } = &event.kind
            else {
                continue;
            };
            let noted = if after { &self.decided } else { &self.arrivals };
            if noted.contains_key(&approval.0) {
                continue;
            }
            let Some((thread, _)) = self.threads.iter().find(|(_, s)| *s == event.session).cloned() else {
                continue;
            };
            let owner = self
                .orchestrator
                .read(move |store| store.thread(&thread).unwrap())
                .await;
            if let Some(owner) = owner {
                let verdict = policy::decide(owner.runtime_mode, &owner.grants, action, resources);
                let noted = if after {
                    &mut self.decided
                } else {
                    &mut self.arrivals
                };
                noted.insert(approval.0.clone(), verdict);
            }
        }
    }

    /// While settling: answers again, as before, any ask the daemon shows that OpenCode still
    /// holds (an earlier answer failed, around a restart say), as a user would.
    async fn answer_again(&mut self) {
        let pending = lock(&self.world).pending();
        for (thread, approval, _) in self.pending_approvals().await {
            let decision = self.client.lock().unwrap().decisions.get(&approval).copied();
            if let Some(decision) = decision
                && pending.contains(&approval)
                && !self.client.lock().unwrap().retried.contains(&approval)
            {
                self.client.lock().unwrap().retried.insert(approval.clone());
                self.issue(Command::ApprovalRespond {
                    thread,
                    approval: approval.as_str().into(),
                    decision,
                });
            }
        }
    }

    /// Checks the daemon's new log events.
    async fn observe(&mut self) {
        let after = Seq(self.check.after);
        let threads: Vec<ThreadId> = self.threads.iter().map(|(t, _)| t.clone()).collect();
        let records = self
            .orchestrator
            .read(move |store| {
                // Each thread's stream carries its items; merged, they are the log's order.
                let mut records: Vec<_> = threads
                    .iter()
                    .flat_map(|t| store.events_after(after, Some(t)).unwrap())
                    .collect();
                records.sort_by_key(|r| r.seq);
                records
            })
            .await;
        self.check.step(records);
    }

    pub fn random_action(&mut self) -> Action {
        let (server_up, stream_up) = {
            let w = lock(&self.world);
            (w.server_up, w.stream_up)
        };
        let r = &mut self.rng;
        let weights = [
            12,                            // send
            6,                             // stop current
            2,                             // stop earlier
            3,                             // replay
            5,                             // answer
            14,                            // drain
            10,                            // wait
            22,                            // advance
            14,                            // publish
            2,                             // self-start
            if stream_up { 3 } else { 0 }, // stream down
            if server_up && !stream_up { 6 } else { 0 },
            if server_up { 1 } else { 0 },
            if server_up { 0 } else { 6 },
            2, // rename
            1, // a step fails
            1, // an ask on its own
            2, // user rename
            3, // mode
        ];
        match r.weighted(&weights) {
            0 => Action::Send(r.index(SESSIONS)),
            1 => Action::Stop(r.index(SESSIONS), Target::Current),
            2 => Action::Stop(r.index(SESSIONS), Target::Earlier(1 + r.index(3))),
            3 => Action::Replay(r.index(1000)),
            4 => Action::Answer,
            5 => Action::Drain(1 + r.index(20)),
            6 => Action::Wait(r.below(400)),
            // Subagents' periods run too: more running than threads.
            7 => Action::Advance(r.index(4 * SESSIONS)),
            8 => Action::Publish(1 + r.index(6)),
            9 => Action::SelfStart(r.index(SESSIONS)),
            10 => Action::StreamDown,
            11 => Action::StreamUp,
            12 => Action::ServerDown,
            13 => Action::ServerUp,
            14 => Action::Rename(r.index(SESSIONS)),
            15 => Action::FailStep(r.index(SESSIONS)),
            16 => Action::StandaloneAsk(r.index(SESSIONS)),
            17 => Action::UserRename(r.index(SESSIONS)),
            _ => Action::Mode(r.index(SESSIONS), r.index(4)),
        }
    }

    pub async fn pause(&mut self) {
        let ms = self.rng.below(60);
        tokio::time::sleep(Duration::from_millis(ms)).await;
    }

    async fn drain_all(&mut self) {
        let mut batch = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            batch.push(event);
        }
        self.note(&batch);
        self.note_arrivals(&batch, false).await;
        if !batch.is_empty() {
            self.orchestrator.on_backend(batch.clone()).await;
            self.note_arrivals(&batch, true).await;
        }
    }

    /// Traces what the backend reported, with run ids named in order of appearance.
    fn note(&mut self, batch: &[BackendEvent]) {
        for event in batch {
            let run = event.run.as_ref().map(|run| self.check.name(&run.0));
            // Keys may carry random ids: named in order of appearance, so traces compare.
            let kind = match &event.kind {
                ftll_backend::BackendEventKind::Item {
                    key, status, parent, ..
                } => {
                    // `FTLL_SIM_KEYS` shows backend keys and parents too (they hold random ids,
                    // so a trace with them doesn't compare across runs).
                    if std::env::var_os("FTLL_SIM_KEYS").is_some() {
                        format!(
                            "item key {} {key} {status:?} parent {parent:?}",
                            self.check.name(key)
                        )
                    } else {
                        format!("item key {} {status:?}", self.check.name(key))
                    }
                }
                ftll_backend::BackendEventKind::TextDelta { key, .. } => {
                    format!("delta key {}", self.check.name(key))
                }
                other => format!("{other:?}"),
            };
            self.check
                .trace
                .push(format!("  backend {} run {run:?}: {kind}", event.session));
        }
    }

    async fn open_runs(&self) -> Vec<RunId> {
        let threads: Vec<ThreadId> = self.threads.iter().map(|(t, _)| t.clone()).collect();
        self.orchestrator
            .read(move |store| {
                threads
                    .iter()
                    .flat_map(|t| store.thread_snapshot(t).unwrap().unwrap().runs)
                    .filter(|run| run.ended_at.is_none())
                    .map(|run| run.id)
                    .collect()
            })
            .await
    }

    /// Lets everything finish: faults stop, the server and stream come back, executions run to
    /// their end, approvals the daemon shows are answered. Returns what is still unfinished.
    async fn settle(&mut self) -> Vec<String> {
        {
            let mut w = lock(&self.world);
            w.hold(Hold::Interrupts, false);
            w.hold(Hold::Messages, false);
        }
        World::server_up(&self.world);
        lock(&self.world).stream_up();
        self.settling = true;
        let mut quiet = 0;
        for _ in 0..3000 {
            {
                let mut w = lock(&self.world);
                w.deliver_reports();
                for index in w.running() {
                    w.advance(index);
                }
                w.flush(usize::MAX);
            }
            self.act(Action::Answer).await;
            self.answer_again().await;
            tokio::time::sleep(Duration::from_millis(100)).await;
            let before = self.check.after;
            self.drain_all().await;
            self.observe().await;
            // No call out either, nor a child's report: a slow read-back may still change what is
            // shown. Approvals: anything the daemon recorded (a card a late read-back found, say)
            // is progress, and restarts the quiet count.
            let moved = self.check.after != before;
            let done = !moved
                && {
                    let w = lock(&self.world);
                    w.running().is_empty() && w.outbox_empty() && w.in_flight == 0 && w.reports_idle()
                }
                && self
                    .client
                    .lock()
                    .unwrap()
                    .requests
                    .iter()
                    .all(|r| r.answer.is_some() && r.replays.iter().all(Option::is_some))
                && self.events.is_empty()
                && self.open_runs().await.is_empty();
            quiet = if done { quiet + 1 } else { 0 };
            // Quiet for a while: retries and read-backs had their chance, reads that answered
            // after FTLL's deadline included.
            if quiet >= 300 {
                return Vec::new();
            }
        }
        let mut stuck = Vec::new();
        {
            let w = lock(&self.world);
            for index in w.running() {
                stuck.push(format!(
                    "execution {index} in {} never finished (pending asks {:?})",
                    w.session_of(index),
                    w.pending()
                ));
            }
        }
        for run in self.open_runs().await {
            stuck.push(format!("run {run} never ended"));
        }
        for request in &self.client.lock().unwrap().requests {
            if request.answer.is_none() || request.replays.iter().any(Option::is_none) {
                stuck.push(format!("{:?} never answered", request.command));
            }
        }
        stuck
    }

    pub async fn finish(mut self) -> Report {
        let mut violations = self.settle().await;
        violations.extend(self.final_checks().await);
        violations.extend(self.approval_checks().await);
        violations.extend(self.title_checks().await);
        violations.extend(self.tasks_wind_down().await);
        violations.extend(lock(&self.world).violations.clone());
        violations.extend(self.check.violations.clone());
        let mut trace = std::mem::take(&mut lock(&self.world).trace);
        trace.extend(std::mem::take(&mut self.check.trace));
        Report { violations, trace }
    }

    async fn tasks_wind_down(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        // Transcript: every period is over, so no shell is read any more.
        let reads = lock(&self.world).shell_reads;
        tokio::time::sleep(Duration::from_secs(3600)).await;
        let late = lock(&self.world).shell_reads - reads;
        if late > 0 {
            out.push(format!("shells were read {late} times after every period ended"));
        }
        if self.shared.tasks() != 0 {
            out.push(format!(
                "{} idle session tasks were never evicted: {:?}",
                self.shared.tasks(),
                self.shared.task_ids()
            ));
        }
        let wakeups = self.shared.wakeups();
        tokio::time::sleep(Duration::from_secs(3600)).await;
        if self.shared.wakeups() != wakeups {
            out.push(format!(
                "session tasks woke {} times in an hour with nothing to do",
                self.shared.wakeups() - wakeups
            ));
        }
        // Waking every idle session must leave no task behind once it is idle again.
        let weak = Arc::downgrade(&self.shared);
        for (_, session) in &self.threads {
            drop(self.shared.session(session));
        }
        let shared = std::mem::replace(
            &mut self.shared,
            Arc::new(Shared::with_api(
                World::api(&self.world),
                mpsc::unbounded_channel().0,
                Options {
                    wait_limit: Duration::ZERO,
                    evict_after: Duration::ZERO,
                    inbox: 1,
                },
            )),
        );
        drop(shared);
        let orchestrator = std::mem::replace(
            &mut self.orchestrator,
            Orchestrator::new_inline(Store::open_in_memory().unwrap(), None).unwrap(),
        );
        drop(orchestrator);
        self.events.close();
        tokio::time::sleep(Duration::from_secs(1)).await;
        if weak.upgrade().is_some() {
            out.push("session tasks outlived the backend and the daemon".into());
        }
        out
    }

    /// Titles agree, even ones that changed while the stream was down: a thread whose title is
    /// OpenCode's shows OpenCode's, and OpenCode comes to show the title of a thread the user
    /// titled, written back. The writes then stop, and never storm.
    async fn title_checks(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        let mut left = Vec::new();
        // Write-backs retry with backoff up to five minutes: half an hour to converge.
        for _ in 0..1800 {
            left.clear();
            let titles = lock(&self.world).titles();
            let expected = self.user_titles();
            for (thread, session, shown, source) in self.thread_titles().await {
                let opencode = titles.get(&session.0).cloned().flatten();
                // Settled, every rename is answered: the user's newest title is the one.
                if let Some((latest, _)) = expected.get(&thread)
                    && (source != TitleSource::User || shown != *latest)
                {
                    left.push(format!(
                        "thread {thread} ({source:?}) is titled {shown:?}, the user's newest is {latest:?}"
                    ));
                }
                let agree = match source {
                    TitleSource::User => opencode.as_deref() == Some(shown.as_str()),
                    TitleSource::Auto => opencode.is_none_or(|title| title == shown),
                };
                if !agree {
                    left.push(format!(
                        "thread {thread} ({source:?}) is titled {shown:?}, OpenCode says {:?}",
                        titles.get(&session.0).cloned().flatten()
                    ));
                }
            }
            if left.is_empty() {
                break;
            }
            lock(&self.world).flush(usize::MAX);
            tokio::time::sleep(Duration::from_secs(1)).await;
            self.drain_all().await;
        }
        out.append(&mut left);
        let writes = lock(&self.world).title_writes.clone();
        tokio::time::sleep(Duration::from_secs(1800)).await;
        lock(&self.world).flush(usize::MAX);
        self.drain_all().await;
        let later = lock(&self.world).title_writes.clone();
        if later != writes {
            out.push(format!(
                "title writes went on after the titles agreed: {writes:?} then {later:?}"
            ));
        }
        // Each user rename, OpenCode retitle or restart may call for a few writes; more is a storm.
        let renames: BTreeMap<ThreadId, u64> = {
            let client = self.client.lock().unwrap();
            let mut renames = BTreeMap::new();
            for request in &client.requests {
                if let Command::ThreadRename { thread, .. } = &request.command {
                    *renames.entry(thread.clone()).or_default() += 1 + request.replays.len() as u64;
                }
            }
            renames
        };
        let (downs, retitles) = {
            let w = lock(&self.world);
            let downs = w.trace.iter().filter(|t| t.as_str() == "server down").count() as u64;
            let mut retitles: BTreeMap<String, u64> = BTreeMap::new();
            for line in &w.trace {
                if let Some((session, _)) = line.split_once(" renamed ") {
                    *retitles.entry(session.to_owned()).or_default() += 1;
                }
            }
            (downs, retitles)
        };
        for (thread, session) in &self.threads {
            let count = later.get(&session.0).copied().unwrap_or(0);
            let causes = renames.get(thread).copied().unwrap_or(0)
                + retitles.get(&session.0).copied().unwrap_or(0)
                + downs;
            let bound = 12 * causes + 12;
            if count > bound {
                out.push(format!(
                    "{count} title writes to {session}, more than {bound}: a storm"
                ));
            }
        }
        out
    }

    /// Approvals: what must hold of every request once everything settled.
    async fn approval_checks(&self) -> Vec<String> {
        let mut out = Vec::new();
        // Each thread's grants: the sim never revokes one, so these are every grant it made.
        let mut grants = BTreeMap::new();
        for (thread, _) in &self.threads {
            let t = thread.clone();
            let held = self
                .orchestrator
                .read(move |store| store.thread(&t).unwrap())
                .await
                .map(|t| t.grants)
                .unwrap_or_default();
            grants.insert(thread.clone(), held);
        }
        let w = lock(&self.world);
        let waiting = w.pending();
        let client = self.client.lock().unwrap();
        // The user's answer is what the server got, if it got what the user chose ("once" for an
        // "always allow"), whatever the answer's own reply said (it may be lost with its server).
        let answered_by_user: BTreeSet<String> = client
            .requests
            .iter()
            .filter_map(|r| match &r.command {
                Command::ApprovalRespond {
                    approval, decision, ..
                } => {
                    let sent = match decision {
                        ApprovalDecision::Always => ApprovalDecision::Once,
                        decision => *decision,
                    };
                    let got = w.replies.get(&approval.0);
                    (matches!(r.answer, Some(Ok(_))) || got == Some(&sent)).then(|| approval.0.clone())
                }
                _ => None,
            })
            .collect();
        let cards: BTreeMap<String, &TurnItem> = self
            .check
            .items
            .values()
            .filter_map(|item| match &item.body {
                TurnItemBody::ApprovalRequest { approval, .. } => Some((approval.0.clone(), item)),
                _ => None,
            })
            .collect();
        let asks = w
            .executions
            .iter()
            .flat_map(|e| e.asks.iter().map(|(id, _)| id))
            .chain(w.standalone.iter().map(|(id, _, _)| id));
        {
            for id in asks {
                let card = cards.get(id);
                // Rejected by OpenCode with a sibling the user rejected: answered by the user.
                let replied = w.replies.contains_key(id) && !w.batch_rejected.contains(id);
                let by_user = answered_by_user.contains(id);
                // What the policy said when the daemon decided: before or after applying it.
                let arrival = match (self.arrivals.get(id), self.decided.get(id)) {
                    (Some(Verdict::Allow), _) | (_, Some(Verdict::Allow)) => Some(&Verdict::Allow),
                    (before, _) => before,
                };
                match card {
                    // Never neither, never both: a request answered with no card and no user
                    // answer was let through, so the policy must have allowed it when it arrived.
                    None if replied && !by_user && arrival != Some(&Verdict::Allow) => out.push(format!(
                        "ask {id} was answered unasked; at arrival the policy said {arrival:?}"
                    )),
                    // And one that still waits with no card is in front of nobody.
                    None if !replied && waiting.contains(id) => out.push(format!(
                        "ask {id} still waits, but no card shows it ({arrival:?})"
                    )),
                    // One the policy let through is answered, not shown. Only a reply that never
                    // went (its server down, say) leaves it to show, so the user sees it; so does
                    // one whose answer FTLL never got (its server died, or it landed after FTLL
                    // gave up), which then ends as the server says.
                    Some(_)
                        if arrival == Some(&Verdict::Allow) && replied && !by_user && !w.reply_lost(id) =>
                    {
                        out.push(format!(
                            "ask {id} was let through on arrival, yet also shows as a card"
                        ))
                    }
                    // A card's request is answered through the card: by the user, or by a grant
                    // the user made that covers it, checked here on its own, whatever the card
                    // records. Except one whose reply's answer FTLL never got: it couldn't tell
                    // it went, and the card ends as the server says.
                    Some(card)
                        if replied
                            && !by_user
                            && !w.reply_lost(id)
                            && !match &card.body {
                                TurnItemBody::ApprovalRequest {
                                    action, resources, ..
                                } => grants
                                    .get(&card.thread)
                                    .is_some_and(|held| policy::granted(held, action, resources)),
                                _ => false,
                            } =>
                    {
                        out.push(format!(
                            "ask {id} was answered behind its card, and no grant covers it ({:?})",
                            card.status
                        ));
                    }
                    _ => {}
                }
            }
        }
        // No card waits on a request that is gone, once everything settled.
        for (id, card) in &cards {
            if card.status == ItemStatus::Running && !waiting.contains(id) {
                out.push(format!("card {id} still waits, but its request is gone"));
            }
        }
        out
    }

    async fn final_checks(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        let client = self.client.lock().unwrap();
        for request in &client.requests {
            for replay in request.replays.iter().flatten() {
                if Some(replay) != request.answer.as_ref() {
                    out.push(format!(
                        "a replay of {:?} answered {replay:?}, the original {:?}",
                        request.command, request.answer
                    ));
                }
            }
        }
        // Runs the daemon accepted, by prompt text.
        let mut accepted: BTreeMap<String, RunId> = BTreeMap::new();
        for request in &client.requests {
            if let (Command::MessageSend { text, .. }, Some(Ok(Reply::MessageSent { run, .. }))) =
                (&request.command, &request.answer)
            {
                accepted.insert(text.clone(), run.clone());
            }
        }
        let stops = client.stops.clone();
        let mut answers = client.decisions.clone();
        drop(client);
        for run in accepted.values() {
            let ends = self.check.ends.get(run).map_or(0, Vec::len);
            if ends != 1 {
                out.push(format!("accepted run {run} ended {ends} times"));
            }
        }
        let items: Vec<TurnItem> = self.check.items.values().cloned().collect();
        let w = lock(&self.world);
        // Approvals: a user's answer OpenCode refused, the request already answered by another
        // reply (an automatic one whose answer was lost with its server, say), shows what OpenCode
        // applied. FTLL sends an Always as Once (the grant is its own), so that is the user's.
        for (ask, applied) in &w.applied {
            let sent = |given: &ApprovalDecision| match given {
                ApprovalDecision::Always => ApprovalDecision::Once,
                other => *other,
            };
            if w.refused.contains(ask) && answers.get(ask).is_some_and(|given| sent(given) != *applied) {
                answers.insert(ask.clone(), *applied);
            }
        }
        let mut prompted = BTreeSet::new();
        // Each busy period's run, and how the period ended.
        let mut periods: BTreeMap<RunId, Ending> = BTreeMap::new();
        // Interrupted periods with nothing in the daemon that names their run (stopped before
        // they wrote anything), per session.
        let mut unnamed: BTreeMap<String, usize> = BTreeMap::new();
        // Which execution each run is: no two share one.
        let mut owners: BTreeMap<RunId, usize> = BTreeMap::new();
        let mut killed: Vec<(usize, RunId, Option<RunOutcome>)> = Vec::new();
        for (index, execution) in w.executions.iter().enumerate() {
            let replies: Vec<&TurnItem> = items
                .iter()
                .filter(|item| match &item.body {
                    // Long enough to name the execution: "[00012]".
                    TurnItemBody::AssistantMessage { text, .. } => {
                        text.len() >= 7 && execution.final_text.starts_with(text.as_str())
                    }
                    _ => false,
                })
                .collect();
            if replies.len() > 1 {
                out.push(format!("execution {index}'s reply is {} items", replies.len()));
            }
            // Transcript: a child session's period is no run of the thread's; its work is checked
            // against its call's card in `subagent_checks`. Its tools and asks show as any do.
            if execution.child {
                for (ask, _) in &execution.asks {
                    for item in &items {
                        if let TurnItemBody::ApprovalRequest {
                            approval,
                            decision: Some(shown),
                            ..
                        } = &item.body
                            && approval.0 == *ask
                            && let Some(given) = answers.get(ask)
                            && shown != given
                        {
                            out.push(format!("ask {ask} shows {shown:?}, answered {given:?}"));
                        }
                    }
                }
                for (id, command, finished) in &execution.tools {
                    let found: Vec<&TurnItem> = items
                        .iter()
                        .filter(|i| matches!(&i.body, TurnItemBody::CommandExecution { command: c, .. } if c == command))
                        .collect();
                    if found.len() > 1 {
                        out.push(format!("execution {index}'s tool {id} is {} items", found.len()));
                    }
                    // One whose ask was rejected failed (Approvals).
                    let shown = if execution.rejected.contains(id) {
                        found.len() == 1 && found[0].status == ItemStatus::Failed
                    } else {
                        found.len() == 1
                            && matches!(&found[0].body, TurnItemBody::CommandExecution { output: Some(o), .. } if *o == Execution::output(command))
                            && found[0].status == ItemStatus::Completed
                    };
                    // Relaxed for a server death (S2 backlog, from approvals; seed 4995): a child
                    // period whose server died after it started, its events held for a read-back
                    // the death voided, may show none of its tools; any it shows is right.
                    let lost = execution.epoch != w.epoch && found.is_empty();
                    if *finished && !shown && !lost {
                        out.push(format!("execution {index}'s tool {id} shows as {found:?}"));
                    }
                }
                continue;
            }
            prompted.extend(execution.prompts.iter().cloned());
            // A period that took a user's prompt is that user's run; one of OpenCode's own is the
            // run its reply is in.
            let ours: Vec<RunId> = execution
                .prompts
                .iter()
                .filter_map(|text| accepted.get(text).cloned())
                .collect();
            if ours.len() > 1 {
                out.push(format!("execution {index} took {} prompts of FTLL's", ours.len()));
            }
            // Where its work landed: its reply, else its first tool, else its first ask.
            let landed = replies
                .first()
                .and_then(|item| item.run.clone())
                .or_else(|| {
                    execution.tools.iter().find_map(|(_, command, _)| {
                        items.iter().find_map(|i| match &i.body {
                            TurnItemBody::CommandExecution { command: c, .. } if c == command => {
                                i.run.clone()
                            }
                            _ => None,
                        })
                    })
                })
                .or_else(|| {
                    execution.asks.iter().find_map(|(ask, _)| {
                        items.iter().find_map(|i| match &i.body {
                            TurnItemBody::ApprovalRequest { approval, .. } if approval.0 == *ask => {
                                i.run.clone()
                            }
                            _ => None,
                        })
                    })
                });
            let mut run = ours.first().cloned().or_else(|| landed.clone());
            // It asked before it took the prompt, so FTLL showed it as OpenCode's own: the user's
            // run joined it, and ends as it does.
            let mut joined = None;
            if execution.asked_first && landed.is_some() && landed != run {
                joined = run.take();
                run = landed.clone();
            }
            if let Some(run) = &run {
                if let Some(other) = owners.insert(run.clone(), index)
                    && !after_death(&w.executions, other, index)
                {
                    out.push(format!("executions {other} and {index} are both run {run}"));
                }
                if let Some(ending) = execution.ending {
                    periods.insert(run.clone(), ending);
                }
            }
            if let (Some(joined), Some(ending)) = (&joined, execution.ending) {
                periods.insert(joined.clone(), ending);
                let end = self.check.ends.get(joined).and_then(|e| e.first());
                if !fits(ending, end) {
                    out.push(format!(
                        "run {joined} joined execution {index}, which ended {ending:?}, but it ended {end:?}"
                    ));
                }
            }
            // Every ask shown is shown once, in its period's run, with the answer given.
            for (ask, _) in &execution.asks {
                for item in &items {
                    let TurnItemBody::ApprovalRequest {
                        approval, decision, ..
                    } = &item.body
                    else {
                        continue;
                    };
                    if approval.0 != *ask {
                        continue;
                    }
                    if run.is_some() && item.run != run {
                        out.push(format!(
                            "execution {index}'s ask {ask} landed in run {:?}, not {run:?}",
                            item.run
                        ));
                    }
                    if let (Some(shown), Some(given)) = (decision, answers.get(ask))
                        && shown != given
                    {
                        out.push(format!("ask {ask} shows {shown:?}, answered {given:?}"));
                    }
                }
            }
            if run.is_none() && execution.ending == Some(Ending::Interrupted) {
                *unnamed.entry(execution.session.clone()).or_default() += 1;
            }
            for item in &replies {
                if run.is_some() && item.run != run {
                    out.push(format!(
                        "execution {index}'s reply landed in run {:?}, not {run:?}",
                        item.run
                    ));
                }
            }
            let outcome = run
                .as_ref()
                .and_then(|run| self.check.ends.get(run))
                .and_then(|e| e.first());
            for (id, command, finished) in &execution.tools {
                let found: Vec<&TurnItem> = items
                    .iter()
                    .filter(|i| matches!(&i.body, TurnItemBody::CommandExecution { command: c, .. } if c == command))
                    .collect();
                if found.len() > 1 {
                    out.push(format!("execution {index}'s tool {id} is {} items", found.len()));
                }
                if let Some(item) = found.first()
                    && run.is_some()
                    && item.run != run
                {
                    out.push(format!(
                        "execution {index}'s tool {id} landed in run {:?}, not {run:?}",
                        item.run
                    ));
                }
                // A tool that finished keeps its result, however its period ended.
                // One whose ask was rejected failed (Approvals).
                let shown = if execution.rejected.contains(id) {
                    found.len() == 1 && found[0].status == ItemStatus::Failed
                } else {
                    found.len() == 1
                        && matches!(&found[0].body, TurnItemBody::CommandExecution { output: Some(o), .. } if *o == Execution::output(command))
                        && found[0].status == ItemStatus::Completed
                };
                if *finished && !shown {
                    out.push(format!("execution {index}'s tool {id} shows as {found:?}"));
                }
            }
            match execution.ending {
                Some(Ending::Completed) if execution.final_text.is_empty() => {}
                Some(Ending::Completed) => {
                    match replies.first() {
                        Some(item)
                            if matches!(&item.body, TurnItemBody::AssistantMessage { text, .. } if *text == execution.final_text)
                                && item.status == ItemStatus::Completed => {}
                        other => out.push(format!(
                            "execution {index} completed with {:?} but the daemon has {other:?}",
                            execution.final_text
                        )),
                    }
                    if run.is_some() && outcome != Some(&RunOutcome::Completed) {
                        out.push(format!(
                            "execution {index} completed but its run {run:?} ended {outcome:?}"
                        ));
                    }
                    for (ask, answered) in &execution.asks {
                        if !answered {
                            out.push(format!("execution {index} completed past unanswered ask {ask}"));
                        }
                    }
                }
                Some(Ending::Interrupted) => {
                    if run.is_some() && !matches!(outcome, Some(RunOutcome::Interrupted { .. })) {
                        out.push(format!(
                            "execution {index} was interrupted but its run ended {outcome:?}"
                        ));
                    }
                }
                Some(Ending::Killed) => {
                    // Relaxed for a server death (S2 backlog, from approvals; seed 973): its run has
                    // to end, and fail unless a period of its session carried it on (checked once
                    // every execution's run is known).
                    if let Some(run) = &run {
                        killed.push((index, run.clone(), outcome.cloned()));
                    }
                }
                Some(Ending::Failed) => {
                    if run.is_some() && !matches!(outcome, Some(RunOutcome::Failed { .. })) {
                        out.push(format!(
                            "execution {index} failed but its run {run:?} ended {outcome:?}"
                        ));
                    }
                }
                None => out.push(format!("execution {index} never ended")),
            }
        }
        for (index, run, outcome) in killed {
            let carried = owners
                .get(&run)
                .is_some_and(|&last| after_death(&w.executions, index, last));
            match outcome {
                None => out.push(format!(
                    "execution {index} died with its server and its run {run} never ended"
                )),
                Some(RunOutcome::Failed { .. }) => {}
                Some(_) if carried => {}
                outcome => out.push(format!(
                    "execution {index} died with its server but its run ended {outcome:?}"
                )),
            }
        }
        // A run ends interrupted only if its period was interrupted, or a Stop for it withdrew its
        // prompt before any period took it.
        let thread_session: BTreeMap<ThreadId, String> = self
            .threads
            .iter()
            .map(|(thread, session)| (thread.clone(), session.0.clone()))
            .collect();
        for (run, ends) in &self.check.ends {
            let Some(RunOutcome::Interrupted { reason }) = ends.first() else {
                continue;
            };
            let session = self
                .check
                .threads
                .get(run)
                .and_then(|thread| thread_session.get(thread))
                .cloned()
                .unwrap_or_default();
            match periods.get(run) {
                Some(Ending::Interrupted) => {}
                Some(ending) => out.push(format!(
                    "run {run} ended Interrupted ({reason}) but its period was {ending:?}"
                )),
                None if stops.contains(run) => {}
                None => match unnamed.get_mut(&session) {
                    // A period stopped before it wrote anything: this run is one of those.
                    Some(left) if *left > 0 => *left -= 1,
                    _ => out.push(format!(
                        "run {run} ended Interrupted ({reason}) with no Stop for it and no interrupted period"
                    )),
                },
            }
        }
        for (text, run) in &accepted {
            let end = self.check.ends.get(run).and_then(|e| e.first());
            if !prompted.contains(text) && matches!(end, Some(RunOutcome::Completed)) {
                out.push(format!(
                    "run {run} completed but its prompt never reached OpenCode"
                ));
            }
            if w.withdrawn.contains(text) && !matches!(end, Some(RunOutcome::Interrupted { .. })) {
                out.push(format!("run {run}'s prompt was withdrawn but it ended {end:?}"));
            }
        }
        let mut approvals: BTreeMap<String, usize> = BTreeMap::new();
        for item in &items {
            if let TurnItemBody::ApprovalRequest { approval, .. } = &item.body {
                *approvals.entry(approval.0.clone()).or_default() += 1;
            }
        }
        for (approval, count) in &approvals {
            if *count > 1 {
                out.push(format!("approval {approval} is {count} items"));
            }
        }
        // An ask made on its own is shown; one still pending is never dropped.
        let pending = w.pending();
        for (ask, session, _) in &w.standalone {
            if pending.contains(ask) && !approvals.contains_key(ask) {
                out.push(format!(
                    "standalone ask {ask} in {session} is pending but not shown"
                ));
            }
        }
        out.extend(subagent_checks(&w, &items));
        // Nothing FTLL sent is left for OpenCode to run unseen.
        let abandoned = w.inbox_prompts();
        if !abandoned.is_empty() {
            out.push(format!(
                "quiescent daemon abandoned executable inbox prompts: {abandoned:?}"
            ));
        }
        out
    }
}

/// What must hold after every step, checked on the daemon's log as it grows.
#[derive(Default)]
struct Checker {
    after: u64,
    ends: BTreeMap<RunId, Vec<RunOutcome>>,
    /// Transcript: subagent cards already found closed too early.
    early_cards: BTreeSet<TurnItemId>,
    /// The thread each run is in.
    threads: BTreeMap<RunId, ThreadId>,
    items: BTreeMap<TurnItemId, TurnItem>,
    violations: Vec<String>,
    trace: Vec<String>,
    /// Ids in order of first appearance, so traces compare across runs.
    names: BTreeMap<String, usize>,
}

impl Checker {
    fn name(&mut self, id: &str) -> usize {
        let next = self.names.len();
        *self.names.entry(id.to_owned()).or_insert(next)
    }

    fn step(&mut self, records: Vec<ftll_protocol::EventRecord>) {
        for record in records {
            self.after = record.seq.0;
            match record.event {
                Event::RunStarted { run } => {
                    self.threads.insert(run.id.clone(), run.thread.clone());
                    let n = self.name(&run.id.0);
                    self.trace.push(format!("run {n} started"));
                }
                Event::RunFinished { run, outcome, .. } => {
                    let n = self.name(&run.0);
                    self.trace.push(format!("run {n} ended {outcome:?}"));
                    let ends = self.ends.entry(run.clone()).or_default();
                    ends.push(outcome);
                    if ends.len() > 1 {
                        self.violations.push(format!("run {run} ended twice: {ends:?}"));
                    }
                }
                Event::ItemUpserted { item } => {
                    let n = self.name(&item.id.0);
                    self.trace
                        .push(format!("item {n} {:?} {:?}", item.status, item.body));
                    if let Some(before) = self.items.get(&item.id) {
                        for problem in downgrade(before, &item) {
                            self.violations.push(format!("item {}: {problem}", item.id));
                        }
                        // Transcript: work shown under a call's card stays there; only a stand-in's
                        // or a recovery card's work moves.
                        let call_card = |parent: &Option<TurnItemId>| {
                            parent.as_ref().and_then(|p| self.items.get(p)).and_then(|card| {
                                match &card.body {
                                    TurnItemBody::Subagent { description, .. }
                                        if description.starts_with("call ") =>
                                    {
                                        Some(description.clone())
                                    }
                                    _ => None,
                                }
                            })
                        };
                        if let Some(from) = call_card(&before.parent)
                            && before.parent != item.parent
                        {
                            let to = call_card(&item.parent).unwrap_or_else(|| format!("{:?}", item.parent));
                            self.violations
                                .push(format!("item {} moved from {from}'s card to {to}", item.id));
                        }
                    }
                    self.items.insert(item.id.clone(), item);
                }
                Event::ItemTextAppended { item, text, .. } => {
                    let n = self.name(&item.0);
                    self.trace.push(format!("item {n} += {text:?}"));
                    if let Some(known) = self.items.get_mut(&item) {
                        if known.status != ItemStatus::Running {
                            self.violations
                                .push(format!("closed item {item} grew by {text:?}"));
                        }
                        known.body.append_text(&text);
                    }
                }
                _ => {}
            }
        }
    }
}

/// What a newer state of an item lost against the older one.
fn downgrade(before: &TurnItem, after: &TurnItem) -> Vec<String> {
    let mut problems = Vec::new();
    if before.status != ItemStatus::Running && after.status == ItemStatus::Running {
        problems.push("reopened".to_owned());
    }
    if before.run != after.run {
        problems.push(format!("moved from run {:?} to {:?}", before.run, after.run));
    }
    match (&before.body, &after.body) {
        (
            TurnItemBody::CommandExecution { command, output, .. },
            TurnItemBody::CommandExecution {
                command: c,
                output: o,
                ..
            },
        ) => {
            if !command.is_empty() && c != command {
                problems.push(format!("command {command:?} became {c:?}"));
            }
            if output.is_some() && o.is_none() {
                problems.push("lost its output".into());
            }
        }
        (
            TurnItemBody::AssistantMessage { text, .. } | TurnItemBody::Reasoning { text, .. },
            TurnItemBody::AssistantMessage { text: t, .. } | TurnItemBody::Reasoning { text: t, .. },
        ) => {
            // A read-back may complete what a run's end closed early; nothing may shrink or change it.
            // A live reply that missed deltas in a gap holds pieces of the text, which its
            // read-back completes; nothing it had may go.
            if before.status != ItemStatus::Running && !subsequence(text, t) {
                problems.push(format!("closed text {text:?} became {t:?}"));
            }
        }
        (
            TurnItemBody::ApprovalRequest { action, decision, .. },
            TurnItemBody::ApprovalRequest {
                action: a,
                decision: d,
                ..
            },
        ) => {
            if !action.is_empty() && a != action {
                problems.push(format!("action {action:?} became {a:?}"));
            }
            if decision.is_some() && d.is_none() {
                problems.push("lost its decision".into());
            }
            // Approvals: a card ends once.
            if decision.is_some() && d.is_some() && decision != d {
                problems.push(format!("answered {decision:?}, then {d:?}"));
            }
            if before.status != ItemStatus::Running
                && after.status != ItemStatus::Running
                && before.status != after.status
            {
                problems.push(format!("ended {:?}, then {:?}", before.status, after.status));
            }
        }
        // A tool seen only by its id becomes what its read-back says it is.
        (TurnItemBody::Tool { name, input, .. }, _) if name == "tool" && input.is_null() => {}
        (b, a) if std::mem::discriminant(b) != std::mem::discriminant(a) => {
            problems.push(format!("{b:?} became {a:?}"));
        }
        _ => {}
    }
    problems
}

/// Whether every character of `part` appears in `whole`, in order.
fn subsequence(part: &str, whole: &str) -> bool {
    let mut whole = whole.chars();
    part.chars().all(|c| whole.any(|w| w == c))
}

/// Whether `next` began in the session `dead` ran in after `dead` died with its server. With no
/// idle marker between them, a read of the new server can't tell them apart: one run spans both
/// (S2 backlog, from approvals; seed 973).
fn after_death(executions: &[Execution], dead: usize, next: usize) -> bool {
    next > dead
        && executions[dead].ending == Some(Ending::Killed)
        && executions[dead].session == executions[next].session
}

/// Whether a run's end is the one its period had.
fn fits(ending: Ending, end: Option<&RunOutcome>) -> bool {
    match ending {
        Ending::Completed => matches!(end, Some(RunOutcome::Completed)),
        Ending::Interrupted => matches!(end, Some(RunOutcome::Interrupted { .. })),
        Ending::Failed | Ending::Killed => matches!(end, Some(RunOutcome::Failed { .. })),
    }
}

/// Transcript: where a subagent's work landed, and how its cards ended.
/// - Each call has one card, closed once everything settled: completed with the reply of the
///   child's period that took its prompt if that period completed, failed if it was stopped or
///   died with its server.
/// - A child period that completed has its reply and its finished tools in the daemon, nothing
///   lost, under the card of a call it served (or that named the child while it ran) or under the
///   shared "used more than once" card of that child.
/// - Nothing is left under a stand-in card once everything has settled.
fn subagent_checks(w: &World, items: &[TurnItem]) -> Vec<String> {
    let mut out = Vec::new();
    let card_of = |call: &str| -> Vec<&TurnItem> {
        let description = format!("call {call}");
        items
            .iter()
            .filter(|item| matches!(&item.body, TurnItemBody::Subagent { description: d, .. } if *d == description))
            .collect()
    };
    let shared: BTreeSet<&TurnItemId> = items
        .iter()
        .filter(|item| {
            matches!(&item.body, TurnItemBody::Subagent { description, .. }
                if description == "Recovered work from a subagent used more than once")
        })
        .map(|item| &item.id)
        .collect();
    let stand_ins: Vec<&TurnItemId> = items
        .iter()
        .filter(|item| matches!(&item.body, TurnItemBody::Subagent { description, .. } if description == "Unclaimed subagent"))
        .map(|item| &item.id)
        .collect();
    for (id, call) in &w.calls {
        let cards = card_of(id);
        let [card] = cards.as_slice() else {
            // A call its period's stop cut short, whose events a gap took, may show nothing, as
            // any tool cut short then (its stored part stays "running" and reads as unfinished).
            if !(cards.is_empty() && !call.done && call.served_by.is_none()) {
                out.push(format!("subagent call {id} has {} cards", cards.len()));
            }
            continue;
        };
        let TurnItemBody::Subagent { result, .. } = &card.body else {
            continue;
        };
        // A prompt taken only after its caller ended was left over: its card closed with the call.
        // A call paired with its prompt only by order may show the other call's period.
        let served = call
            .served_by
            .filter(|_| !call.late && !w.paired_by_order(id))
            .map(|e| &w.executions[e]);
        match served.map(|e| e.ending) {
            _ if card.status == ItemStatus::Running => out.push(format!(
                "call {id}'s card is still running after everything settled"
            )),
            Some(Some(Ending::Completed)) => {
                let reply = &served.expect("served").final_text;
                if card.status != ItemStatus::Completed {
                    out.push(format!(
                        "call {id}'s child completed but its card is {:?}",
                        card.status
                    ));
                }
                // The child's reply; a read-back after a gap may give its latest period's.
                let later = w
                    .executions
                    .iter()
                    .any(|e| e.session == call.child && Some(e.final_text.as_str()) == result.as_deref());
                match result {
                    Some(text) if text == reply || later => {}
                    other => out.push(format!(
                        "call {id}'s card has result {other:?}, not its child's reply {reply:?}"
                    )),
                }
            }
            // A period that died with its server, its call's events gone with it, can't be told
            // from the child's later period that completed: the card may show that one's.
            Some(Some(Ending::Killed))
                if w.executions.iter().enumerate().any(|(e, later)| {
                    later.session == call.child
                        && call.served_by.is_some_and(|served| e > served)
                        && later.ending == Some(Ending::Completed)
                }) => {}
            Some(Some(_)) if card.status != ItemStatus::Failed => out.push(format!(
                "call {id}'s child was stopped but its card is {:?}",
                card.status
            )),
            _ => {}
        }
        if card.ended_at.is_none() {
            out.push(format!("call {id}'s card has no end time"));
        }
    }
    // Each shared card holds one child's work.
    let mut shared_child: BTreeMap<TurnItemId, String> = BTreeMap::new();
    for (index, execution) in w.executions.iter().enumerate() {
        if !execution.child {
            continue;
        }
        // Its calls: those whose prompt it took, or that named its child while it ran. And, as
        // OpenCode's admitted prompts carry no call id, calls that named its child before it
        // started and whose prompt it hadn't taken yet: their order of naming is all that pairs
        // prompts with calls (docs/ARCHITECTURE.md, known limits).
        let cards: BTreeSet<TurnItemId> = w
            .calls
            .iter()
            .filter(|(_, c)| {
                c.served_by == Some(index)
                    || c.bound_during == Some(index)
                    || (c.child == execution.session
                        && c.named_at.is_some_and(|at| at <= index)
                        && c.served_by.is_none_or(|served| served >= index))
            })
            .flat_map(|(id, _)| card_of(id).into_iter().map(|c| c.id.clone()))
            .collect();
        let mut subjects: Vec<(String, &TurnItem)> = Vec::new();
        let reply = items.iter().find(|item| {
            matches!(&item.body, TurnItemBody::AssistantMessage { text, .. } if text.len() >= 7 && execution.final_text.starts_with(text.as_str()))
        });
        match reply {
            None if execution.ending == Some(Ending::Completed) => out.push(format!(
                "child execution {index} completed but its reply was lost"
            )),
            Some(item) => subjects.push(("reply".into(), item)),
            None => {}
        }
        for (_, command, finished) in &execution.tools {
            let found = items.iter().find(
                |i| matches!(&i.body, TurnItemBody::CommandExecution { command: c, .. } if c == command),
            );
            match found {
                None if *finished && execution.ending == Some(Ending::Completed) => {
                    out.push(format!("child execution {index}'s tool {command} was lost"))
                }
                Some(item) => subjects.push((format!("tool {command}"), item)),
                None => {}
            }
        }
        for (what, item) in subjects {
            let Some(parent) = &item.parent else {
                out.push(format!("child execution {index}'s {what} has no parent"));
                continue;
            };
            if cards.contains(parent) {
                continue;
            }
            if shared.contains(parent) {
                let child = shared_child
                    .entry(parent.clone())
                    .or_insert_with(|| execution.session.clone());
                if *child != execution.session {
                    out.push(format!(
                        "child execution {index}'s {what} is under the shared card of {child}, not {}",
                        execution.session
                    ));
                }
                continue;
            }
            out.push(format!(
                "child execution {index}'s {what} is under {parent:?}, not a card of its calls {cards:?} or its shared card"
            ));
        }
    }
    for item in items {
        if let Some(parent) = &item.parent
            && stand_ins.contains(&parent)
        {
            out.push(format!("item {} is still under a stand-in card", item.id));
        }
    }
    out
}
