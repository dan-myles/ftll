//! Deterministic simulation of the outbox: clients queue `when_online` commands for machines
//! that are offline, machines link and drop (also with a newer link before the old one is noticed
//! gone), sends get lost before or after the satellite ran them, the commander restarts and
//! crashes between marking an entry sent and sending it, and time runs out on entries. One seed
//! is one exact history.
//!
//! The satellite is modelled by what makes resends safe there: a receipt per request id, so a
//! command it already ran answers its first outcome and runs nothing.
//!
//! Invariants: every queued command ends delivered or expired, never both and never neither;
//! a delivered command ran exactly once on its machine and an expired one never ran; each machine
//! ran its commands in queue order; a command whose time was up before it was first sent never
//! ran; a repeat of a request id never queues it twice; and the commander's log holds exactly one
//! `placement.queued` and one ending event per command.
//!
//! Determinism: the same seed gives the same history and outcome, whatever runs beside it. The
//! test runs a block of seeds alone and again spread over threads with others, and compares.
//!
//! `FTLL_SIM_SEEDS` (2,000 by default), `FTLL_SIM_FIRST`, `FTLL_SIM_SEED` (one seed, printing its
//! history) and `FTLL_SIM_THREADS` (a third of the cores by default) as in the mirror simulation.

use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use ftll_commander::outbox::State;
use ftll_commander::{Core, Generation};
use ftll_protocol::machine::{Load, Registration};
use ftll_protocol::placement;
use ftll_protocol::{Command, Event, LogId, MachineId, Millis, Reply, RequestId, RpcError};

/// Actions per random history.
const STEPS: usize = 150;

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

/// A send on a link, not yet answered.
struct Inflight {
    request: RequestId,
    /// Whether the satellite got it (and so ran it, or answered from its receipt).
    received: bool,
    /// The link it went on.
    generation: Generation,
}

struct Machine {
    id: MachineId,
    log: LogId,
    /// The newest link, while online.
    link: Option<Generation>,
    /// One delivery at a time per machine: the send in flight, which a newer link waits behind.
    inflight: Option<Inflight>,
    /// The satellite's receipts: request ids it has run.
    receipts: HashMap<RequestId, Reply>,
    /// What it ran, in order.
    ran: Vec<RequestId>,
}

/// What the simulated clients know of a queued command.
struct Asked {
    machine: usize,
    expires_at: Millis,
    /// Queue order, per machine.
    order: usize,
    /// When it was first sent, if ever.
    first_sent: Option<Millis>,
}

pub struct Report {
    pub violations: Vec<String>,
    pub trace: Vec<String>,
    /// A digest of the history and its outcome, the same for the same seed on any run.
    pub digest: u64,
    /// Commands delivered, expired, and sends that went again after a loss.
    pub delivered: u64,
    pub expired: u64,
    pub resent: u64,
}

struct Sim {
    rng: Rng,
    dir: tempfile::TempDir,
    core: Option<Core>,
    machines: Vec<Machine>,
    asked: BTreeMap<RequestId, Asked>,
    next_request: u64,
    next_order: usize,
    now: Millis,
    resent: u64,
    /// Once set, every send reaches its satellite: the end of a history, delivering everything.
    reliable: bool,
    trace: Vec<String>,
    violations: Vec<String>,
}

fn command(request: &RequestId) -> Command {
    Command::MessageSend {
        thread: "t".into(),
        text: request.to_string(),
        attachments: Default::default(),
        delivery: Default::default(),
    }
}

impl Sim {
    fn new(seed: u64) -> Self {
        let mut rng = Rng(seed);
        let count = 1 + rng.below(3);
        let machines = (0..count)
            .map(|index| Machine {
                id: MachineId(format!("sat-{index}")),
                log: LogId(format!("log-{index}")),
                link: None,
                inflight: None,
                receipts: HashMap::new(),
                ran: Vec::new(),
            })
            .collect();
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path()).unwrap();
        Self {
            rng,
            dir,
            core: Some(core),
            machines,
            asked: BTreeMap::new(),
            next_request: 0,
            next_order: 0,
            now: 1_000,
            resent: 0,
            reliable: false,
            trace: Vec::new(),
            violations: Vec::new(),
        }
    }

    fn core(&mut self) -> &mut Core {
        self.core.as_mut().expect("a running commander")
    }

    fn violation(&mut self, message: String) {
        self.violations.push(format!(
            "{message} (after: {})",
            self.trace.last().cloned().unwrap_or_default()
        ));
    }

    fn step(&mut self) {
        let index = self.rng.below(self.machines.len());
        match self.rng.below(100) {
            0..22 => self.queue(index),
            22..26 => self.repeat(),
            26..36 => self.link(index, false),
            36..39 => self.link(index, true),
            39..46 => self.drop_link(index),
            46..66 => self.send(index),
            66..80 => self.answer(index),
            80..90 => {
                let by = 1 + self.rng.below(60) as Millis;
                self.now += by;
                self.trace.push(format!("time passes {by} ms"));
            }
            90..94 => self.sweep(),
            94..97 => self.restart(),
            _ => self.crash_mid_send(index),
        }
    }

    /// A client queues a command for machine `index` while it is offline, as the router does.
    fn queue(&mut self, index: usize) {
        if self.machines[index].link.is_some() {
            return;
        }
        self.next_request += 1;
        let request = RequestId(format!("r{}", self.next_request));
        let ttl = 1 + self.rng.below(600) as Millis;
        let expires_at = self.now + ttl;
        self.trace
            .push(format!("{request} queued for sat {index} until {expires_at}"));
        let (machine, now) = (self.machines[index].id.clone(), self.now);
        match self
            .core()
            .outbox_queue(&request, &machine, &command(&request), expires_at, now)
        {
            Ok(Ok(State::Queued { expires_at: at, .. })) if at == expires_at => {
                self.next_order += 1;
                self.asked.insert(
                    request,
                    Asked {
                        machine: index,
                        expires_at,
                        order: self.next_order,
                        first_sent: None,
                    },
                );
            }
            other => self.violation(format!("{request} was not queued: {other:?}")),
        }
    }

    /// A client sends a request id it already queued again: nothing new is queued.
    fn repeat(&mut self) {
        if self.asked.is_empty() {
            return;
        }
        let pick = self.rng.below(self.asked.len());
        let (request, machine) = {
            let (request, asked) = self.asked.iter().nth(pick).unwrap();
            (request.clone(), asked.machine)
        };
        self.trace.push(format!("{request} sent again"));
        let id = self.machines[machine].id.clone();
        let now = self.now;
        let before = self.core().outbox_state(&request).unwrap();
        let again = self
            .core()
            .outbox_queue(&request, &id, &command(&request), now + 10_000, now);
        match again {
            Ok(Ok(state)) if Some(&state) == before.as_ref() => {}
            other => self.violation(format!("a repeat of {request} changed it: {other:?}")),
        }
    }

    fn registration(&self, index: usize) -> Registration {
        Registration {
            machine: self.machines[index].id.clone(),
            log: self.machines[index].log.clone(),
            os: "sim".into(),
            arch: "sim".into(),
            software: "ftll sim".into(),
            load: Load::default(),
            backend: None,
            labels: Vec::new(),
            fleet: None,
        }
    }

    /// Machine `index` links. With `early`, a link it already has is not noticed gone yet: what
    /// is in flight on it may still be answered.
    fn link(&mut self, index: usize, early: bool) {
        if self.machines[index].link.is_some() && !early {
            return;
        }
        self.trace.push(format!(
            "sat {index} links{}",
            if early { " again early" } else { "" }
        ));
        let registration = self.registration(index);
        let name = self.machines[index].id.to_string();
        match self.core().register(registration, name, 1) {
            Ok(registered) => self.machines[index].link = Some(registered.generation),
            Err(error) => self.violation(format!("sat {index} could not register: {error}")),
        }
    }

    /// Machine `index`'s link drops. What was in flight on it is lost: the satellite may have run
    /// it (if it got it), but its answer never comes.
    fn drop_link(&mut self, index: usize) {
        let Some(generation) = self.machines[index].link.take() else {
            return;
        };
        self.trace.push(format!("sat {index}'s link drops"));
        let (machine, log) = (self.machines[index].id.clone(), self.machines[index].log.clone());
        if let Err(error) = self.core().disconnect(&machine, &log, generation, 1) {
            self.violation(error.to_string());
        }
        if self.machines[index]
            .inflight
            .as_ref()
            .is_some_and(|inflight| inflight.generation == generation)
        {
            self.machines[index].inflight = None;
        }
    }

    /// The delivery task of machine `index` takes the next entry and sends it on its link.
    fn send(&mut self, index: usize) {
        let Some(generation) = self.machines[index].link else {
            return;
        };
        if self.machines[index].inflight.is_some() {
            return;
        }
        let (machine, now) = (self.machines[index].id.clone(), self.now);
        let entry = match self.core().outbox_next(&machine, now) {
            Ok(Some(entry)) => entry,
            Ok(None) => return,
            Err(error) => return self.violation(error.to_string()),
        };
        let received = self.reliable || self.rng.percent(85);
        if entry.sent_before > 0 {
            self.resent += 1;
        }
        self.trace.push(format!(
            "{} sent to sat {index} (try {}){}",
            entry.request,
            entry.sent_before + 1,
            if received { "" } else { ", lost on the way" }
        ));
        if entry.command != command(&entry.request) {
            self.violation(format!("{} went with another command", entry.request));
        }
        let mut wrong = Vec::new();
        match self.asked.get_mut(&entry.request) {
            Some(asked) => {
                if asked.machine != index {
                    wrong.push(format!(
                        "{} went to sat {index}, not sat {}",
                        entry.request, asked.machine
                    ));
                }
                if asked.first_sent.is_none() {
                    asked.first_sent = Some(now);
                    if now >= asked.expires_at {
                        wrong.push(format!("{} was first sent after its time ran out", entry.request));
                    }
                }
            }
            None => wrong.push(format!("{} was never queued", entry.request)),
        }
        for problem in wrong {
            self.violation(problem);
        }
        if received {
            let sat = &mut self.machines[index];
            if !sat.receipts.contains_key(&entry.request) {
                sat.ran.push(entry.request.clone());
                sat.receipts.insert(entry.request.clone(), Reply::Accepted);
            }
        }
        self.machines[index].inflight = Some(Inflight {
            request: entry.request,
            received,
            generation,
        });
    }

    /// The answer to machine `index`'s send in flight arrives, if the satellite got it.
    fn answer(&mut self, index: usize) {
        let Some(inflight) = self.machines[index].inflight.take() else {
            return;
        };
        if !inflight.received {
            // Never got there: no answer comes, and the link it went on is found dead.
            self.trace.push(format!(
                "{} is never answered; its link is dead",
                inflight.request
            ));
            if self.machines[index].link == Some(inflight.generation) {
                self.drop_link(index);
            }
            return;
        }
        self.trace
            .push(format!("sat {index} answers {}", inflight.request));
        let outcome: Result<Reply, RpcError> = Ok(self.machines[index].receipts[&inflight.request].clone());
        let now = self.now;
        if let Err(error) = self.core().outbox_delivered(&inflight.request, &outcome, now) {
            self.violation(error.to_string());
        }
    }

    fn sweep(&mut self) {
        self.trace.push("the outbox is swept".into());
        let now = self.now;
        if let Err(error) = self.core().outbox_expire(now) {
            self.violation(error.to_string());
        }
    }

    /// The commander restarts: every link and every send in flight is gone.
    fn restart(&mut self) {
        self.trace.push("the construct restarts".into());
        self.core = None;
        self.reopen();
    }

    fn reopen(&mut self) {
        match Core::open(self.dir.path()) {
            Ok(core) => self.core = Some(core),
            Err(error) => panic!("the construct does not reopen: {error}"),
        }
        for machine in &mut self.machines {
            machine.link = None;
            machine.inflight = None;
        }
    }

    /// The commander marks machine `index`'s next entry sent and stops before sending it.
    fn crash_mid_send(&mut self, index: usize) {
        if self.machines[index].link.is_none() || self.machines[index].inflight.is_some() {
            return;
        }
        let (machine, now) = (self.machines[index].id.clone(), self.now);
        match self.core().outbox_next(&machine, now) {
            Ok(Some(entry)) => {
                self.trace
                    .push(format!("the construct crashes sending {}", entry.request));
                if let Some(asked) = self.asked.get_mut(&entry.request)
                    && asked.first_sent.is_none()
                {
                    asked.first_sent = Some(now);
                }
                self.core = None;
                self.reopen();
            }
            Ok(None) => {}
            Err(error) => self.violation(error.to_string()),
        }
    }

    /// Every machine back, everything delivered or expired, then the checks.
    fn finish(mut self) -> Report {
        self.now += 1_000;
        self.reliable = true;
        for index in 0..self.machines.len() {
            if self.machines[index].link.is_none() {
                self.link(index, false);
            }
            // Whatever is in flight is answered or lost now.
            self.answer(index);
            if self.machines[index].link.is_none() {
                self.link(index, false);
            }
            let mut rounds = 0;
            loop {
                rounds += 1;
                if rounds > 10_000 {
                    self.violation(format!("sat {index}'s outbox never empties"));
                    break;
                }
                let before = self.machines[index].inflight.is_none();
                self.send(index);
                if before && self.machines[index].inflight.is_none() {
                    break;
                }
                self.answer(index);
            }
        }
        self.sweep();
        self.check();
        let mut hasher = DefaultHasher::new();
        self.trace.hash(&mut hasher);
        for machine in &self.machines {
            machine.ran.hash(&mut hasher);
        }
        let core = self.core.as_ref().unwrap();
        let (mut delivered, mut expired) = (0, 0);
        for request in self.asked.keys() {
            match core.outbox_state(request).unwrap() {
                Some(State::Delivered(_)) => delivered += 1,
                Some(State::Expired { .. }) => expired += 1,
                _ => {}
            }
        }
        Report {
            delivered,
            expired,
            resent: self.resent,
            digest: hasher.finish(),
            violations: self.violations,
            trace: self.trace,
        }
    }

    fn check(&mut self) {
        let mut problems = Vec::new();
        let core = self.core.as_ref().unwrap();
        for (request, asked) in &self.asked {
            let ran = self.machines[asked.machine]
                .ran
                .iter()
                .filter(|r| *r == request)
                .count();
            let elsewhere = self
                .machines
                .iter()
                .enumerate()
                .any(|(i, m)| i != asked.machine && m.ran.contains(request));
            if elsewhere {
                problems.push(format!("{request} ran on another machine"));
            }
            match core.outbox_state(request).unwrap() {
                Some(State::Delivered(_)) if ran == 1 => {}
                Some(State::Delivered(_)) => {
                    problems.push(format!("{request} delivered but ran {ran} times"))
                }
                Some(State::Expired { .. }) if ran == 0 => {
                    if asked.first_sent.is_some() {
                        problems.push(format!("{request} expired after it was sent"));
                    }
                }
                Some(State::Expired { .. }) => {
                    problems.push(format!("{request} expired but ran {ran} times"))
                }
                other => problems.push(format!("{request} ended {other:?}")),
            }
        }
        // In queue order, per machine.
        for (index, machine) in self.machines.iter().enumerate() {
            let orders: Vec<usize> = machine.ran.iter().map(|r| self.asked[r].order).collect();
            if orders.windows(2).any(|w| w[0] > w[1]) {
                problems.push(format!("sat {index} ran its commands out of order: {orders:?}"));
            }
        }
        // One queued and one ending event per command in the commander's log.
        let mut queued: HashMap<RequestId, usize> = HashMap::new();
        let mut ended: HashMap<RequestId, usize> = HashMap::new();
        for record in core.events().unwrap() {
            match record.event {
                Event::Placement(placement::Event::Queued { request, .. }) => {
                    *queued.entry(request).or_default() += 1
                }
                Event::Placement(
                    placement::Event::Delivered { request, .. } | placement::Event::Expired { request, .. },
                ) => *ended.entry(request).or_default() += 1,
                _ => {}
            }
        }
        for request in self.asked.keys() {
            if queued.get(request) != Some(&1) || ended.get(request) != Some(&1) {
                problems.push(format!(
                    "{request} has {:?} queued and {:?} ending events",
                    queued.get(request),
                    ended.get(request)
                ));
            }
        }
        if queued.len() != self.asked.len() {
            problems.push("the log queued something no client asked for".into());
        }
        for problem in problems {
            self.violation(problem);
        }
    }
}

pub fn random(seed: u64) -> Report {
    let mut sim = Sim::new(seed);
    for _ in 0..STEPS {
        sim.step();
    }
    sim.finish()
}

fn env(name: &str) -> Option<u64> {
    std::env::var(name).ok().and_then(|v| v.parse().ok())
}

fn run_seed(seed: u64) -> Result<Report, String> {
    match std::panic::catch_unwind(|| random(seed)) {
        Ok(report) if report.violations.is_empty() => Ok(report),
        Ok(report) if env("FTLL_SIM_SEED") == Some(seed) => Err(format!(
            "{}\nhistory:\n  {}",
            report.violations.join("\n  "),
            report.trace.join("\n  ")
        )),
        Ok(report) => Err(report.violations.join("\n  ")),
        Err(panic) => Err(format!(
            "panicked: {}",
            panic
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| panic.downcast_ref::<&str>().copied())
                .unwrap_or("?")
        )),
    }
}

/// Each seed's digest; the commands delivered, expired and resent in all of them; the failures.
type Run = (BTreeMap<u64, u64>, [u64; 3], Vec<(u64, String)>);

/// Runs seeds `first..first + seeds` on `threads` threads.
fn run_all(first: u64, seeds: u64, threads: u64) -> Run {
    let totals = Mutex::new([0u64; 3]);
    let next = AtomicU64::new(first);
    let digests = Mutex::new(BTreeMap::new());
    let failures = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let seed = next.fetch_add(1, Ordering::Relaxed);
                    if seed >= first + seeds {
                        return;
                    }
                    match run_seed(seed) {
                        Ok(report) => {
                            digests.lock().unwrap().insert(seed, report.digest);
                            let mut totals = totals.lock().unwrap();
                            totals[0] += report.delivered;
                            totals[1] += report.expired;
                            totals[2] += report.resent;
                        }
                        Err(failure) => failures.lock().unwrap().push((seed, failure)),
                    }
                }
            });
        }
    });
    let mut failures = failures.into_inner().unwrap();
    failures.sort_by_key(|(seed, _)| *seed);
    (
        digests.into_inner().unwrap(),
        totals.into_inner().unwrap(),
        failures,
    )
}

#[test]
fn every_queued_command_runs_exactly_once_or_expires_unrun() {
    let started = Instant::now();
    if let Some(seed) = env("FTLL_SIM_SEED") {
        if let Err(failure) = run_seed(seed) {
            panic!("seed {seed}: {failure}");
        }
        return;
    }
    let seeds = env("FTLL_SIM_SEEDS").unwrap_or(ftll_testkit::tier::seeds(2_000));
    let first = env("FTLL_SIM_FIRST").unwrap_or(0);
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get() as u64);
    let threads = env("FTLL_SIM_THREADS").unwrap_or((cores / 3).max(1)).max(1);
    let (digests, [delivered, expired, resent], failures) = run_all(first, seeds, threads);
    println!(
        "outbox simulation: {seeds} seeds from {first} on {threads} threads in {:.1}s, {} failed; \
         {delivered} commands delivered, {expired} expired, {resent} sends resent after a loss",
        started.elapsed().as_secs_f64(),
        failures.len()
    );
    if !failures.is_empty() {
        let shown: Vec<String> = failures
            .iter()
            .take(5)
            .map(|(seed, failure)| format!("seed {seed}: {failure}"))
            .collect();
        panic!(
            "{} of {seeds} seeds failed (rerun one with FTLL_SIM_SEED):\n{}",
            failures.len(),
            shown.join("\n")
        );
    }

    // The same seeds alone, one at a time, give the same histories as they did under load.
    let check = seeds.min(200);
    let (alone, _, _) = run_all(first, check, 1);
    let differing: Vec<u64> = alone
        .iter()
        .filter(|(seed, digest)| digests.get(seed) != Some(digest))
        .map(|(seed, _)| *seed)
        .collect();
    println!(
        "outbox simulation: {check} seeds rerun alone, {} differ from the run under load",
        differing.len()
    );
    assert!(differing.is_empty(), "seeds {differing:?} are not deterministic");
}
