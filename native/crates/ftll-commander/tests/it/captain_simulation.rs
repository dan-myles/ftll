//! Deterministic simulation of named swarms (captains, H7): the hub's wake loop scoped to a
//! captain's crew, driving the commander's core directly with a clock of its own. A satellite's
//! log grows (the captain's turns, its crew finishing, a crew thread asking for approval), its
//! feed reaches the mirror in random batches, and the driver's actions run against a stand-in
//! satellite that keeps receipts by request id. A person releases and adds crew threads.
//!
//! Faults: the commander restarts at random (also mid-wake, a send's reply lost), crashes between
//! a mirror's commit and the feed (a mirror gap), and replies are lost on the way back.
//! Invariants, once the loop is quiet: every crew turn that ended (or wait) while the thread was in
//! the crew is exactly one inbox event, and none from a released thread; every event woke the
//! captain in exactly one wake; every wake reached the captain exactly once and is settled.
//!
//! Runs `FTLL_SIM_SEEDS` seeds (300 by default) from `FTLL_SIM_FIRST`, or one `FTLL_SIM_SEED`,
//! `FTLL_SIM_THREADS` at a time.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use ftll_commander::captain::{self, Action, wake};
use ftll_commander::{Core, Error, Generation, hub};
use ftll_protocol::captain::{self as wire, CaptainId, RunsOn};
use ftll_protocol::hub::Settings;
use ftll_protocol::machine::{Load, Registration};
use ftll_protocol::{
    ErrorCode, Event, MachineId, Millis, Project, Reply, RequestId, RpcError, Run, RunId, RunOutcome,
    RunStatus, Seq, Thread, ThreadId, ThreadStatus, TurnItemId,
};

const PROJECT: &str = "p-app";

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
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
        group: None,
        id: id.clone(),
        project: PROJECT.into(),
        title: title.into(),
        backend: "scripted".into(),
        model: None,
        variant: None,
        status: ThreadStatus::Idle,
        created_at: 1,
        updated_at: 1,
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
    }
}

fn id() -> CaptainId {
    "parity".into()
}

struct World {
    dir: tempfile::TempDir,
    core: Option<Core>,
    machine: MachineId,
    origin: ftll_store::Store,
    generation: Generation,
    now: Millis,
    next: u64,
    receipts: HashMap<RequestId, Result<Reply, RpcError>>,
    /// Captain turns going.
    running: Vec<(ThreadId, RunId)>,
    /// Every message that started a captain turn: its request id.
    messages: Vec<RequestId>,
    crew: Vec<ThreadId>,
    released: HashSet<ThreadId>,
    /// Crew events that must reach the inbox: turns ended and waits, by crew members.
    expected: usize,
    trace: Vec<String>,
}

impl World {
    fn new(coalesce_ms: u64) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path()).unwrap();
        let origin = ftll_store::Store::open_in_memory(&[]).unwrap();
        let mut world = Self {
            dir,
            core: Some(core),
            machine: "sat-1".into(),
            origin,
            generation: Generation(0),
            now: ftll_store::now(),
            next: 0,
            receipts: HashMap::new(),
            running: Vec::new(),
            messages: Vec::new(),
            crew: Vec::new(),
            released: HashSet::new(),
            expected: 0,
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
                git: None,
                remote: None,
                repo: None,
            },
        }]);
        world.deliver(usize::MAX);
        let create = wire::Command::Create {
            repositories: Vec::new(),
            captain: id(),
            project: PROJECT.into(),
            name: "Parity".into(),
            settings: Box::new(Settings {
                coalesce_ms: Some(coalesce_ms),
                ..Settings::default()
            }),
            runs_on: RunsOn::Any,
        };
        let now = world.now;
        captain::apply(world.core(), &"create".into(), create, now).unwrap();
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
            labels: Vec::new(),
            fleet: None,
        };
        let now = self.now;
        let registered = self.core().register(registration, "sat-1".into(), now).unwrap();
        self.generation = registered.generation;
    }

    fn append(&mut self, events: Vec<Event>) {
        self.origin.append_events(events).unwrap();
    }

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
                login: None,
                id: run.clone(),
                thread: thread.clone(),
                status: RunStatus::Running,
                started_at: self.now,
                ended_at: None,
            },
        }]);
        run
    }

    fn lead(&mut self) -> Option<ThreadId> {
        let now = self.now;
        let captains = captain::snapshot(self.core(), now).unwrap();
        captains.into_iter().find(|c| c.id == id()).and_then(|c| c.thread)
    }

    /// A thread the captain launched: in its crew from the launch's record.
    fn launch(&mut self) -> ThreadId {
        let thread_id = ThreadId(self.id("w"));
        self.append(vec![Event::ThreadCreated {
            thread: thread(&thread_id, "Crew"),
        }]);
        self.deliver_all();
        let lead = self.lead().expect("a captain thread to launch from");
        let machine = self.machine.clone();
        hub::adopt(self.core(), &thread_id, &lead, &PROJECT.into(), &machine).unwrap();
        self.crew.push(thread_id.clone());
        thread_id
    }

    fn member(&self, thread: &ThreadId) -> bool {
        !self.released.contains(thread)
    }

    /// A crew thread's turn: its end is in the log in the same delivery as its start.
    fn crew_turn(&mut self, thread: &ThreadId, outcome: RunOutcome) {
        let run = self.start_run(thread);
        self.append(vec![Event::RunFinished {
            thread: thread.clone(),
            run,
            outcome,
        }]);
        // Membership is decided at feed time: only count it once it is fed while a member.
        self.deliver_all();
        if self.member(thread) {
            self.expected += 1;
        }
        self.trace.push(format!("{thread} finished a turn"));
    }

    /// A crew thread starts waiting on the user, then is answered.
    fn crew_waits(&mut self, thread: &ThreadId) {
        self.append(vec![
            Event::ThreadStatusChanged {
                activity: None,
                thread: thread.clone(),
                status: ThreadStatus::NeedsApproval,
            },
            Event::ThreadStatusChanged {
                activity: None,
                thread: thread.clone(),
                status: ThreadStatus::Idle,
            },
        ]);
        self.deliver_all();
        if self.member(thread) {
            self.expected += 1;
        }
        self.trace.push(format!("{thread} waited on the user"));
    }

    fn release(&mut self, thread: &ThreadId, add: bool) {
        let command = if add {
            wire::Command::CrewAdd {
                captain: id(),
                thread: thread.clone(),
            }
        } else {
            wire::Command::CrewRelease {
                captain: id(),
                thread: thread.clone(),
            }
        };
        let (request, now) = (RequestId(self.id("crew")), self.now);
        captain::apply(self.core(), &request, command, now).unwrap();
        if add {
            self.released.remove(thread);
        } else {
            self.released.insert(thread.clone());
        }
        self.trace
            .push(format!("{thread} {}", if add { "added" } else { "released" }));
    }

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
            Action::Create {
                captain: who,
                placing,
                ..
            } => {
                let outcome = match self.receipts.get(&placing.request) {
                    Some(outcome) => outcome.clone(),
                    None => {
                        let lead = ThreadId(self.id("lead"));
                        let made = thread(&lead, "Parity");
                        self.append(vec![Event::ThreadCreated { thread: made.clone() }]);
                        self.deliver_all();
                        let outcome = Ok(Reply::Thread { thread: made });
                        self.receipts.insert(placing.request.clone(), outcome.clone());
                        self.trace.push(format!("made captain thread {lead}"));
                        outcome
                    }
                };
                if lose {
                    return;
                }
                let now = self.now;
                wake::started(self.core(), &who, &placing, outcome, true, now).unwrap();
            }
            Action::Send {
                wake: wake_id,
                attempt,
                thread,
                request,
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
                            self.messages.push(request.clone());
                            self.trace.push(format!("wake {wake_id} reached {thread}"));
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
                    self.trace.push(format!("lost wake {wake_id}'s reply"));
                    return;
                }
                let now = self.now;
                wake::sent(self.core(), wake_id, attempt, outcome, now).unwrap();
            }
            Action::Errand { .. } => panic!("a named swarm cannot start a Construct errand"),
            Action::Delete { .. } => {}
        }
    }

    fn lead_turn_ends(&mut self, outcome: RunOutcome) {
        if !self.running.is_empty() {
            let (lead, run) = self.running.remove(0);
            self.append(vec![Event::RunFinished {
                thread: lead,
                run,
                outcome,
            }]);
        }
    }

    fn settle_loop(&mut self, finish_turns: bool) {
        for _ in 0..200 {
            self.deliver_all();
            let acted = self.step(false);
            self.deliver_all();
            if finish_turns && !self.running.is_empty() {
                self.lead_turn_ends(RunOutcome::Completed);
                continue;
            }
            if acted == 0 {
                let now = self.now;
                let captains = captain::snapshot(self.core(), now).unwrap();
                let c = captains.into_iter().find(|c| c.id == id()).unwrap();
                let waiting = !c.pending.is_empty() || c.alert.as_ref().is_some_and(|a| a.until.is_some());
                if !waiting || !finish_turns {
                    return;
                }
                self.now += 60 * 60 * 1000;
            }
        }
        panic!("the loop never settled: {}", self.trace.join("\n"));
    }
}

fn run_seed(seed: u64) -> Result<(), String> {
    let mut rng = Rng(seed);
    let coalesce = [0, 5_000, 30_000][rng.below(3)];
    let mut world = World::new(coalesce);
    let count = 1 + rng.below(3);
    let crew: Vec<ThreadId> = (0..count).map(|_| world.launch()).collect();
    for _ in 0..60 {
        match rng.below(100) {
            0..25 => {
                let thread = crew[rng.below(crew.len())].clone();
                let outcome = if rng.percent(20) {
                    RunOutcome::Failed { message: "x".into() }
                } else {
                    RunOutcome::Completed
                };
                world.crew_turn(&thread, outcome);
            }
            25..32 => {
                let thread = crew[rng.below(crew.len())].clone();
                world.crew_waits(&thread);
            }
            32..38 => {
                let thread = crew[rng.below(crew.len())].clone();
                let add = world.released.contains(&thread);
                world.release(&thread, add);
            }
            38..58 => {
                let lose = rng.percent(15);
                world.step(lose);
            }
            58..70 => {
                let outcome = if rng.percent(15) {
                    RunOutcome::Failed {
                        message: "provider".into(),
                    }
                } else {
                    RunOutcome::Completed
                };
                world.lead_turn_ends(outcome);
                let count = 1 + rng.below(4);
                world.deliver(count);
            }
            70..80 => world.now += [1_000, 20_000, 90_000, 400_000][rng.below(4)],
            80..88 => world.restart(),
            88..93 => world.crash_mid_mirror(),
            _ => {
                let request = RequestId(world.id("ask"));
                let now = world.now;
                let _ = captain::apply(world.core(), &request, wire::Command::Wake { captain: id() }, now);
            }
        }
    }
    let now = world.now;
    captain::apply(
        world.core(),
        &"reset".into(),
        wire::Command::Reset { captain: id() },
        now,
    )
    .unwrap();
    world.settle_loop(true);
    let audit = captain::audit(world.core()).unwrap();
    let mut problems = Vec::new();
    let fed = audit
        .inbox
        .iter()
        .filter(|(origin, _)| origin.as_deref().is_some_and(|o| !o.starts_with("request:")))
        .count();
    if fed != world.expected {
        problems.push(format!("{} crew events, {fed} inbox events fed", world.expected));
    }
    if let Some(undelivered) = audit.inbox.iter().find(|(_, wake)| wake.is_none()) {
        problems.push(format!("an event never woke the captain: {undelivered:?}"));
    }
    let mut reached: BTreeMap<i64, usize> = BTreeMap::new();
    for request in &world.messages {
        let wake: i64 = request
            .as_str()
            .split('/')
            .nth(3)
            .and_then(|w| w.parse().ok())
            .unwrap_or(-1);
        *reached.entry(wake).or_default() += 1;
    }
    for (wake, state) in &audit.wakes {
        let times = reached.get(wake).copied().unwrap_or_default();
        if times != 1 {
            problems.push(format!("wake {wake} ({state}) reached the captain {times} times"));
        }
        if state == "sending" || state == "sent" {
            problems.push(format!("wake {wake} is still {state}"));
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
fn a_named_swarms_wake_loop_holds_its_invariants_under_restarts_gaps_lost_replies_and_releases() {
    if let Some(seed) = env("FTLL_SIM_SEED") {
        run_seed(seed).unwrap();
        return;
    }
    let seeds = env("FTLL_SIM_SEEDS").unwrap_or(ftll_testkit::tier::seeds(300));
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

#[test]
fn a_crew_question_survives_restart_but_does_not_follow_the_next_run() {
    let mut world = World::new(600_000);
    let worker = world.launch();
    let run = world.start_run(&worker);
    let ask = ftll_protocol::tool::Question {
        id: "q:release".into(),
        thread: worker.clone(),
        machine: world.machine.clone(),
        project: PROJECT.into(),
        text: "Which label?".into(),
        options: vec![],
        asked_at: world.now,
        answer: None,
        answered_at: None,
        decision_card: None,
        push_hooks: None,
        secret_name: None,
    };
    // The MCP call can beat RunStarted to the commander. A replay after a restart must not
    // produce a second inbox entry.
    ftll_commander::tools::ask::asked(world.core(), ask.clone(), Some(run.clone())).unwrap();
    world.deliver_all();
    world.restart();
    ftll_commander::tools::ask::asked(world.core(), ask.clone(), Some(run.clone())).unwrap();
    let crew_status = |w: &mut World| captain::crew(w.core(), &id(), 1).unwrap()[0].status;
    assert_eq!(crew_status(&mut world), ThreadStatus::NeedsInput);
    let events = captain::snapshot(world.core(), 0).unwrap().pop().unwrap().pending;
    assert_eq!(events.len(), 1);
    assert_eq!(events[0].kind, ftll_protocol::hub::InboxKind::ThreadWaiting);
    assert_eq!(events[0].thread.as_ref(), Some(&worker));
    assert_eq!(events[0].machine.as_ref(), Some(&world.machine));
    assert!(!events[0].summary.contains("Which label?"));
    let version = world.core().hub_signal().value();
    let now = world.now;
    ftll_commander::queue::answer(
        world.core(),
        "ask:q:release",
        ftll_protocol::queue::Answer::Text { text: "Blue".into() },
        now,
    )
    .unwrap();
    assert_ne!(version, world.core().hub_signal().value());
    assert_eq!(crew_status(&mut world), ThreadStatus::Running);

    // Leave another question unanswered when this run ends.
    let second = ftll_protocol::tool::Question {
        id: "q:next".into(),
        ..ask
    };
    ftll_commander::tools::ask::asked(world.core(), second, Some(run.clone())).unwrap();
    assert_eq!(crew_status(&mut world), ThreadStatus::NeedsInput);
    world.append(vec![Event::RunFinished {
        thread: worker.clone(),
        run,
        outcome: RunOutcome::Interrupted {
            reason: "Stopped".into(),
        },
    }]);
    world.crash_mid_mirror();
    assert_eq!(crew_status(&mut world), ThreadStatus::Interrupted);
    world.start_run(&worker);
    world.deliver_all();
    assert_eq!(crew_status(&mut world), ThreadStatus::Running);
    assert_eq!(
        ftll_commander::tools::ask::waiting(world.core()).unwrap().len(),
        1
    );
}

#[test]
fn swarm_pull_requests_include_the_lead_and_drop_released_workers_across_restart() {
    let mut world = World::new(100);
    let lead = world.lead().unwrap();
    let worker = world.launch();
    let link = |thread, number| Event::ThreadPrLinked {
        thread,
        pr: ftll_protocol::git::ThreadPr {
            number,
            ..Default::default()
        },
    };
    world.append(vec![link(lead, 4), link(worker.clone(), 7)]);
    world.deliver_all();
    let linked = |w: &mut World| captain::linked_pulls(w.core(), &PROJECT.into(), &id()).unwrap();
    assert_eq!(linked(&mut world), HashSet::from([4, 7]));
    world.release(&worker, false);
    world.restart();
    assert_eq!(linked(&mut world), HashSet::from([4]));
    assert!(captain::linked_pulls(world.core(), &"another".into(), &id()).is_err());
}

/// The mirror saw a second turn before the driver had a chance to collect
/// the first. Drop the stop action, then crash at the mirror commit. The
/// next plan must still stop the run and record a single partial result.
#[test]
fn an_errand_keeps_its_turn_limit_and_result_across_restarts() {
    use ftll_commander::chief::errand::Step;
    let mut world = World::new(600_000);
    let now = world.now;
    let db = rusqlite::Connection::open(world.dir.path().join(ftll_commander::core::DATABASE)).unwrap();
    let chief = CaptainId("chief".into());
    captain::apply(
        world.core(),
        &"make-chief".into(),
        wire::Command::Create {
            repositories: Vec::new(),
            captain: chief.clone(),
            project: PROJECT.into(),
            name: "Construct".into(),
            settings: Default::default(),
            runs_on: RunsOn::Any,
        },
        now,
    )
    .unwrap();
    world.settle_loop(false);
    let worker = ThreadId("errand-worker".into());
    world.append(vec![Event::ThreadCreated {
        thread: thread(&worker, "Errand"),
    }]);
    db.execute(
        "INSERT INTO chief_errands (id, machine, parent, thread, brief, state, at, deadline, turns)
                VALUES ('job', 'sat-1', 'lead', ?1, 'draft', 'running', ?2, ?3, 1)",
        rusqlite::params![worker.as_str(), now, now + 60_000],
    )
    .unwrap();
    let first = world.start_run(&worker);
    world.append(vec![Event::RunFinished {
        thread: worker.clone(),
        run: first,
        outcome: RunOutcome::Completed,
    }]);
    let second = world.start_run(&worker);
    world.deliver_all();
    for _ in 0..2 {
        let plan = wake::plan(world.core(), now).unwrap();
        assert!(plan.actions.iter().any(|action|
            matches!(action, Action::Errand { step: Step::Stop(t, run), .. } if *t == worker && *run == second)
        ));
        world.restart();
    }
    world.append(vec![Event::RunFinished {
        thread: worker,
        run: second,
        outcome: RunOutcome::Interrupted {
            reason: "limit".into(),
        },
    }]);
    world.crash_mid_mirror();
    for _ in 0..2 {
        wake::plan(world.core(), now).unwrap();
        world.restart();
    }
    let state: String = db
        .query_row("SELECT state FROM chief_errands WHERE id='job'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(state, "partial");
    let history = captain::drive::history(&db, &chief, "errands/job.md").unwrap();
    assert_eq!(history.len(), 1);
    let reports = captain::audit(world.core())
        .unwrap()
        .inbox
        .into_iter()
        .filter(|(origin, _)| origin.as_deref() == Some("errand:job"))
        .count();
    assert_eq!(reports, 1);
}

#[test]
fn commander_dreams_once_at_four_even_after_a_restart() {
    use ftll_protocol::hub::dream::{Config, Trigger};
    let mut w = World::new(600_000);
    let now = w.now;
    let db = rusqlite::Connection::open(w.dir.path().join(ftll_commander::core::DATABASE)).unwrap();
    db.execute(
        "INSERT INTO chief (id, project, created, updated) VALUES (1, ?1, ?2, ?2)",
        rusqlite::params![PROJECT, now],
    )
    .unwrap();
    captain::apply(
        w.core(),
        &"make-chief".into(),
        wire::Command::Create {
            repositories: Vec::new(),
            captain: CaptainId("chief".into()),
            project: PROJECT.into(),
            name: "Construct".into(),
            settings: Default::default(),
            runs_on: RunsOn::Any,
        },
        now,
    )
    .unwrap();
    let config = hub::dream::config(&db, &PROJECT.into()).unwrap();
    assert_eq!(config.nightly_at, "04:00");
    hub::dream::configure(
        w.core(),
        &PROJECT.into(),
        &Config {
            timezone: Some("UTC".into()),
            ..config
        },
        now,
    )
    .unwrap();
    let day = 86_400_000;
    let slot = now - now.rem_euclid(day) + day + 4 * 3_600_000;
    // Always use the first slot after opt-in.
    let slot = if slot - now > day { slot - day } else { slot };
    hub::dream::plan(w.core(), slot - 1).unwrap();
    assert!(hub::dream::audit(w.core()).unwrap().is_empty());
    hub::dream::plan(w.core(), slot).unwrap();
    w.restart();
    hub::dream::plan(w.core(), slot + 1).unwrap();
    let runs = hub::dream::audit(w.core()).unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].trigger, Trigger::Nightly);
}

#[test]
fn a_timed_pause_resumes_once_after_restart_and_a_manual_pause_cancels_the_deadline() {
    use ftll_commander::chief::guard;
    let mut w = World::new(600_000);
    let db = rusqlite::Connection::open(w.dir.path().join(ftll_commander::core::DATABASE)).unwrap();
    db.execute(
        "INSERT INTO chief (id, created, updated) VALUES (1, ?1, ?1)",
        [w.now],
    )
    .unwrap();
    let at = w.now + 3_600_000;
    guard::set_paused(&db, Some("one hour"), Some(at), w.now).unwrap();
    w.restart();
    let plan = wake::plan(w.core(), at - 1).unwrap();
    assert_eq!(plan.next, Some(at));
    assert!(guard::paused(&db).unwrap().is_some());
    wake::plan(w.core(), at).unwrap();
    w.restart();
    wake::plan(w.core(), at + 1).unwrap();
    assert!(guard::paused(&db).unwrap().is_none());
    let count: i64 = db
        .query_row(
            "SELECT count(*) FROM chief_audit WHERE action = 'chief.resume'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 1);
    guard::set_paused(&db, Some("one hour"), Some(at + 100), at + 2).unwrap();
    guard::set_paused(&db, Some("manual"), None, at + 3).unwrap();
    wake::plan(w.core(), at + 100).unwrap();
    assert_eq!(guard::paused(&db).unwrap().as_deref(), Some("manual"));
}
