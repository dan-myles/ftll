//! Deterministic simulation of a project hub's wake loop and circuit breaker, driving the
//! commander's core directly with a clock of its own: a satellite's log grows (the PM's turns,
//! its workers finishing), its feed reaches the mirror in random batches, and the driver's actions
//! run against a stand-in satellite that keeps receipts by request id, as a real one does.
//!
//! Faults: the commander restarts at random (also mid-wake, with a send's reply lost), crashes
//! between a mirror's commit and the hubs' feed (a mirror gap), and replies are lost on the way
//! back. Invariants, once everything is delivered and the loop is quiet: every worker turn that
//! ended is exactly one inbox event, delivered by exactly one wake; every wake reached the PM
//! exactly once; and no source woke it more than the breaker allows.
//!
//! The named tests are the hub's evidence (`docs/COMMANDER.md` §7.2, H1); the seeded one runs
//! `FTLL_SIM_SEEDS` seeds (500 by default: each seed reopens the commander's files several times)
//! from `FTLL_SIM_FIRST`, or one `FTLL_SIM_SEED`, `FTLL_SIM_THREADS` at a time.

use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use ftll_commander::hub::{self, Action, wake};
use ftll_commander::{Core, Error, Generation};
use ftll_protocol::hub::project::{COOLDOWN_MS, TIGHT_WAKES, TIGHT_WINDOW_MS};
use ftll_protocol::hub::{AlertKind, HubState, Settings};
use ftll_protocol::machine::{Load, Registration};
use ftll_protocol::{
    ErrorCode, Event, MachineId, Millis, Project, ProjectId, Reply, RequestId, RpcError, Run, RunId,
    RunOutcome, RunStatus, Seq, Thread, ThreadId, ThreadStatus, TurnItemId,
};

const PROJECT: &str = "p-app";

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // splitmix64
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn percent(&mut self, p: usize) -> bool {
        self.below(100) < p
    }
}

fn thread(id: &ThreadId, title: &str) -> Thread {
    Thread {
        id: id.clone(),
        project: PROJECT.into(),
        title: title.into(),
        backend: "scripted".into(),
        model: None,
        variant: None,
        mode: Default::default(),
        status: ThreadStatus::Idle,
        created_at: 1,
        updated_at: 1,
        sidebar: Default::default(),
        workspace: None,
        pr: None,
        machine: None,
        runtime_mode: Default::default(),
        grants: Vec::new(),
        project_config: true,
    }
}

/// The commander, one satellite's log and that satellite's receipts.
struct World {
    dir: tempfile::TempDir,
    core: Option<Core>,
    machine: MachineId,
    origin: ftll_store::Store,
    generation: Generation,
    now: Millis,
    next: u64,
    /// The satellite's receipts: what each request id got the first time.
    receipts: HashMap<RequestId, Result<Reply, RpcError>>,
    /// PM turns going, oldest first.
    running: Vec<(ThreadId, RunId)>,
    /// Every message that started a PM turn: its request id and text.
    messages: Vec<(RequestId, ThreadId, String)>,
    workers: Vec<ThreadId>,
    /// Worker turns that ended, in the log.
    finished: usize,
    trace: Vec<String>,
}

impl World {
    fn new(settings: Settings) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path()).unwrap();
        let origin = ftll_store::Store::open_in_memory(&[]).unwrap();
        let mut world = Self {
            dir,
            core: Some(core),
            machine: "sat-1".into(),
            origin,
            generation: Generation(0),
            // The feeders time events by the commander's own clock; the simulation's starts there.
            now: ftll_store::now(),
            next: 0,
            receipts: HashMap::new(),
            running: Vec::new(),
            messages: Vec::new(),
            workers: Vec::new(),
            finished: 0,
            trace: Vec::new(),
        };
        world.register();
        world.append(vec![Event::ProjectAdded {
            project: Project {
                id: PROJECT.into(),
                name: "app".into(),
                path: "/app".into(),
                created_at: 1,
                sidebar: Default::default(),
                checkouts: Vec::new(),
                trust: Default::default(),
            },
        }]);
        world.deliver(usize::MAX);
        let enable = ftll_protocol::hub::Command::Enable {
            project: PROJECT.into(),
            goal: Some("Ship the app".into()),
            machine: None,
        };
        let now = world.now;
        hub::apply(world.core(), &"enable".into(), enable, now).unwrap();
        let configure = ftll_protocol::hub::Command::Configure {
            project: PROJECT.into(),
            settings,
        };
        hub::apply(world.core(), &"configure".into(), configure, now).unwrap();
        world.settle_loop(false);
        world
    }

    fn core(&mut self) -> &mut Core {
        self.core.as_mut().expect("a running commander")
    }

    fn id(&mut self, kind: &str) -> String {
        self.next += 1;
        format!("{kind}{}", self.next)
    }

    fn register(&mut self) {
        let registration = Registration {
            machine: self.machine.clone(),
            log: self.origin.log().clone(),
            os: "sim".into(),
            arch: "sim".into(),
            software: "ftll sim".into(),
            load: Load::default(),
            backend: None,
        };
        let now = self.now;
        let registered = self.core().register(registration, "sat-1".into(), now).unwrap();
        self.generation = registered.generation;
    }

    fn append(&mut self, events: Vec<Event>) {
        self.origin.append_events(events).unwrap();
    }

    /// Feeds the mirror up to `count` more events.
    fn deliver(&mut self, count: usize) {
        let log = self.origin.log().clone();
        let cursor = self.core().mirror_cursor(&log).unwrap_or(Seq(0));
        let records = self.origin.log_after(cursor, count.max(1)).unwrap();
        if records.is_empty() {
            return;
        }
        let (generation, now) = (self.generation, self.now);
        self.core().set_clock(Some(now));
        match self.core().ingest(&log, generation, records) {
            Ok(_) | Err(Error::Crashed) => {}
            Err(error) => panic!("ingest failed: {error}"),
        }
    }

    fn deliver_all(&mut self) {
        self.deliver(usize::MAX);
    }

    fn restart(&mut self) {
        self.trace.push("restart".into());
        self.core = None;
        self.core = Some(Core::open(self.dir.path()).unwrap());
        self.register();
    }

    /// The next batch is mirrored and the commander dies before the hubs are fed.
    fn crash_mid_mirror(&mut self) {
        self.trace.push("crash between the mirror and the feed".into());
        self.core().crash_after_next_mirror();
        self.deliver_all();
        self.restart();
    }

    fn start_run(&mut self, thread: &ThreadId) -> RunId {
        let run = RunId(self.id("r"));
        self.append(vec![Event::RunStarted {
            run: Run {
                id: run.clone(),
                thread: thread.clone(),
                status: RunStatus::Running,
                started_at: self.now,
                ended_at: None,
            },
        }]);
        run
    }

    fn end_run(&mut self, thread: &ThreadId, run: RunId, outcome: RunOutcome) {
        self.append(vec![Event::RunFinished {
            thread: thread.clone(),
            run,
            outcome,
        }]);
    }

    /// A worker the PM launched.
    fn launch_worker(&mut self) -> ThreadId {
        let worker = ThreadId(self.id("w"));
        self.append(vec![Event::ThreadCreated {
            thread: thread(&worker, "Worker"),
        }]);
        self.deliver_all();
        let pm = self.pm().expect("a PM to launch workers");
        let machine = self.machine.clone();
        hub::adopt(self.core(), &worker, &pm, &PROJECT.into(), &machine).unwrap();
        self.workers.push(worker.clone());
        worker
    }

    /// `worker` takes a turn and finishes it.
    fn worker_turn(&mut self, worker: &ThreadId, outcome: RunOutcome) {
        let run = self.start_run(worker);
        self.end_run(worker, run, outcome);
        self.finished += 1;
        self.trace.push(format!("{worker} finished a turn"));
    }

    fn hub(&mut self) -> ftll_protocol::hub::Hub {
        let now = self.now;
        let hubs = hub::snapshot(self.core(), now).unwrap();
        hubs.get(&ProjectId::from(PROJECT)).unwrap().clone()
    }

    fn pm(&mut self) -> Option<ThreadId> {
        self.hub().pm
    }

    /// One step of the driver: plan, then do what it says. A lost reply is never recorded.
    fn step(&mut self, lose: bool) -> usize {
        let now = self.now;
        let plan = wake::plan(self.core(), now).unwrap();
        let count = plan.actions.len();
        for action in plan.actions {
            self.act(action, lose);
        }
        count
    }

    fn act(&mut self, action: Action, lose: bool) {
        match action {
            Action::CreatePm { project, placing, .. } => {
                let outcome = match self.receipts.get(&placing.request) {
                    Some(outcome) => outcome.clone(),
                    None => {
                        let pm = ThreadId(self.id("pm"));
                        let mut made = thread(&pm, "app swarm");
                        made.model = placing.model.clone();
                        self.append(vec![Event::ThreadCreated { thread: made.clone() }]);
                        self.deliver_all();
                        let outcome = Ok(Reply::Thread { thread: made });
                        self.receipts.insert(placing.request.clone(), outcome.clone());
                        self.trace.push(format!("made PM {pm}"));
                        outcome
                    }
                };
                if lose {
                    self.trace.push("lost the PM's reply".into());
                    return;
                }
                let now = self.now;
                wake::pm_outcome(self.core(), &project, &placing, outcome, true, now).unwrap();
            }
            Action::Send {
                wake: id,
                attempt,
                thread,
                request,
                text,
                ..
            } => {
                let outcome = match self.receipts.get(&request) {
                    Some(outcome) => outcome.clone(),
                    None => {
                        let outcome = if self.running.iter().any(|(t, _)| t == &thread) {
                            Err(RpcError::new(ErrorCode::Conflict, "already running"))
                        } else {
                            let run = self.start_run(&thread);
                            self.running.push((thread.clone(), run.clone()));
                            self.messages.push((request.clone(), thread.clone(), text));
                            self.trace.push(format!("wake {id} reached {thread}"));
                            Ok(Reply::MessageSent {
                                run,
                                item: TurnItemId("i".into()),
                            })
                        };
                        self.receipts.insert(request.clone(), outcome.clone());
                        outcome
                    }
                };
                if lose {
                    self.trace.push(format!("lost wake {id}'s reply"));
                    return;
                }
                let now = self.now;
                wake::sent(self.core(), id, attempt, outcome, now).unwrap();
            }
        }
    }

    /// The PM finishes the turn it is on.
    fn pm_turn_ends(&mut self, outcome: RunOutcome) {
        if !self.running.is_empty() {
            let (pm, run) = self.running.remove(0);
            self.end_run(&pm, run, outcome);
        }
    }

    /// Runs the loop until nothing is left to do: everything delivered, every turn ended, time
    /// moved past every cooldown.
    fn settle_loop(&mut self, finish_turns: bool) {
        for _ in 0..200 {
            self.deliver_all();
            let acted = self.step(false);
            self.deliver_all();
            if finish_turns && !self.running.is_empty() {
                self.pm_turn_ends(RunOutcome::Completed);
                continue;
            }
            if acted == 0 {
                let hub = self.hub();
                let waiting =
                    !hub.pending.is_empty() || hub.alert.as_ref().is_some_and(|a| a.until.is_some());
                if !waiting || !finish_turns {
                    return;
                }
                self.now += COOLDOWN_MS + 60 * 60 * 1000;
            }
        }
        panic!("the loop never settled: {}", self.trace.join("\n"));
    }

    fn wake_messages(&self) -> Vec<&(RequestId, ThreadId, String)> {
        self.messages.iter().collect()
    }
}

fn settings(coalesce_ms: u64) -> Settings {
    Settings {
        coalesce_ms: Some(coalesce_ms),
        ..Settings::default()
    }
}

#[test]
fn enabling_makes_a_pm_and_a_finished_worker_wakes_it_once_naming_it() {
    let mut world = World::new(settings(0));
    let pm = world.pm().expect("enabling made the PM");
    assert_eq!(world.hub().machine, Some(world.machine.clone()));
    let worker = world.launch_worker();
    world.worker_turn(&worker, RunOutcome::Completed);
    world.settle_loop(true);
    let messages = world.wake_messages();
    assert_eq!(messages.len(), 1, "one wake: {:?}", world.trace);
    let (_, to, text) = messages[0];
    assert_eq!(to, &pm);
    assert!(
        text.starts_with("<ftll-wake events=\"1\">") && text.contains(worker.as_str()),
        "{text}"
    );
    let hub = world.hub();
    assert!(hub.pending.is_empty());
    assert_eq!(hub.state, HubState::Idle);
}

#[test]
fn six_churn_wakes_in_three_minutes_trip_the_breaker_and_raise_an_alert() {
    let mut world = World::new(settings(0));
    let worker = world.launch_worker();
    let start = world.now;
    for n in 1..=TIGHT_WAKES + 1 {
        world.worker_turn(&worker, RunOutcome::Completed);
        world.deliver_all();
        world.step(false);
        world.deliver_all();
        world.pm_turn_ends(RunOutcome::Completed);
        world.deliver_all();
        world.step(false);
        assert!(
            world.now - start < TIGHT_WINDOW_MS,
            "wake {n} is inside three minutes"
        );
        world.now += 30_000;
    }
    assert_eq!(
        world.wake_messages().len(),
        TIGHT_WAKES as usize,
        "the sixth didn't go"
    );
    let hub = world.hub();
    let alert = hub.alert.expect("the breaker raised an alert");
    assert_eq!((alert.kind, hub.state), (AlertKind::Churn, HubState::Waiting));
    assert!(
        alert.message.starts_with("Worker woke it 5 times"),
        "{}",
        alert.message
    );
    let tripped = world.core().events().unwrap().iter().any(|record| {
        matches!(
            record.event,
            Event::Hub(ftll_protocol::hub::Event::Tripped { .. })
        )
    });
    assert!(tripped, "the trip is in the commander's log");
    // The cooldown ends by itself: the held event goes then, once.
    world.now += COOLDOWN_MS;
    world.settle_loop(true);
    assert_eq!(world.wake_messages().len(), TIGHT_WAKES as usize + 1);
}

#[test]
fn turn_41_starts_a_fresh_session_whose_first_message_is_the_rotation_brief() {
    let mut world = World::new(settings(0));
    let first = world.pm().unwrap();
    let worker = world.launch_worker();
    // 40 turns: the user's, straight to the PM.
    for _ in 0..40 {
        let run = world.start_run(&first);
        world.end_run(&first, run, RunOutcome::Completed);
    }
    world.worker_turn(&worker, RunOutcome::Completed);
    world.settle_loop(true);
    let hub = world.hub();
    let fresh = hub.pm.clone().unwrap();
    assert_ne!(fresh, first, "a fresh PM thread");
    assert_eq!(hub.sessions, vec![first.clone(), fresh.clone()]);
    let messages = world.wake_messages();
    assert_eq!(messages.len(), 1);
    let (_, to, text) = messages[0];
    assert_eq!(to, &fresh, "the wake went to the fresh session");
    assert!(text.starts_with("<ftll-rotation>"), "{text}");
    assert!(
        text.contains("Goal: Ship the app")
            && text.contains(first.as_str())
            && text.contains(worker.as_str())
    );
    assert!(
        text.contains("<ftll-wake events=\"1\">"),
        "the batch follows the brief"
    );
}

#[test]
fn faults_restart_mid_wake_a_mirror_gap_and_coalescing_across_a_restart() {
    let mut world = World::new(settings(10_000));
    let worker = world.launch_worker();

    // Coalescing across a restart: two turns ten seconds apart around a restart wake once.
    world.worker_turn(&worker, RunOutcome::Completed);
    world.deliver_all();
    world.step(false);
    world.now += 4_000;
    world.restart();
    world.worker_turn(
        &worker,
        RunOutcome::Failed {
            message: "boom".into(),
        },
    );
    // A mirror gap: the batch holding the second turn is mirrored, the hubs never fed.
    world.crash_mid_mirror();
    world.now += 6_000;
    // Commander restart mid-wake: the claim is made and sent, its reply lost, then a restart.
    world.deliver_all();
    world.step(true);
    world.restart();
    world.step(false);
    world.settle_loop(true);
    let messages = world.wake_messages();
    assert_eq!(
        messages.len(),
        1,
        "one wake reached the PM once: {:#?}",
        world.trace
    );
    assert!(
        messages[0].2.starts_with("<ftll-wake events=\"2\">"),
        "{}",
        messages[0].2
    );
    let audit = hub::audit(world.core()).unwrap();
    assert_eq!(audit.inbox.len(), 2, "each turn is one event");
    assert!(audit.wakes.iter().all(|w| w.1 == "done"), "{:?}", audit.wakes);
}

/// One seed's random history, and the invariants after it.
fn run_seed(seed: u64) -> Result<(), String> {
    let mut rng = Rng(seed);
    let coalesce = [0, 5_000, 30_000][rng.below(3)];
    let mut world = World::new(settings(coalesce));
    let workers = 1 + rng.below(3);
    let workers: Vec<ThreadId> = (0..workers).map(|_| world.launch_worker()).collect();
    for _ in 0..60 {
        match rng.below(100) {
            0..30 => {
                let worker = workers[rng.below(workers.len())].clone();
                let outcome = if rng.percent(20) {
                    RunOutcome::Failed { message: "x".into() }
                } else {
                    RunOutcome::Completed
                };
                world.worker_turn(&worker, outcome);
            }
            30..45 => {
                let count = 1 + rng.below(4);
                world.deliver(count);
            }
            45..65 => {
                let lose = rng.percent(15);
                world.step(lose);
            }
            65..75 => {
                // A failed turn, or one cut short as a satellite retiring its OpenCode server
                // (recovery) does: either way the wake reached the PM once and ends.
                let outcome = match rng.below(100) {
                    0..15 => RunOutcome::Failed {
                        message: "provider".into(),
                    },
                    15..25 => RunOutcome::Interrupted {
                        reason: "the server was retired".into(),
                    },
                    _ => RunOutcome::Completed,
                };
                world.pm_turn_ends(outcome);
            }
            75..85 => world.now += [1_000, 20_000, 90_000, 400_000][rng.below(4)],
            85..92 => world.restart(),
            92..96 => world.crash_mid_mirror(),
            _ => {
                // A person asks the PM to look now.
                let id = world.id("ask");
                let now = world.now;
                let wake = ftll_protocol::hub::Command::Wake {
                    project: PROJECT.into(),
                };
                let _ = hub::apply(world.core(), &RequestId(id), wake, now);
            }
        }
    }
    // Quiet: whatever stopped the loop is reset, and it runs dry.
    let now = world.now;
    let reset = ftll_protocol::hub::Command::Reset {
        project: PROJECT.into(),
    };
    hub::apply(world.core(), &"reset".into(), reset, now).unwrap();
    world.settle_loop(true);
    let audit = hub::audit(world.core()).unwrap();
    let mut problems = Vec::new();
    let fed = audit
        .inbox
        .iter()
        .filter(|(origin, _)| origin.as_deref().is_some_and(|o| !o.starts_with("request:")))
        .count();
    if fed != world.finished {
        problems.push(format!(
            "{} worker turns ended, {fed} inbox events fed",
            world.finished
        ));
    }
    if let Some(undelivered) = audit.inbox.iter().find(|(_, wake)| wake.is_none()) {
        problems.push(format!("an event never woke the PM: {undelivered:?}"));
    }
    let mut reached: BTreeMap<i64, usize> = BTreeMap::new();
    for (request, _, _) in &world.messages {
        let wake: i64 = request
            .as_str()
            .split('/')
            .nth(3)
            .and_then(|w| w.parse().ok())
            .unwrap_or(-1);
        *reached.entry(wake).or_default() += 1;
    }
    for (id, state, ..) in &audit.wakes {
        let times = reached.get(id).copied().unwrap_or_default();
        if times != 1 {
            problems.push(format!("wake {id} ({state}) reached the PM {times} times"));
        }
        if state == "sending" || state == "sent" {
            problems.push(format!("wake {id} is still {state}"));
        }
    }
    let churn: Vec<_> = audit.wakes.iter().filter(|w| w.4).collect();
    for (i, wake) in churn.iter().enumerate() {
        for source in &wake.3 {
            let within = churn[..i]
                .iter()
                .filter(|w| w.2 > wake.2 - TIGHT_WINDOW_MS && w.3.contains(source))
                .count();
            // A reset lets one more through; nothing else may.
            if within > TIGHT_WAKES as usize {
                problems.push(format!("{source} woke the PM {} times in 3 minutes", within + 1));
            }
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{}\nhistory:\n{}",
            problems.join("\n"),
            world.trace.join("\n")
        ))
    }
}

fn env(name: &str) -> Option<u64> {
    std::env::var(name).ok().and_then(|v| v.parse().ok())
}

#[test]
fn the_wake_loop_holds_its_invariants_under_restarts_gaps_and_lost_replies() {
    if let Some(seed) = env("FTLL_SIM_SEED") {
        run_seed(seed).unwrap();
        return;
    }
    let seeds = env("FTLL_SIM_SEEDS").unwrap_or(500);
    let first = env("FTLL_SIM_FIRST").unwrap_or(0);
    let cores = std::thread::available_parallelism().map_or(1, usize::from) as u64;
    let threads = env("FTLL_SIM_THREADS").unwrap_or((cores / 3).max(1)).max(1);
    let next = AtomicU64::new(first);
    let failures = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let seed = next.fetch_add(1, Ordering::Relaxed);
                    if seed >= first + seeds {
                        return;
                    }
                    if let Err(error) = run_seed(seed) {
                        failures.lock().unwrap().push(format!("seed {seed}: {error}"));
                    }
                }
            });
        }
    });
    let failures = failures.into_inner().unwrap();
    assert!(
        failures.is_empty(),
        "{} of {seeds} seeds failed (rerun one with FTLL_SIM_SEED):\n{}",
        failures.len(),
        failures.iter().take(3).cloned().collect::<Vec<_>>().join("\n\n")
    );
}

// Outbox and the decision queue (H4): notices answered across restarts, approvals answered from
// the queue while their satellite reconnects, two devices answering at once. Each answer acts
// once.

use ftll_commander::hub::outbox::{self, Sent};
use ftll_commander::queue;
use ftll_protocol::hub::outbox::{Ask, Level, NoticeId};
use ftll_protocol::queue::{Answer, Kind};
use ftll_protocol::{ApprovalDecision, ApprovalId, ApprovalKind, ItemStatus, TurnItem, TurnItemBody};

impl World {
    /// The PM sends a notice under the tool call `call`.
    fn notify(&mut self, call: &str, level: Level, options: &[&str]) -> Result<Sent, RpcError> {
        let pm = self.pm().expect("a PM");
        let (machine, now) = (self.machine.clone(), self.now);
        let ask = Ask {
            level: Some(level),
            title: format!("Decide {call}"),
            options: options.iter().map(|o| o.to_string()).collect(),
            recommended: (!options.is_empty()).then_some(0),
            ..Ask::default()
        };
        outbox::notify(
            self.core(),
            NoticeId(format!("n:{call}")),
            &pm,
            &machine,
            &PROJECT.into(),
            ask,
            now,
        )
    }

    fn queue(&mut self) -> ftll_protocol::queue::Queue {
        let now = self.now;
        queue::snapshot(self.core(), now).unwrap().0
    }

    fn answer(&mut self, entry: &str, answer: Answer) -> Result<queue::Answered, RpcError> {
        let now = self.now;
        queue::answer(self.core(), entry, answer, now)
    }

    /// `thread` (a worker's) asks for approval `approval` mid-turn.
    fn ask_approval(&mut self, thread: &ThreadId, approval: &str) -> String {
        let run = self.start_run(thread);
        let ordinal = self.next;
        let item = TurnItem {
            id: TurnItemId(self.id("item")),
            thread: thread.clone(),
            run: Some(run),
            ordinal,
            status: ItemStatus::Running,
            body: TurnItemBody::ApprovalRequest {
                approval: ApprovalId(approval.into()),
                action: "shell".into(),
                resources: vec!["cargo test".into()],
                decision: None,
                kind: ApprovalKind::Command,
                always: vec!["cargo *".into()],
                diff: None,
                reason: None,
                subagent: None,
            },
            parent: None,
            started_at: Some(self.now),
            ended_at: None,
        };
        self.append(vec![
            Event::ItemUpserted { item },
            Event::ThreadStatusChanged {
                thread: thread.clone(),
                status: ThreadStatus::NeedsApproval,
            },
        ]);
        format!("approval:{thread}:{approval}")
    }

    /// One step of the queue's driver against the stand-in satellite: `offline` answers that it
    /// is queued for the machine; `lose` loses the reply. Returns how many answers it sent.
    fn drive_queue(&mut self, offline: bool, lose: bool, applied: &mut BTreeMap<String, usize>) -> usize {
        let pending = queue::plan(self.core()).unwrap();
        let count = pending.len();
        for p in pending {
            let outcome = if offline {
                Ok(Reply::Queued {
                    machine: self.machine.clone(),
                    expires_at: self.now + 1,
                })
            } else if let Some(outcome) = self.receipts.get(&p.request) {
                outcome.clone()
            } else {
                // The satellite takes the decision: the item settles, the run goes on.
                let Command::ApprovalRespond { thread, approval, .. } = &p.route.command else {
                    panic!("an approval's answer routes approval.respond");
                };
                *applied.entry(approval.to_string()).or_default() += 1;
                self.append(vec![Event::ThreadStatusChanged {
                    thread: thread.clone(),
                    status: ThreadStatus::Running,
                }]);
                self.resolve_approval(thread, approval);
                self.receipts.insert(p.request.clone(), Ok(Reply::Accepted));
                self.trace.push(format!("{} took {}", self.machine, p.request));
                Ok(Reply::Accepted)
            };
            if lose {
                self.trace.push(format!("lost the reply to {}", p.request));
                continue;
            }
            let now = self.now;
            queue::delivered(self.core(), &p.entry, p.attempt, outcome, now).unwrap();
        }
        count
    }

    fn resolve_approval(&mut self, thread: &ThreadId, approval: &ApprovalId) {
        let mut item = self
            .origin
            .request_item(thread, approval)
            .unwrap()
            .expect("the satellite has the request");
        item.status = ItemStatus::Completed;
        if let TurnItemBody::ApprovalRequest { decision, .. } = &mut item.body {
            *decision = Some(ApprovalDecision::Once);
        }
        self.append(vec![Event::ItemUpserted { item }]);
    }
}

use ftll_protocol::Command;

#[test]
fn a_notice_asked_then_a_restart_then_answered_reaches_the_pm_exactly_once() {
    let mut world = World::new(settings(0));
    let sent = world
        .notify("merge", Level::Attention, &["Merge", "Hold"])
        .unwrap();
    assert_eq!(sent, Sent::New(NoticeId("n:merge".into())));
    let entries = world.queue().entries;
    assert_eq!(entries.len(), 1);
    assert_eq!(
        (entries[0].kind, entries[0].swarm, entries[0].recommended),
        (Kind::Notice, true, Some(0))
    );
    assert!(entries[0].notify, "attention notifies outside quiet hours");
    world.restart();
    // The tool call resent after the restart: still one notice.
    assert_eq!(
        world
            .notify("merge", Level::Attention, &["Merge", "Hold"])
            .unwrap(),
        sent
    );
    let merge = Answer::Text { text: "Merge".into() };
    assert!(matches!(
        world.answer("notice:n:merge", merge.clone()).unwrap(),
        queue::Answered::Here { hub: true, .. }
    ));
    // A second device: the same answer is a repeat, another is refused.
    assert_eq!(
        world.answer("notice:n:merge", merge.clone()).unwrap(),
        queue::Answered::Again
    );
    let late = world.answer("notice:n:merge", Answer::Text { text: "Hold".into() });
    assert_eq!(late.unwrap_err().code, ErrorCode::Conflict);
    world.restart();
    assert_eq!(
        world.answer("notice:n:merge", merge).unwrap(),
        queue::Answered::Again
    );
    assert!(world.queue().entries.is_empty(), "cleared on every device");
    world.settle_loop(true);
    let messages = world.wake_messages();
    assert_eq!(messages.len(), 1, "one delivery: {:#?}", world.trace);
    assert!(
        messages[0].2.contains("outbox_answered") && messages[0].2.contains("Merge"),
        "{}",
        messages[0].2
    );
}

#[test]
fn an_approval_answered_from_the_queue_while_its_satellite_reconnects_lands_once() {
    let mut world = World::new(settings(0));
    let worker = world.launch_worker();
    let key = world.ask_approval(&worker, "per_1");
    world.deliver_all();
    // A swarm question beside it: both in one queue, oldest first.
    world.now += 1_000;
    world
        .notify("deploy", Level::Attention, &["Deploy", "Wait"])
        .unwrap();
    let queue_now = world.queue();
    let keys: Vec<&str> = queue_now.entries.iter().map(|e| e.key.as_str()).collect();
    assert_eq!(keys, [key.as_str(), "notice:n:deploy"]);
    assert_eq!(queue_now.entries[0].kind, Kind::Approval);
    assert_eq!(queue_now.entries[0].machine, Some(world.machine.clone()));

    let mut applied = BTreeMap::new();
    let once = Answer::Approval {
        decision: ApprovalDecision::Once,
    };
    assert_eq!(world.answer(&key, once.clone()).unwrap(), queue::Answered::Routed);
    assert!(
        world.queue().entries.iter().all(|e| e.key != key),
        "answered, it leaves the queue on every device"
    );
    // The satellite is away: the answer waits in its outbox. Then it reconnects, takes it, and
    // the reply is lost; the commander restarts and sends it again under the same id.
    assert_eq!(world.drive_queue(true, false, &mut applied), 1);
    world.register();
    world.drive_queue(false, true, &mut applied);
    world.restart();
    world.deliver_all();
    assert_eq!(world.drive_queue(false, false, &mut applied), 1);
    world.deliver_all();
    assert_eq!(
        world.drive_queue(false, false, &mut applied),
        0,
        "nothing left to send"
    );
    assert_eq!(
        applied.get("per_1"),
        Some(&1),
        "the run went on once: {:#?}",
        world.trace
    );
    assert_eq!(world.answer(&key, once).unwrap(), queue::Answered::Again);
    let left: Vec<String> = world.queue().entries.into_iter().map(|e| e.key).collect();
    assert_eq!(left, ["notice:n:deploy"]);
    assert_eq!(queue::audit(world.core()).unwrap(), [(key, "done".to_owned(), 0)]);
}

#[test]
fn quiet_hours_hold_attention_but_urgent_notifies_and_dnd_ends_in_a_brief() {
    let mut world = World::new(settings(0));
    // 23:30 UTC, inside quiet hours 22:00 to 07:00 UTC.
    world.now = (world.now / 86_400_000) * 86_400_000 + (23 * 60 + 30) * 60_000;
    for (key, value) in [
        ("attention.quiet_hours", serde_json::json!(true)),
        ("attention.timezone", serde_json::json!("UTC")),
    ] {
        queue::set_setting(world.core(), key, value).unwrap();
    }
    world.notify("night", Level::Attention, &["Yes", "No"]).unwrap();
    world.notify("fire", Level::Urgent, &["Stop", "Go on"]).unwrap();
    let held = world.queue();
    assert!(matches!(
        held.held,
        Some(ftll_protocol::hub::outbox::Held::Quiet { .. })
    ));
    let notify: Vec<(&str, bool)> = held.entries.iter().map(|e| (e.key.as_str(), e.notify)).collect();
    assert_eq!(
        notify,
        [("notice:n:fire", true), ("notice:n:night", false)],
        "urgent first and notifies; attention waits in the queue, quietly"
    );
    // Do not disturb for an hour: nothing notifies, and when it ends the brief lists what came.
    // From the satellite's clock, which stamps its runs.
    world.now = ftll_store::now();
    let start = world.now;
    let now = world.now;
    queue::pause(world.core(), Some(now + 3_600_000), now).unwrap();
    world.now += 60_000;
    world.notify("during", Level::Digest, &[]).unwrap();
    let worker = world.launch_worker();
    world.worker_turn(&worker, RunOutcome::Completed);
    world.deliver_all();
    assert!(world.queue().entries.iter().all(|e| !e.notify));
    world.now = start + 3_600_000 + 1;
    let now = world.now;
    assert!(
        queue::seen(world.core(), now).unwrap(),
        "back after do not disturb: a brief"
    );
    let brief = world.queue().brief.expect("the brief");
    assert!(brief.dnd && brief.from == start);
    assert!(
        brief.unread.iter().any(|l| l.text == "Decide during"),
        "{brief:?}"
    );
    assert!(
        brief
            .completed
            .iter()
            .any(|l| l.text.starts_with("Worker finished")),
        "{brief:?}"
    );
    queue::dismiss_brief(world.core()).unwrap();
    assert!(world.queue().brief.is_none());
}

/// One seed's history of notices, approvals and answers from two devices, with restarts, lost
/// replies, an offline satellite and reconnects; then the invariants.
fn run_queue_seed(seed: u64) -> Result<(usize, usize), String> {
    let mut rng = Rng(seed ^ 0x4a4a);
    let mut world = World::new(settings(0));
    let worker = world.launch_worker();
    let mut applied = BTreeMap::new();
    let mut notices: Vec<String> = Vec::new();
    // What each entry was answered with first, as the devices saw it accepted.
    let mut first: BTreeMap<String, Answer> = BTreeMap::new();
    let mut busy = false;
    for step in 0..50 {
        match rng.below(100) {
            0..15 => {
                let call = format!("c{step}");
                if world.notify(&call, Level::Attention, &["A", "B"]).is_ok() {
                    notices.push(format!("notice:n:{call}"));
                }
            }
            15..25 if !busy => {
                world.ask_approval(&worker, &format!("per_{step}"));
                busy = true;
            }
            25..50 => {
                // Two devices answer whatever waits, possibly differently, possibly at once.
                let entries = world.queue().entries;
                if entries.is_empty() {
                    continue;
                }
                let entry = entries[rng.below(entries.len())].clone();
                for _device in 0..1 + rng.below(2) {
                    let answer = match entry.kind {
                        Kind::Approval => Answer::Approval {
                            decision: ApprovalDecision::Once,
                        },
                        _ => Answer::Text {
                            text: ["A", "B"][rng.below(2)].into(),
                        },
                    };
                    match world.answer(&entry.key, answer.clone()) {
                        Ok(queue::Answered::Again) => {
                            if first.get(&entry.key) != Some(&answer) {
                                return Err(format!("{} took a second, different answer", entry.key));
                            }
                        }
                        Ok(_) => {
                            if first.insert(entry.key.clone(), answer).is_some() {
                                return Err(format!("{} was answered twice", entry.key));
                            }
                        }
                        Err(error) if error.code == ErrorCode::Conflict => {}
                        Err(error) => return Err(format!("{}: {error}", entry.key)),
                    }
                }
            }
            50..70 => {
                let (offline, lose) = (rng.percent(25), rng.percent(20));
                world.drive_queue(offline, lose, &mut applied);
                if !offline {
                    world.deliver_all();
                    busy = world.queue().entries.iter().any(|e| e.kind == Kind::Approval)
                        || !queue::plan(world.core()).unwrap().is_empty();
                }
            }
            70..80 => world.restart(),
            80..85 => world.register(),
            85..90 => world.crash_mid_mirror(),
            _ => {
                let count = 1 + rng.below(4);
                world.deliver(count);
            }
        }
    }
    // Quiet: everything delivered, every answer sent, the wake loop run dry.
    for _ in 0..10 {
        world.deliver_all();
        world.drive_queue(false, false, &mut applied);
    }
    world.deliver_all();
    world.settle_loop(true);
    let mut problems = Vec::new();
    for (approval, times) in &applied {
        if *times != 1 {
            problems.push(format!("{approval} was applied {times} times"));
        }
    }
    let answered_approvals = first.keys().filter(|k| k.starts_with("approval:")).count();
    if applied.len() != answered_approvals {
        problems.push(format!(
            "{answered_approvals} approvals answered, {} applied",
            applied.len()
        ));
    }
    let audit = hub::audit(world.core()).unwrap();
    for notice in notices.iter().filter(|n| first.contains_key(*n)) {
        let fed = audit
            .inbox
            .iter()
            .filter(|(o, _)| o.as_deref() == Some(notice.as_str()))
            .count();
        if fed != 1 {
            problems.push(format!("{notice}'s answer reached the inbox {fed} times"));
        }
    }
    if let Some(stuck) = queue::audit(world.core())
        .unwrap()
        .into_iter()
        .find(|(_, state, _)| state == "sending")
    {
        problems.push(format!("{stuck:?} is still on its way"));
    }
    let shown: Vec<String> = world.queue().entries.into_iter().map(|e| e.key).collect();
    for key in first.keys() {
        if shown.contains(key) {
            problems.push(format!("{key} was answered but still shows"));
        }
    }
    if problems.is_empty() {
        Ok((answered_approvals, first.len() - answered_approvals))
    } else {
        Err(format!(
            "{}\nhistory:\n{}",
            problems.join("\n"),
            world.trace.join("\n")
        ))
    }
}

#[test]
fn the_queue_acts_once_per_answer_under_restarts_reconnects_and_lost_replies() {
    if let Some(seed) = env("FTLL_SIM_SEED") {
        run_queue_seed(seed).unwrap();
        return;
    }
    let seeds = env("FTLL_SIM_SEEDS").unwrap_or(200);
    let first = env("FTLL_SIM_FIRST").unwrap_or(0);
    let (mut approvals, mut others, mut failures) = (0, 0, Vec::new());
    for seed in first..first + seeds {
        match run_queue_seed(seed) {
            Ok((a, o)) => (approvals, others) = (approvals + a, others + o),
            Err(error) => failures.push(format!("seed {seed}: {error}")),
        }
    }
    assert!(
        failures.is_empty(),
        "{}",
        failures[..failures.len().min(3)].join("\n\n")
    );
    assert!(
        approvals > seeds as usize && others > seeds as usize,
        "the seeds answer things: {approvals} approvals, {others} others"
    );
}
