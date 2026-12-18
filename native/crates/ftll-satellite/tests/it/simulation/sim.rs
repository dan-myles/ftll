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
    /// A message for session n's thread, queued if it's busy.
    Send(usize),
    /// Composer: a message steered into session n's run, or starting one.
    Steer(usize),
    /// Composer: sends session n's first queued message now.
    SendNow(usize),
    /// Composer: removes one of session n's queued messages.
    Remove(usize, usize),
    /// Composer: retries session n's first undelivered message.
    Retry(usize),
    /// Composer: gives up on session n's first undelivered message.
    Discard(usize),
    /// Composer: the satellite dies and starts again on its store (OpenCode's server dies with it), and the
    /// client sends again what was unanswered, with the same ids.
    Restart,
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
    // Thread transfer (H9)
    /// The commander freezes thread n for a move away (refused while it works or holds queued or
    /// unconfirmed messages).
    Freeze(usize),
    /// The commander thaws thread n: its move rolled back.
    Thaw(usize),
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
    /// Which daemon answers count: one that died answers nothing.
    life: u64,
    /// Composer: every message sent, in order, with its session and whether it steered.
    sent: Vec<(String, usize, bool)>,
    /// Messages the user moved out of the queue's order: removed, sent now, retried, discarded.
    out_of_order: BTreeSet<String>,
    /// Messages the user removed from the queue: never sent.
    removed: BTreeSet<String>,
    /// Messages the user sent now from the queue: into the run going, if there is one.
    sent_now: BTreeSet<String>,
    /// Every run a Stop was issued for.
    stops: BTreeSet<RunId>,
    answered: BTreeSet<String>,
    /// The answer given to each ask, by id.
    decisions: BTreeMap<String, ApprovalDecision>,
    /// Asks answered again while settling.
    retried: BTreeSet<String>,
    // Thread transfer (H9)
    /// Each session's freezes since its last thaw: their move ids and requests.
    frozen: BTreeMap<usize, Vec<(String, usize)>>,
    /// Messages sent to a thread whose freeze was answered yes before they went, and no thaw
    /// since, by request: the daemon must refuse them, and they must never reach OpenCode.
    while_frozen: BTreeMap<usize, (String, usize)>,
}

pub struct Sim {
    rng: Rng,
    /// The spine's own action mix, with none of the composer's: for the spine's pinned seeds,
    /// which name histories drawn from it.
    pub spine_only: bool,
    // Thread transfer (H9)
    /// Freezes and thaws for a move join the mix (`random_moves`): their own histories, so the
    /// plain mix's seeds keep theirs.
    pub moves: bool,
    world: world::Shared,
    shared: Arc<Shared>,
    /// Where the pump hands the world's frames: the backend of the daemon alive now.
    target: Arc<Mutex<Weak<Shared>>>,
    /// The daemon's store, on disk so a restart finds it.
    dir: tempfile::TempDir,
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

fn store(path: &std::path::Path, threads: &[(ThreadId, SessionId)]) -> Store {
    let mut store = Store::open(path).unwrap();
    let project = Project {
        id: "p".into(),
        name: "sim".into(),
        path: "/sim".into(),
        created_at: 0,
        sidebar: Default::default(),
        checkouts: Vec::new(),
        // Trusted: an undecided project's config is looked for on the blocking pool, in real time,
        // which a paused clock can't order against the session tasks (seeds replayed differently
        // under load). Whether the folder has config is the approvals tests' to check.
        trust: ftll_protocol::ProjectTrust::Trusted,
        git: None,
        remote: None,
        repo: None,
    };
    store
        .append(Batch {
            events: vec![Event::ProjectAdded { project }],
            ..Batch::default()
        })
        .unwrap();
    for (thread, session) in threads {
        let created = Thread {
            group: None,
            id: thread.clone(),
            project: "p".into(),
            title: thread.0.clone(),
            backend: "opencode".into(),
            model: None,
            variant: None,
            status: ThreadStatus::Idle,
            created_at: 0,
            updated_at: 0,
            sidebar: Default::default(),
            workspace: None,
            pr: None,
            issue: None,
            machine: None,
            runtime_mode: Default::default(),
            grants: Vec::new(),
            project_config: true,
            resume_at: None,
            login: Default::default(),
            activity: None,
            forked_from: None,
        };
        store
            .append(Batch {
                events: vec![Event::ThreadCreated { thread: created }],
                session: Some((thread.clone(), "opencode".into(), session.clone())),
                fresh: true,
                ..Batch::default()
            })
            .unwrap();
    }
    store
}

/// Stands in for the stream reader and the supervisor: hands the world's frames to the session
/// tasks, in order.
async fn pump(target: Arc<Mutex<Weak<Shared>>>, mut frames: mpsc::UnboundedReceiver<Frame>) {
    while let Some(frame) = frames.recv().await {
        let shared = target.lock().unwrap().upgrade();
        let Some(shared) = shared else { continue };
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
        // As the daemon does at start: every thread's session, none told yet.
        backend.know(sessions.iter().map(|session| (session.clone(), None)));
        let target = Arc::new(Mutex::new(Arc::downgrade(&shared)));
        tokio::spawn(pump(target.clone(), frames));
        let dir = tempfile::tempdir().unwrap();
        let store = store(&dir.path().join("db"), &threads);
        let orchestrator = Orchestrator::new_inline(store, Some(Arc::new(backend))).unwrap();
        tokio::spawn(orchestrator.clone().keep_titles());
        lock(&world).stream_up();
        Self {
            rng: Rng::new(seed.wrapping_mul(31).wrapping_add(7)),
            spine_only: false,
            moves: false,
            world,
            shared,
            target,
            dir,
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
        self.send_request(index);
    }

    /// Hands request `index` to the daemon alive now; only its answer counts.
    fn send_request(&mut self, index: usize) {
        let (id, command, life) = {
            let client = self.client.lock().unwrap();
            let request = &client.requests[index];
            (request.id.clone(), request.command.clone(), client.life)
        };
        let (orchestrator, client) = (self.orchestrator.clone(), self.client.clone());
        tokio::spawn(async move {
            let answer = orchestrator.handle(id, command).await;
            let mut client = client.lock().unwrap();
            if client.life == life {
                client.requests[index].answer = Some(answer);
            }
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
        let life = self.client.lock().unwrap().life;
        tokio::spawn(async move {
            let answer = orchestrator.handle(id, command).await;
            let mut client = client.lock().unwrap();
            if client.life == life {
                client.requests[slot.0].replays[slot.1] = Some(answer);
            }
        });
    }

    /// Composer: the satellite dies and starts again on its store. OpenCode's server goes with it (its
    /// watchdog). The client sends again, with the same ids, what the dead daemon never answered.
    async fn restart(&mut self) {
        self.check.trace.push("  satellite restarts".into());
        self.orchestrator.halt();
        {
            let mut w = lock(&self.world);
            for execution in w.executions.iter_mut() {
                execution.restart_killed |= execution.ending.is_none();
                execution.before_restart = true;
            }
            w.server_down();
        }
        let sessions: Vec<SessionId> = self.threads.iter().map(|(_, s)| s.clone()).collect();
        let (sink, events) = mpsc::unbounded_channel();
        let options = Options {
            wait_limit: Duration::from_secs(25),
            evict_after: Duration::from_secs(30),
            inbox: 16,
        };
        World::server_up(&self.world);
        let (backend, shared) = OpenCode::with_api(World::api(&self.world), sink, options);
        let store = Store::open(&self.dir.path().join("db")).unwrap();
        // As the daemon does at start: every thread's session, with how far it was told (S4).
        let interrupted = store.running_runs().unwrap();
        self.check
            .record_interrupted_work(&lock(&self.world), &store, &interrupted, &self.threads);
        let marks = store.session_marks().unwrap();
        backend.know(sessions.iter().map(|session| {
            (
                session.clone(),
                marks
                    .iter()
                    .find(|(s, _)| s == session)
                    .and_then(|(_, m)| m.clone()),
            )
        }));
        *self.target.lock().unwrap() = Arc::downgrade(&shared);
        self.shared = shared;
        self.events = events;
        let settings = self.orchestrator.settings.get();
        self.orchestrator = Orchestrator::new_inline(store, Some(Arc::new(backend))).unwrap();
        self.orchestrator.settings.set(settings);
        // Check the restored projection before outbox replay can start another run.
        for run in interrupted {
            let thread = run.thread;
            let status = self
                .orchestrator
                .read(move |store| store.thread(&thread).unwrap().unwrap().status)
                .await;
            if status != ThreadStatus::Interrupted {
                self.check.violations.push(format!(
                    "restart interrupted run {} but left its thread {status:?}",
                    run.id
                ));
            }
        }
        tokio::spawn(self.orchestrator.clone().keep_titles());
        tokio::spawn(self.orchestrator.clone().resume_outbox());
        lock(&self.world).stream_up();
        let unanswered: Vec<usize> = {
            let mut client = self.client.lock().unwrap();
            client.life += 1;
            for request in &mut client.requests {
                // A replay the dead daemon never answered is given up on; the request itself is
                // sent again below if it has no answer.
                request.replays.retain(Option::is_some);
            }
            client
                .requests
                .iter()
                .enumerate()
                .filter(|(_, r)| r.answer.is_none())
                .map(|(i, _)| i)
                .collect()
        };
        for index in unanswered {
            self.send_request(index);
        }
    }

    async fn snapshot(&self, thread: &ThreadId) -> ftll_protocol::ThreadSnapshot {
        let thread = thread.clone();
        self.orchestrator
            .read(move |store| store.thread_snapshot(&thread).unwrap().unwrap())
            .await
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
            Action::Send(session) | Action::Steer(session) => {
                let steer = matches!(action, Action::Steer(_));
                let session = session % SESSIONS;
                let thread = self.threads[session].0.clone();
                let text = format!("prompt {}", self.counter + 1);
                self.client
                    .lock()
                    .unwrap()
                    .sent
                    .push((text.clone(), session, steer));
                self.check.trace.push(format!("  sends {text:?} to t{session}"));
                // Thread transfer (H9): the thread's freeze already answered yes, and no thaw since.
                {
                    let mut client = self.client.lock().unwrap();
                    let frozen = client.frozen.get(&session).is_some_and(|freezes| {
                        freezes
                            .iter()
                            .any(|(_, at)| matches!(client.requests[*at].answer, Some(Ok(_))))
                    });
                    if frozen {
                        let next = client.requests.len();
                        client.while_frozen.insert(next, (text.clone(), session));
                    }
                }
                let delivery = if steer {
                    ftll_protocol::composer::Delivery::Steer
                } else {
                    ftll_protocol::composer::Delivery::Queue
                };
                self.issue(Command::MessageSend {
                    thread,
                    text,
                    attachments: Vec::new(),
                    delivery,
                });
            }
            Action::SendNow(session) => {
                let thread = self.threads[session % SESSIONS].0.clone();
                if let Some(first) = self.snapshot(&thread).await.queue.into_iter().next() {
                    let mut client = self.client.lock().unwrap();
                    client.out_of_order.insert(first.text.clone());
                    client.sent_now.insert(first.text);
                    drop(client);
                    self.issue(Command::QueueSendNow { thread, id: first.id });
                }
            }
            Action::Remove(session, pick) => {
                let thread = self.threads[session % SESSIONS].0.clone();
                let queue = self.snapshot(&thread).await.queue;
                if !queue.is_empty() {
                    let message = queue[pick % queue.len()].clone();
                    let mut client = self.client.lock().unwrap();
                    client.out_of_order.insert(message.text.clone());
                    client.removed.insert(message.text);
                    drop(client);
                    self.issue(Command::QueueRemove {
                        thread,
                        id: message.id,
                    });
                }
            }
            Action::Retry(session) | Action::Discard(session) => {
                let thread = self.threads[session % SESSIONS].0.clone();
                let snapshot = self.snapshot(&thread).await;
                let failed = snapshot.undelivered.iter().find(|u| {
                    matches!(
                        u.state,
                        ftll_protocol::DeliveryState::Refused | ftll_protocol::DeliveryState::Unconfirmed
                    )
                });
                if let Some(failed) = failed {
                    let item = failed.item.clone();
                    let text = snapshot.items.iter().find_map(|i| match &i.body {
                        TurnItemBody::UserMessage { text, .. } if i.id == item => Some(text.clone()),
                        _ => None,
                    });
                    if let Some(text) = text {
                        self.client.lock().unwrap().out_of_order.insert(text);
                    }
                    self.issue(if matches!(action, Action::Retry(_)) {
                        Command::DeliveryRetry { thread, item }
                    } else {
                        Command::DeliveryDiscard { thread, item }
                    });
                }
            }
            Action::Restart => {
                self.restart().await;
            }
            // Thread transfer (H9)
            Action::Freeze(session) => {
                let session = session % SESSIONS;
                let thread = self.threads[session].0.clone();
                let transfer = format!("mv_sim{}", self.counter + 1);
                self.check
                    .trace
                    .push(format!("  freezes t{session} for {transfer}"));
                {
                    let mut client = self.client.lock().unwrap();
                    let at = client.requests.len();
                    client
                        .frozen
                        .entry(session)
                        .or_default()
                        .push((transfer.clone(), at));
                }
                self.issue(Command::Transfer(ftll_protocol::transfer::Command::Freeze {
                    thread,
                    transfer,
                    to: "elsewhere".into(),
                    interrupt: false,
                }));
            }
            Action::Thaw(session) => {
                let session = session % SESSIONS;
                let thread = self.threads[session].0.clone();
                let found = {
                    let mut client = self.client.lock().unwrap();
                    let found = client.frozen.remove(&session);
                    // A message still on its way may meet the thaw first: it proves nothing.
                    let unanswered: Vec<usize> = client
                        .while_frozen
                        .iter()
                        .filter(|(at, (_, s))| *s == session && client.requests[**at].answer.is_none())
                        .map(|(at, _)| *at)
                        .collect();
                    for at in unanswered {
                        client.while_frozen.remove(&at);
                    }
                    found
                };
                for (transfer, _) in found.unwrap_or_default() {
                    self.check
                        .trace
                        .push(format!("  thaws t{session} from {transfer}"));
                    self.issue(Command::Transfer(ftll_protocol::transfer::Command::Thaw {
                        thread: thread.clone(),
                        transfer,
                    }));
                }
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
                // S4: a checkpoint is bookkeeping, not work: it doesn't count, so a seed's history
                // is the one it was before checkpoints.
                let mut taken = 0;
                while taken < max {
                    match self.events.try_recv() {
                        Ok(event) => {
                            if !matches!(
                                event.kind,
                                ftll_backend::BackendEventKind::Checkpoint { .. }
                                    | ftll_backend::BackendEventKind::PeriodLost { .. }
                            ) {
                                taken += 1;
                            }
                            batch.push(event);
                        }
                        Err(_) => break,
                    }
                }
                self.note(&batch);
                self.note_arrivals(&batch, false).await;
                if !batch.is_empty() {
                    self.apply(batch.clone()).await;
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
            Action::Publish(n) => {
                lock(&self.world).flush(n);
                self.taken_in().await;
            }
            Action::PublishBut(n) => {
                {
                    let mut w = lock(&self.world);
                    let len = w.outbox_len();
                    w.flush(len.saturating_sub(n));
                }
                self.taken_in().await;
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
            Action::ServerDown => {
                lock(&self.world).server_down();
            }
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
        // Thread transfer (H9): a freeze or a thaw now and then, in this mode only.
        if self.moves && r.index(16) == 0 {
            return if r.index(3) == 0 {
                Action::Thaw(r.index(SESSIONS))
            } else {
                Action::Freeze(r.index(SESSIONS))
            };
        }
        if self.spine_only {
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
            return match r.weighted(&weights) {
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
            };
        }
        let weights = [
            9,                             // send
            3,                             // steer
            2,                             // send now
            1,                             // remove
            1,                             // retry
            1,                             // discard
            1,                             // restart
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
            1 => Action::Steer(r.index(SESSIONS)),
            2 => Action::SendNow(r.index(SESSIONS)),
            3 => Action::Remove(r.index(SESSIONS), r.index(4)),
            4 => Action::Retry(r.index(SESSIONS)),
            5 => Action::Discard(r.index(SESSIONS)),
            6 => Action::Restart,
            7 => Action::Stop(r.index(SESSIONS), Target::Current),
            8 => Action::Stop(r.index(SESSIONS), Target::Earlier(1 + r.index(3))),
            9 => Action::Replay(r.index(1000)),
            10 => Action::Answer,
            11 => Action::Drain(1 + r.index(20)),
            12 => Action::Wait(r.below(400)),
            // Subagents' periods run too: more running than threads.
            13 => Action::Advance(r.index(4 * SESSIONS)),
            14 => Action::Publish(1 + r.index(6)),
            15 => Action::SelfStart(r.index(SESSIONS)),
            16 => Action::StreamDown,
            17 => Action::StreamUp,
            18 => Action::ServerDown,
            19 => Action::ServerUp,
            20 => Action::Rename(r.index(SESSIONS)),
            21 => Action::FailStep(r.index(SESSIONS)),
            22 => Action::StandaloneAsk(r.index(SESSIONS)),
            23 => Action::UserRename(r.index(SESSIONS)),
            _ => Action::Mode(r.index(SESSIONS), r.index(4)),
        }
    }

    /// Lets the backend take in what was just published before anything else happens: on the
    /// paused clock a sleep fires only once every task that can run has run, so the stream reader,
    /// the routing task and the session tasks have each read what reached them. A period the world
    /// announced is then one FTLL knows of, which is what "a start into an open period" judges.
    async fn taken_in(&self) {
        tokio::time::sleep(Duration::from_millis(1)).await;
        lock(&self.world).read_all();
    }

    pub async fn pause(&mut self) {
        let ms = self.rng.below(60);
        tokio::time::sleep(Duration::from_millis(ms)).await;
        // A sleep that moved the clock fired only once every task that could run had run.
        if ms > 0 {
            lock(&self.world).read_all();
        }
    }

    async fn drain_all(&mut self) {
        let mut batch = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            batch.push(event);
        }
        self.note(&batch);
        self.note_arrivals(&batch, false).await;
        if !batch.is_empty() {
            self.apply(batch.clone()).await;
            self.note_arrivals(&batch, true).await;
        }
    }

    /// Applies backend events as `follow_backend` does: a thread whose run completed with messages
    /// queued sends the next.
    async fn apply(&mut self, batch: Vec<BackendEvent>) {
        for thread in self.orchestrator.on_backend(batch).await {
            tokio::spawn(self.orchestrator.clone().drain_queue(thread));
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
                // Message ids carry the time they were minted: named in order of appearance.
                ftll_backend::BackendEventKind::NotTaken {
                    message,
                    error,
                    withdrawn,
                } => format!(
                    "not taken: message {} {error:?} withdrawn {withdrawn}",
                    self.check.name(&message.0)
                ),
                // S4: its cursor may be a message id FTLL minted (time in it): not traced.
                ftll_backend::BackendEventKind::Checkpoint { .. } => "checkpoint".into(),
                ftll_backend::BackendEventKind::PeriodLost { messages, keys } => {
                    // A second run can show just an error, without moving the
                    // original items. Remember the proposed run even in that case.
                    if let Some(run) = &event.run {
                        for work in self.check.interrupted_work.values_mut() {
                            if keys.iter().any(|key| work.keys.contains(key))
                                || messages.iter().any(|id| work.messages.contains(id))
                            {
                                work.replays.insert(run.clone());
                            }
                        }
                    }
                    "lost period".into()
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
        // Thread transfer (H9): every move ends, released or rolled back; here, thawed.
        let frozen: Vec<usize> = self.client.lock().unwrap().frozen.keys().copied().collect();
        for session in frozen {
            self.act(Action::Thaw(session)).await;
        }
        let mut violations = self.settle().await;
        violations.extend(self.final_checks().await);
        violations.extend(self.approval_checks().await);
        violations.extend(self.title_checks().await);
        // Thread transfer (H9)
        violations.extend(self.move_checks());
        violations.extend(self.tasks_wind_down().await);
        violations.extend(lock(&self.world).violations.clone());
        violations.extend(self.check.violations.clone());
        let mut trace = std::mem::take(&mut lock(&self.world).trace);
        trace.extend(std::mem::take(&mut self.check.trace));
        Report { violations, trace }
    }

    // Thread transfer (H9)
    /// No turn starts on a frozen thread: every message sent to one after its freeze was answered
    /// (and before a thaw) is refused, and never reaches OpenCode or the transcript. With the
    /// commander's pins (`ftll-commander` `transfer::`), a thread is runnable on one machine only.
    fn move_checks(&self) -> Vec<String> {
        let client = self.client.lock().unwrap();
        let w = lock(&self.world);
        let mut out = Vec::new();
        for (at, (text, session)) in &client.while_frozen {
            match &client.requests[*at].answer {
                Some(Err(error)) if error.code == ftll_protocol::ErrorCode::Conflict => {}
                other => out.push(format!(
                    "{text:?} to frozen t{session} was answered {other:?}, not refused"
                )),
            }
            if w.taken.get(text).copied().unwrap_or(0) > 0 {
                out.push(format!("{text:?} reached OpenCode while t{session} was frozen"));
            }
        }
        out
    }

    /// Composer: every message accepted reaches OpenCode exactly once or shows as not delivered;
    /// what went through the queue arrives in the order it was sent; no start goes out while
    /// OpenCode shows a period open; a message OpenCode may have is never called refused.
    async fn composer_checks(&mut self) -> Vec<String> {
        let mut out = Vec::new();
        let (sent, out_of_order, removed, queued, failed) = {
            let client = self.client.lock().unwrap();
            let answered = |want: fn(&Answer) -> bool| -> BTreeSet<String> {
                client
                    .requests
                    .iter()
                    .filter_map(|r| match (&r.command, &r.answer) {
                        (Command::MessageSend { text, .. }, Some(answer)) if want(answer) => {
                            Some(text.clone())
                        }
                        _ => None,
                    })
                    .collect()
            };
            (
                client.sent.clone(),
                client.out_of_order.clone(),
                client.removed.clone(),
                answered(|a| matches!(a, Ok(Reply::MessageQueued { .. }))),
                answered(|a| a.is_err()),
            )
        };
        // What the daemon shows now: queued texts, and undelivered texts with their state.
        let mut showing: BTreeMap<String, Option<ftll_protocol::DeliveryState>> = BTreeMap::new();
        let mut transcript: BTreeSet<String> = BTreeSet::new();
        for (thread, _) in self.threads.clone() {
            let snapshot = self.snapshot(&thread).await;
            for message in &snapshot.queue {
                showing.insert(message.text.clone(), None);
            }
            for item in &snapshot.items {
                if let TurnItemBody::UserMessage { text, .. } = &item.body {
                    transcript.insert(text.clone());
                    if let Some(u) = snapshot.undelivered.iter().find(|u| u.item == item.id) {
                        showing.insert(text.clone(), Some(u.state));
                    }
                }
            }
        }
        let w = lock(&self.world);
        for (text, session) in &w.starts_into_open {
            out.push(format!(
                "start {text:?} went out while {session} showed a period open"
            ));
        }
        for (text, _, _) in &sent {
            let taken = w.taken.get(text).copied().unwrap_or(0);
            if taken > 1 {
                out.push(format!("{text:?} reached OpenCode {taken} times"));
            }
            let state = showing.get(text);
            let withdrawn = w.withdrawn.contains(text);
            if taken == 0
                && state.is_none()
                && !failed.contains(text)
                && !removed.contains(text)
                && !withdrawn
            {
                let place = if transcript.contains(text) {
                    "shows as sent"
                } else {
                    "is gone"
                };
                out.push(format!("{text:?} never reached OpenCode and {place}"));
            }
            if taken > 0
                && let Some(Some(state)) = state
                && matches!(
                    state,
                    ftll_protocol::DeliveryState::Refused
                        | ftll_protocol::DeliveryState::Discarded {
                            maybe_received: false
                        }
                )
            {
                out.push(format!("{text:?} reached OpenCode but shows {state:?}"));
            }
        }
        // FIFO: what went through the queue, and left it on its own, arrives in the order sent.
        for (_, session) in &self.threads {
            let order: Vec<usize> = w
                .taken_order
                .get(&session.0)
                .into_iter()
                .flatten()
                .filter(|text| queued.contains(*text) && !out_of_order.contains(*text))
                .filter_map(|text| sent.iter().position(|(t, _, _)| t == text))
                .collect();
            if order.windows(2).any(|pair| pair[0] > pair[1]) {
                out.push(format!(
                    "queued messages reached OpenCode out of order in {}",
                    session.0
                ));
            }
        }
        out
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
                // A grant the user made that covers it: one that answers its card is checked below.
                let covered = card.is_some_and(|card| match &card.body {
                    TurnItemBody::ApprovalRequest {
                        action, resources, ..
                    } => grants
                        .get(&card.thread)
                        .is_some_and(|held| policy::granted(held, action, resources)),
                    _ => false,
                });
                // What the policy said when the daemon decided: before or after applying it. After
                // says allow, but before said ask, when a grant made later in the same batch covers
                // it (seed 48511): the daemon showed its card under the grants it held then, and the
                // grant answered the card.
                let arrival = match (self.arrivals.get(id), self.decided.get(id)) {
                    (Some(Verdict::Allow), _) => Some(&Verdict::Allow),
                    (Some(Verdict::Ask), Some(Verdict::Allow)) if covered => Some(&Verdict::Ask),
                    (_, Some(Verdict::Allow)) => Some(&Verdict::Allow),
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
        let mut out = self.composer_checks().await;
        // Composer: messages back in the queue, whose items keep the run they were sent in until
        // they go again: they started no run.
        let mut waiting: BTreeSet<String> = BTreeSet::new();
        for (thread, _) in self.threads.clone() {
            let snapshot = self.snapshot(&thread).await;
            self.check.check_replay(&lock(&self.world), &snapshot, &mut out);
            waiting.extend(snapshot.queue.iter().map(|message| message.text.clone()));
        }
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
        // Steered messages join whatever period is open; they don't start runs. So do messages
        // sent now from the queue while a run goes (one sent with nothing going is the first in
        // the run it starts, which maps the same).
        let steered: BTreeSet<String> = client
            .requests
            .iter()
            .filter_map(|r| match (&r.command, &r.answer) {
                (Command::MessageSend { text, .. }, Some(Ok(Reply::Accepted))) => Some(text.clone()),
                _ => None,
            })
            .chain(client.sent_now.iter().cloned())
            .collect();
        drop(client);
        // Composer: a message that queued, came back to the queue or was retried started the run
        // its transcript item is in now, if it is the first there; one after it joined that run
        // (sent now into it, say).
        let mut first: BTreeMap<RunId, (u64, String)> = BTreeMap::new();
        for item in self.check.items.values() {
            if let (TurnItemBody::UserMessage { text, .. }, Some(run)) = (&item.body, &item.run)
                && !steered.contains(text)
                && !waiting.contains(text)
            {
                let earlier = first.get(run).is_some_and(|(ordinal, _)| *ordinal < item.ordinal);
                if !earlier {
                    first.insert(run.clone(), (item.ordinal, text.clone()));
                }
            }
        }
        for (run, (_, text)) in first {
            accepted.insert(text, run);
        }
        // S4: a run that stood in for OpenCode's own work ended with its message back in the queue;
        // sent again (now, say) and taken, the message is the run its item is in now. (One never
        // taken shows as not sent, which `composer_checks` judges.)
        let taken: BTreeSet<String> = lock(&self.world).taken.keys().cloned().collect();
        for (text, run) in accepted.iter_mut() {
            if !taken.contains(text) {
                continue;
            }
            let stood_in = self.check.ends.get(run).and_then(|e| e.first()).is_some_and(
                |end| matches!(end, RunOutcome::Interrupted { reason } if reason == ftll_satellite::orchestrator::STOOD_IN),
            );
            let now = self
                .check
                .items
                .values()
                .find_map(|item| match (&item.body, &item.run) {
                    (TurnItemBody::UserMessage { text: t, .. }, Some(now)) if t == text => Some(now.clone()),
                    _ => None,
                });
            if stood_in && let Some(now) = now {
                *run = now;
            }
        }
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
        // Composer: a steer that comes as its period ends starts a period of its own, and the run
        // it joined goes on there. The run ends as the last period it took a message in.
        let mut last_of: BTreeMap<RunId, usize> = BTreeMap::new();
        for (index, execution) in w.executions.iter().enumerate() {
            for text in &execution.prompts {
                let run = items.iter().find_map(|item| match (&item.body, &item.run) {
                    (TurnItemBody::UserMessage { text: t, .. }, Some(run)) if t == text => Some(run),
                    _ => None,
                });
                if let Some(run) = run {
                    last_of.insert(run.clone(), index);
                }
            }
        }
        // Composer: runs a Stop ended while a steer that never reached OpenCode waited on them:
        // the run ends stopped whatever its periods did.
        let withdrew: BTreeSet<RunId> = items
            .iter()
            .filter_map(|item| match (&item.body, &item.run) {
                (TurnItemBody::UserMessage { text, .. }, Some(run))
                    if !w.taken.contains_key(text) && steered.contains(text) && stops.contains(run) =>
                {
                    Some(run.clone())
                }
                _ => None,
            })
            .collect();
        let mut prompted = BTreeSet::new();
        // Each busy period's run, and how the period ended.
        let mut periods: BTreeMap<RunId, Ending> = BTreeMap::new();
        // Interrupted periods with nothing in the daemon that names their run (stopped before
        // they wrote anything), per session.
        let mut unnamed: BTreeMap<String, usize> = BTreeMap::new();
        // Which execution each run is: no two share one.
        let mut owners: BTreeMap<RunId, usize> = BTreeMap::new();
        let mut killed: Vec<(usize, RunId, Option<RunOutcome>, bool)> = Vec::new();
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
                    if *finished && !shown {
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
            // Composer: OpenCode steers any prompt into a busy period, so one FTLL hadn't seen open
            // can take several of its starts (one it had seen is checked in `composer_checks`).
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
            // Composer: a period a late steer started is the run the steer joined.
            let steer_run = execution
                .prompts
                .first()
                .filter(|text| !execution.self_started && steered.contains(*text))
                .and_then(|text| {
                    items.iter().find_map(|item| match (&item.body, &item.run) {
                        (TurnItemBody::UserMessage { text: t, .. }, Some(run)) if t == text => {
                            Some(run.clone())
                        }
                        _ => None,
                    })
                });
            let mut run = steer_run
                .clone()
                .or_else(|| ours.first().cloned())
                .or_else(|| landed.clone())
                .or_else(|| {
                    last_of
                        .iter()
                        .find(|(_, last)| **last == index)
                        .map(|(run, _)| run.clone())
                });
            // It asked before it took the prompt, or OpenCode started it on its own and showed it
            // before it took one, so FTLL showed it as OpenCode's own: the user's run joined it,
            // and ends as it does.
            let mut joined = None;
            if (execution.asked_first || execution.self_started) && landed.is_some() && landed != run {
                joined = run.take();
                run = landed.clone();
            }
            // A replay can move a reply out of an already interrupted run.
            // Check both owners against the very same interrupted execution.
            if execution.ending == Some(Ending::Interrupted)
                && let [reply] = replies.as_slice()
                && let Some(owner) = &reply.run
                && run.as_ref() == Some(owner)
                && let Some(previous) = self.check.reply_owners.get(&reply.id)
                && execution.prompts.iter().any(|text| {
                    w.replayed.contains(text)
                        && items.iter().any(|item| {
                            item.run.as_ref() == Some(owner)
                                && item.thread == reply.thread
                                && matches!(&item.body, TurnItemBody::UserMessage { text: shown, .. } if shown == text)
                        })
                })
            {
                for prior in previous {
                    let outcomes = self.check.ends.get(prior).map(Vec::as_slice);
                    if self.check.threads.get(prior) != Some(&reply.thread)
                        || !matches!(outcomes, Some([RunOutcome::Interrupted { .. }]))
                    {
                        out.push(format!("execution {index}'s reply moved from an unrelated run {prior}"));
                    } else {
                        periods.entry(prior.clone()).or_insert(Ending::Interrupted);
                    }
                }
            }
            // Composer: its run went on into a later period, one a late steer started: that one's
            // end is the run's, and the two share it.
            let continued = run
                .as_ref()
                .and_then(|run| last_of.get(run))
                .is_some_and(|last| *last > index);
            // Composer: the satellite restarted with its run going. What the dead daemon hadn't heard is
            // lost with it, unless a replay after the restart found it in OpenCode: then it went to
            // the replay's run, which is checked as any other.
            let end_of = |run: &Option<RunId>| {
                run.as_ref()
                    .and_then(|run| self.check.ends.get(run))
                    .and_then(|ends| ends.first())
                    .cloned()
            };
            let restarted =
                matches!(end_of(&run), Some(RunOutcome::Interrupted { reason }) if reason == RESTARTED);
            // Killed by the restart, or from before it with its replay stopped or turned away before
            // it went out: the new daemon can't know how it ended, and the message shows as maybe
            // received. A replay that went out finds it.
            let unsent = matches!(end_of(&run), Some(RunOutcome::Interrupted { reason })
                if reason == UNSENT || reason == ftll_satellite::orchestrator::STOOD_IN);
            // OpenCode's own work from before a restart that the dead daemon never showed: the new
            // one reads what is stored as history (a follow-up: keep each session's cursor).
            let unseen = execution.before_restart && run.is_none() && replies.is_empty();
            if restarted || execution.restart_killed || (execution.before_restart && unsent) || unseen {
                // Still an interrupted period with nothing that names its run. S4: whatever run it
                // had, the new daemon, which never knew that run, reads the period back from the
                // session's checkpoint and may tell it as a run of OpenCode's own, ended as the
                // period did.
                if execution.ending == Some(Ending::Interrupted) {
                    *unnamed.entry(execution.session.clone()).or_default() += 1;
                }
                // S4: a prompt it took after its first (steered in), sent again after the restart,
                // joins the period read back and ends as it did.
                if let Some(ending) = execution.ending {
                    let joined = execution.prompts.iter().skip(1).filter_map(|text| {
                        items.iter().find_map(|item| match (&item.body, &item.run) {
                            (TurnItemBody::UserMessage { text: t, .. }, Some(run)) if t == text => {
                                Some(run.clone())
                            }
                            _ => None,
                        })
                    });
                    for joined in joined.collect::<Vec<_>>() {
                        periods.entry(joined).or_insert(ending);
                    }
                }
                continue;
            }
            if let Some(run) = &run {
                // A run a late steer carried on: the period that took the steer shares it.
                let shared = continued
                    || steer_run.is_some()
                    || execution.prompts.iter().any(|text| steered.contains(text));
                if let Some(other) = owners.insert(run.clone(), index)
                    && !shared
                {
                    out.push(format!("executions {other} and {index} are both run {run}"));
                }
                if let (Some(ending), false) = (execution.ending, continued) {
                    periods.insert(run.clone(), ending);
                }
            }
            if let (Some(joined), Some(ending)) = (&joined, execution.ending) {
                periods.insert(joined.clone(), ending);
                let end = self.check.ends.get(joined).and_then(|e| e.first());
                // The daemon can restart before it records the joined run's end.
                // Its work is read back into a different run, checked below.
                let restarted = execution.before_restart
                    && matches!(end, Some(RunOutcome::Interrupted { reason }) if reason == RESTARTED);
                if !restarted && !fits(ending, end) {
                    out.push(format!(
                        "run {joined} joined execution {index}, which ended {ending:?}, but it ended {end:?}"
                    ));
                }
            }
            // Composer: from before a restart, and sent again after it: what the dead daemon showed
            // may stay in its run, which ended as restarted.
            let stayed = |item: &TurnItem| {
                execution.before_restart
                    && item
                        .run
                        .as_ref()
                        .and_then(|run| self.check.ends.get(run))
                        .and_then(|ends| ends.first())
                        .is_some_and(
                            |end| matches!(end, RunOutcome::Interrupted { reason } if reason == RESTARTED),
                        )
            };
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
                    // S4: as its replies and tools, an ask the dead daemon showed may stay.
                    if run.is_some() && item.run != run && !stayed(item) {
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
            // S4: or one from before a restart, read back from the session's checkpoint by a daemon
            // that never knew its run: it may show as a run of OpenCode's own, ended as it did.
            if (run.is_none() || execution.before_restart) && execution.ending == Some(Ending::Interrupted) {
                *unnamed.entry(execution.session.clone()).or_default() += 1;
            }
            for item in &replies {
                if run.is_some() && item.run != run && !stayed(item) {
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
                    && !stayed(item)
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
                    let withdrew = run.as_ref().is_some_and(|run| withdrew.contains(run))
                        && matches!(outcome, Some(RunOutcome::Interrupted { .. }));
                    if run.is_some() && !continued && !withdrew && outcome != Some(&RunOutcome::Completed) {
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
                    if run.is_some() && !continued && !matches!(outcome, Some(RunOutcome::Interrupted { .. }))
                    {
                        out.push(format!(
                            "execution {index} was interrupted but its run ended {outcome:?}"
                        ));
                    }
                }
                Some(Ending::Killed) => {
                    // Its run has to end, and fail: a later period of its session is another run.
                    if let Some(run) = &run {
                        killed.push((index, run.clone(), outcome.cloned(), continued));
                    }
                }
                Some(Ending::Failed) => {
                    if run.is_some() && !continued && !matches!(outcome, Some(RunOutcome::Failed { .. })) {
                        out.push(format!(
                            "execution {index} failed but its run {run:?} ended {outcome:?}"
                        ));
                    }
                }
                None => out.push(format!("execution {index} never ended")),
            }
        }
        for (index, run, outcome, continued) in killed {
            match outcome {
                None => out.push(format!(
                    "execution {index} died with its server and its run {run} never ended"
                )),
                Some(RunOutcome::Failed { .. }) => {}
                Some(_) if continued => {}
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
            // Composer: the daemon died with it going.
            if reason == RESTARTED {
                continue;
            }
            // A confirmed Discard can also withdraw an unconfirmed send.
            // Require the committed discard and the backend withdrawal, and
            // reject a discarded message that the agent took after all.
            if reason == "discarded before the agent took the message" {
                let discarded = self.check.discarded.iter().any(|(owner, text)| {
                    owner == run && w.withdrawn.contains(text) && !w.taken.contains_key(text)
                });
                if !discarded || periods.contains_key(run) {
                    out.push(format!(
                        "run {run} ended discarded without an untaken, withdrawn message"
                    ));
                }
                continue;
            }
            // Composer: a run that stood in for a message OpenCode was too busy to take ends
            // unsent once OpenCode's own period shows or ends; nothing stopped it.
            if reason == ftll_satellite::orchestrator::STOOD_IN {
                continue;
            }
            let session = self
                .check
                .threads
                .get(run)
                .and_then(|thread| thread_session.get(thread))
                .cloned()
                .unwrap_or_default();
            match periods.get(run) {
                Some(Ending::Interrupted) => {}
                _ if withdrew.contains(run) => {}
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
                    "run {run} completed but its prompt {text:?} never reached OpenCode"
                ));
            }
            // A Stop's withdrawal ends the run stopped. One FTLL made of a prompt whose run had
            // failed already (unconfirmed, then found pending) leaves that end.
            let failed_first = !stops.contains(run) && matches!(end, Some(RunOutcome::Failed { .. }));
            if w.withdrawn.contains(text)
                // Retry keeps the text and moves the item to the new run. A period that
                // actually took it is checked against that run's outcome above.
                && !prompted.contains(text)
                && !failed_first
                && !matches!(end, Some(RunOutcome::Interrupted { .. }))
            {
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
/// How a run going when the satellite stopped ends once it starts again.
const RESTARTED: &str = "ftlld restarted";
/// How a run ends when a Stop came before its message went out.
const UNSENT: &str = "stopped before the prompt was sent";

struct InterruptedWork {
    original: RunId,
    shown: BTreeSet<TurnItemId>,
    prompts: BTreeMap<TurnItemId, Option<RunId>>,
    keys: BTreeSet<String>,
    messages: BTreeSet<String>,
    replays: BTreeSet<RunId>,
}

fn prompt_owners(items: &[TurnItem], prompts: &[String]) -> BTreeMap<TurnItemId, Option<RunId>> {
    items
        .iter()
        .filter_map(|item| match &item.body {
            TurnItemBody::UserMessage { text, .. } if prompts.contains(text) => {
                Some((item.id.clone(), item.run.clone()))
            }
            _ => None,
        })
        .collect()
}

#[derive(Default)]
struct Checker {
    thread_slots: Option<usize>,
    after: u64,
    ends: BTreeMap<RunId, Vec<RunOutcome>>,
    /// Transcript: subagent cards already found closed too early.
    early_cards: BTreeSet<TurnItemId>,
    /// A discard committed for this particular message and run.
    discarded: BTreeSet<(RunId, String)>,
    /// The thread each run is in.
    threads: BTreeMap<RunId, ThreadId>,
    items: BTreeMap<TurnItemId, TurnItem>,
    /// Runs that showed a reply before a replay moved it to a later run.
    reply_owners: BTreeMap<TurnItemId, BTreeSet<RunId>>,
    /// Work that was visible when the server died, keyed by execution.
    interrupted_work: BTreeMap<usize, InterruptedWork>,
    violations: Vec<String>,
    trace: Vec<String>,
    /// Ids in order of first appearance, so traces compare across runs.
    names: BTreeMap<String, usize>,
    // Threads across machines (A2): what the log says of each thread's session and moves.
    /// Threads with a backend session bound in the log.
    bound: BTreeSet<ThreadId>,
    /// Threads the log shows frozen, and the move holding each.
    frozen: BTreeMap<ThreadId, String>,
}

impl Checker {
    /// Use the backend keys to identify even the first, still empty text
    /// item. A user message alone could be waiting for admission.
    fn record_interrupted_work(
        &mut self,
        world: &World,
        store: &Store,
        interrupted: &[ftll_protocol::Run],
        threads: &[(ThreadId, SessionId)],
    ) {
        for (index, execution) in world.executions.iter().enumerate() {
            if execution.ending != Some(Ending::Killed) || self.interrupted_work.contains_key(&index) {
                continue;
            }
            let Some((thread, _)) = threads.iter().find(|(_, s)| s.0 == execution.session) else {
                continue;
            };
            let keys = execution
                .assistants
                .iter()
                .map(|id| format!("text:{id}:0"))
                .chain(execution.tools.iter().map(|(id, _, _)| format!("tool:{id}")))
                .chain(execution.asks.iter().map(|(id, _)| format!("approval:{id}")))
                .chain(
                    world
                        .calls
                        .iter()
                        .filter(|(_, call)| call.caller == index)
                        .map(|(id, _)| format!("tool:{id}")),
                );
            for key in keys {
                // A previous replay can have moved the item since its key was
                // bound. Check the run the user sees in the current transcript.
                if let Some(slot) = store.slot(thread, &key).unwrap()
                    && let Some(run) = store.item(&slot.id).unwrap().and_then(|item| item.run)
                    && interrupted.iter().any(|r| r.id == run)
                {
                    let work = self.interrupted_work.entry(index).or_insert_with(|| {
                        // A stopped prompt can already be in an earlier run when
                        // a history read first shows its output. A second restart
                        // must preserve both owners, including the prompt's ID.
                        let snapshot = store.thread_snapshot(thread).unwrap().unwrap();
                        let prompts = prompt_owners(&snapshot.items, &execution.prompts);
                        InterruptedWork {
                            original: run,
                            shown: BTreeSet::new(),
                            keys: BTreeSet::new(),
                            messages: prompts
                                .keys()
                                .filter_map(|id| store.message_ref(id).unwrap())
                                .collect(),
                            prompts,
                            replays: BTreeSet::new(),
                        }
                    });
                    work.shown.insert(slot.id);
                    work.keys.insert(key);
                }
            }
        }
    }

    /// Recheck the visible transcript after replay settles. A recovered
    /// completion or backend failure has its own ending, never Killed.
    fn check_replay(&self, world: &World, snapshot: &ftll_protocol::ThreadSnapshot, out: &mut Vec<String>) {
        if snapshot.thread.sidebar.waiting_for_slot != snapshot.queue.iter().any(|m| m.waiting_for_slot) {
            out.push(format!(
                "sidebar and slot tickets disagree on {}",
                snapshot.thread.id
            ));
        }
        for (&index, work) in &self.interrupted_work {
            let original = &work.original;
            if self.threads.get(original) != Some(&snapshot.thread.id) {
                continue;
            }
            let prompts = prompt_owners(&snapshot.items, &world.executions[index].prompts);
            if prompts != work.prompts {
                out.push(format!(
                    "killed execution {index} changed prompt owners from {:?} to {prompts:?}",
                    work.prompts
                ));
            }
            let duplicates: Vec<_> = snapshot
                .runs
                .iter()
                .filter(|run| &run.id != original && work.replays.contains(&run.id))
                .map(|run| &run.id)
                .collect();
            let missing = work.shown.iter().any(|id| {
                !snapshot
                    .items
                    .iter()
                    .any(|item| &item.id == id && item.run.as_ref() == Some(original))
            });
            let interrupted = snapshot
                .runs
                .iter()
                .any(|run| run.id == *original && run.status == ftll_protocol::RunStatus::Interrupted);
            if !interrupted || missing || !duplicates.is_empty() {
                out.push(format!(
                    "killed execution {index} should stay in interrupted run {original}, extra replays: {duplicates:?}, missing output: {missing}"
                ));
            }
        }
    }

    fn name(&mut self, id: &str) -> usize {
        let next = self.names.len();
        *self.names.entry(id.to_owned()).or_insert(next)
    }

    fn step(&mut self, records: Vec<ftll_protocol::EventRecord>) {
        for record in records {
            self.after = record.seq.0;
            match record.event {
                Event::ThreadSessionBound { thread, .. } => {
                    self.bound.insert(thread);
                }
                Event::ThreadFrozen { thread, transfer, .. } => {
                    if let Some(held) = self.frozen.insert(thread.clone(), transfer) {
                        self.violations
                            .push(format!("{thread} frozen again while {held} holds it"));
                    }
                }
                Event::ThreadThawed { thread, transfer } => {
                    if self.frozen.remove(&thread).as_ref() != Some(&transfer) {
                        self.violations
                            .push(format!("{thread} thawed from {transfer}, which didn't hold it"));
                    }
                }
                Event::RunStarted { run } => {
                    if !self.bound.contains(&run.thread) {
                        self.violations.push(format!(
                            "a run started in {} before its session was bound",
                            run.thread
                        ));
                    }
                    self.threads.insert(run.id.clone(), run.thread.clone());
                    if let Some(limit) = self.thread_slots {
                        let busy = self
                            .threads
                            .iter()
                            .filter_map(|(id, thread)| (!self.ends.contains_key(id)).then_some(thread))
                            .collect::<BTreeSet<_>>();
                        if busy.len() > limit {
                            self.violations
                                .push(format!("more than {limit} thread slots in use: {busy:?}"));
                        }
                    }
                    let n = self.name(&run.id.0);
                    // `FTLL_SIM_IDS` shows the run's id, as failures name it; off, a seed's trace is
                    // the same every time.
                    if std::env::var_os("FTLL_SIM_IDS").is_some() {
                        self.trace.push(format!("run {n} started ({})", run.id));
                    } else {
                        self.trace.push(format!("run {n} started"));
                    }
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
                    if !self.items.contains_key(&item.id)
                        && matches!(item.body, TurnItemBody::UserMessage { .. })
                        && let Some(transfer) = self.frozen.get(&item.thread)
                    {
                        self.violations
                            .push(format!("message {n} admitted while {transfer} held its thread"));
                    }
                    if let Some(run) = &item.run
                        && self.threads.get(run) != Some(&item.thread)
                    {
                        self.violations
                            .push(format!("item {n} names unpublished run {run}"));
                    }
                    self.trace
                        .push(format!("item {n} {:?} {:?}", item.status, item.body));
                    if let Some(before) = self.items.get(&item.id) {
                        let from_ended = before.run.as_ref().is_some_and(|run| self.ends.contains_key(run));
                        if from_ended
                            && before.run != item.run
                            && let Some(run) = &before.run
                            && let TurnItemBody::AssistantMessage { text, .. } = &before.body
                            && text.len() >= 7
                            && matches!(&item.body, TurnItemBody::AssistantMessage { text: now, .. } if now.starts_with(text))
                        {
                            self.reply_owners
                                .entry(item.id.clone())
                                .or_default()
                                .insert(run.clone());
                        }
                        for problem in downgrade(before, &item, from_ended) {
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
                Event::DeliveryDiscarded { item, .. } => {
                    if let Some(TurnItem {
                        run: Some(run),
                        body: TurnItemBody::UserMessage { text, .. },
                        ..
                    }) = self.items.get(&item)
                    {
                        self.discarded.insert((run.clone(), text.clone()));
                    }
                }
                // Composer: a message removed from the queue that never reached the backend.
                Event::ItemWithdrawn { item, .. } => {
                    let n = self.name(&item.0);
                    self.trace.push(format!("item {n} withdrawn"));
                    self.items.remove(&item);
                }
                _ => {}
            }
        }
    }
}

/// What a newer state of an item lost against the older one.
fn downgrade(before: &TurnItem, after: &TurnItem, from_ended: bool) -> Vec<String> {
    let mut problems = Vec::new();
    if before.status != ItemStatus::Running && after.status == ItemStatus::Running {
        problems.push("reopened".to_owned());
    }
    // Composer: a user's message that came back to the queue or was retried goes in the run it's
    // sent in, and so does what it did if OpenCode took it before, out of a run that has ended.
    // Nothing else moves.
    let resent = matches!(after.body, TurnItemBody::UserMessage { .. }) || from_ended;
    if before.run != after.run && !resent {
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
            let named = |id: &TurnItemId| {
                items.iter().find(|card| &card.id == id).map_or_else(
                    || id.0.clone(),
                    |card| match &card.body {
                        TurnItemBody::Subagent { description, .. } => description.clone(),
                        _ => id.0.clone(),
                    },
                )
            };
            let theirs: Vec<String> = cards.iter().map(named).collect();
            out.push(format!(
                "child execution {index}'s {what} is under {:?}, not a card of its calls {theirs:?} or its shared card",
                named(parent)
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

/// A kill leaves one interrupted run. If the backend wrote a terminal
/// marker while the daemon wasn't reading, replay must report that outcome.
#[test]
fn a_restart_during_a_streamed_reply_keeps_the_actual_outcome() {
    use Action::*;
    use ftll_protocol::RunStatus;

    for expected in [RunStatus::Completed, RunStatus::Failed, RunStatus::Interrupted] {
        super::runtime().block_on(async {
            let mut sim = Sim::new(1, false);
            lock(sim.world()).fixed_tools = Some(0);
            let thread = sim.threads[0].0.clone();
            for action in [
                Send(0),
                Wait(30),
                Advance(0),
                Advance(0),
                Advance(0),
                Publish(100),
                Wait(30),
                Drain(100),
            ] {
                sim.act(action).await;
            }
            let before = sim.snapshot(&thread).await;
            assert!(before.items.iter().any(
                |item| matches!(&item.body, TurnItemBody::AssistantMessage { text, .. } if !text.is_empty())
            ));
            if expected == RunStatus::Failed {
                sim.act(FailStep(0)).await;
            }
            if expected != RunStatus::Interrupted {
                sim.act(Finish(0)).await;
            }
            sim.act(Restart).await;
            assert!(sim.settle().await.is_empty());
            let after = sim.snapshot(&thread).await;
            if expected == RunStatus::Interrupted {
                assert_eq!(after.runs.len(), 1, "{:?}", after.runs);
                assert_eq!(after.runs[0].id, before.runs[0].id);
            }
            assert_eq!(after.runs.last().unwrap().status, expected, "{:?}", after.runs);
            let report = sim.finish().await;
            assert!(report.violations.is_empty(), "{:?}", report.violations);
        });
    }
}

/// A restored thread switches to a newly added provider before its first read-back.
#[test]
pub(super) fn the_first_prompt_after_a_model_switch_survives_restart() {
    super::runtime().block_on(async {
        let mut sim = Sim::new(1, false);
        let (thread, session) = sim.threads[0].clone();
        sim.act(Action::Restart).await;
        lock(sim.world()).select_model(&session.0);
        sim.act(Action::Send(0)).await;
        assert!(sim.settle().await.is_empty());
        let view = sim.snapshot(&thread).await;
        assert_eq!(view.runs.len(), 1, "{:?}", view.runs);
        assert_eq!(view.runs[0].status, ftll_protocol::RunStatus::Completed);
        let report = sim.finish().await;
        assert!(report.violations.is_empty(), "{:?}", report.violations);
    });
}

#[test]
fn idle_compaction_waits_for_a_cached_turn_and_cannot_claim_it_twice() {
    use ftll_backend::BackendEventKind;
    use ftll_protocol::TokenUsage;
    use tokio::time::advance;

    async fn cached(sim: &mut Sim) {
        sim.act(Action::Send(0)).await;
        sim.act(Action::Wait(100)).await;
        let (thread, session) = sim.threads[0].clone();
        let run = sim.snapshot(&thread).await.runs.last().unwrap().id.clone();
        sim.apply(vec![BackendEvent {
            session,
            run: Some(run),
            kind: BackendEventKind::Item {
                key: "usage".into(),
                status: ItemStatus::Completed,
                parent: None,
                body: TurnItemBody::Usage {
                    usage: TokenUsage {
                        cache_read: 5000,
                        ..Default::default()
                    },
                },
            },
        }])
        .await;
    }

    super::runtime().block_on(async {
        let mut sim = Sim::new(12, false);
        lock(sim.world()).fixed_tools = Some(0);
        let late = Duration::from_secs(301);
        cached(&mut sim).await;
        advance(late).await;
        assert_eq!(sim.orchestrator.compact_idle().await, 0, "mid-turn");
        sim.act(Action::Send(0)).await;
        sim.act(Action::Wait(100)).await;
        assert_eq!(sim.snapshot(&sim.threads[0].0).await.queue.len(), 1);
        advance(late).await;
        assert_eq!(sim.orchestrator.compact_idle().await, 0, "input queued");
        assert!(sim.settle().await.is_empty());
        advance(late).await;
        assert_eq!(sim.orchestrator.compact_idle().await, 0, "last turn had no cache");
        cached(&mut sim).await;
        assert!(sim.settle().await.is_empty());
        assert_eq!(sim.orchestrator.compact_idle().await, 0, "too soon");
        advance(late).await;
        let o = &sim.orchestrator;
        let (first, second) = tokio::join!(o.compact_idle(), o.compact_idle());
        assert_eq!(first + second, 1);
        assert!(sim.settle().await.is_empty());
        assert_eq!(
            lock(sim.world())
                .trace
                .iter()
                .filter(|s| s.starts_with("compact "))
                .count(),
            1
        );
        let view = sim.snapshot(&sim.threads[0].0).await;
        let summaries: Vec<_> = view
            .items
            .iter()
            .filter_map(|item| match &item.body {
                TurnItemBody::Compaction { reason, summary } => Some((reason.as_str(), summary.as_deref())),
                _ => None,
            })
            .collect();
        assert_eq!(summaries, [("idle", Some("A shorter history."))]);
        advance(late).await;
        assert_eq!(sim.orchestrator.compact_idle().await, 0, "summary cannot rearm");
        cached(&mut sim).await;
        assert!(sim.settle().await.is_empty());
        let mut settings = sim.orchestrator.settings.get();
        settings
            .values
            .insert("threads.idle_compact_minutes".into(), 0.into());
        sim.orchestrator.settings.set(settings);
        advance(late).await;
        assert_eq!(sim.orchestrator.compact_idle().await, 0, "off");
        sim.orchestrator.settings.set(Default::default());
        cached(&mut sim).await;
        assert!(sim.settle().await.is_empty());
        sim.act(Action::Restart).await;
        advance(late).await;
        assert_eq!(
            sim.orchestrator.compact_idle().await,
            0,
            "no stale work after restart"
        );
        let report = sim.finish().await;
        assert!(report.violations.is_empty(), "{:?}", report.violations);
    });
}

#[test]
fn thread_slots_bound_concurrent_starts_and_outbox_recovery() {
    use Action::*;
    for limit in 1..SESSIONS {
        super::runtime().block_on(async {
            let mut sim = Sim::new(17, false);
            lock(sim.world()).fixed_tools = Some(0);
            sim.check.thread_slots = Some(limit);
            let mut settings = sim.orchestrator.settings.get();
            settings.values.insert("threads.slots".into(), limit.into());
            sim.orchestrator.settings.set(settings);
            for action in [Send(0), Send(1), Steer(2), Wait(100), Drain(100)] {
                sim.act(action).await;
            }
            assert_eq!(sim.open_runs().await.len(), limit);
            sim.act(Restart).await;
            let report = sim.finish().await;
            assert!(
                report.violations.is_empty(),
                "{:?}\n{:?}",
                report.violations,
                report.trace
            );
        });
    }
}
