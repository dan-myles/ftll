//! Deterministic simulation of the mirror: satellites appending to their logs, their links to the
//! commander feeding it in random batches, links dropping and coming back (also before the old
//! one is noticed gone), the commander restarting and crashing between a mirror's commit and the
//! relay's, satellites wiped, and clients following threads and the shell through all of it.
//! One seed is one exact history of actions.
//!
//! Invariants: every mirror is a prefix of its satellite's log and, once everything is delivered,
//! equal to it event for event; the commander's log holds each satellite shell event exactly once,
//! in order; snapshots served from the mirrors equal the satellites'; and what a client following
//! a thread or the shell received is exactly the events after its snapshot: no gap, no repeat.
//!
//! `FTLL_SIM_SEEDS` sets how many random seeds run (2,000 by default), `FTLL_SIM_FIRST` the first
//! one, `FTLL_SIM_SEED` a single seed (printing its history), and `FTLL_SIM_THREADS` how many
//! seeds run at once (a third of the machine's cores by default).

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use ftll_commander::{Core, Error, Generation};
use ftll_protocol::machine::{Load, MachineStatus, Registration};
use ftll_protocol::{
    Event, EventRecord, ItemStatus, LogId, MachineId, Project, Run, RunId, RunOutcome, RunStatus, Seq,
    Thread, ThreadId, ThreadStatus, TurnItem, TurnItemBody, TurnItemId,
};
use tokio::sync::broadcast;

/// Actions per random history.
const STEPS: usize = 120;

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

/// A satellite's log, and enough of its state to append only valid events.
struct Origin {
    /// Every id this log made starts with this, so each event in the commander's log can be
    /// traced to the log it came from.
    prefix: String,
    store: ftll_store::Store,
    projects: Vec<String>,
    threads: Vec<GenThread>,
    next: u64,
}

struct GenThread {
    id: ThreadId,
    items: Vec<TurnItemId>,
    next_ordinal: u64,
    running: Option<RunId>,
}

impl Origin {
    fn new(satellite: usize, epoch: u32) -> Self {
        Self {
            prefix: format!("s{satellite}e{epoch}"),
            store: ftll_store::Store::open_in_memory(&[]).unwrap(),
            projects: Vec::new(),
            threads: Vec::new(),
            next: 0,
        }
    }

    fn id(&mut self, kind: &str) -> String {
        self.next += 1;
        format!("{}-{kind}{}", self.prefix, self.next)
    }

    /// Appends one to four events in one transaction, as the satellite commits a batch.
    fn grow(&mut self, rng: &mut Rng) {
        let count = 1 + rng.below(4);
        let mut events = Vec::new();
        for _ in 0..count {
            if let Some(event) = self.event(rng) {
                events.push(event);
            }
        }
        if !events.is_empty() {
            self.store.append_events(events).unwrap();
        }
    }

    fn event(&mut self, rng: &mut Rng) -> Option<Event> {
        if self.projects.is_empty() || rng.percent(6) {
            let id = self.id("p");
            self.projects.push(id.clone());
            return Some(Event::ProjectAdded {
                project: Project {
                    id: id.as_str().into(),
                    name: id.clone(),
                    path: format!("/{id}"),
                    created_at: 1,
                    sidebar: Default::default(),
                    checkouts: Vec::new(),
                    trust: Default::default(),
                    git: None,
                    remote: None,
                    repo: None,
                },
            });
        }
        if self.threads.is_empty() || rng.percent(10) {
            let id = ThreadId(self.id("t"));
            let project = self.projects[rng.below(self.projects.len())].clone();
            self.threads.push(GenThread {
                id: id.clone(),
                items: Vec::new(),
                next_ordinal: 0,
                running: None,
            });
            return Some(Event::ThreadCreated {
                thread: Thread {
                    group: None,
                    id,
                    project: project.as_str().into(),
                    title: "New thread".into(),
                    backend: "scripted".into(),
                    model: None,
                    variant: None,
                    status: ThreadStatus::Idle,
                    created_at: 1,
                    updated_at: 1,
                    sidebar: Default::default(),
                    workspace: Default::default(),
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
                },
            });
        }
        let pick = rng.below(self.threads.len());
        let roll = rng.below(100);
        let fresh_item = self.id("i");
        let fresh_run = self.id("r");
        let thread = &mut self.threads[pick];
        let item = |id: TurnItemId, ordinal, run: Option<RunId>, text: &str| TurnItem {
            id,
            thread: thread_id(&thread.id),
            run,
            ordinal,
            status: ItemStatus::Running,
            body: TurnItemBody::AssistantMessage {
                text: text.into(),
                streaming: true,
            },
            parent: None,
            started_at: None,
            ended_at: None,
        };
        fn thread_id(id: &ThreadId) -> ThreadId {
            id.clone()
        }
        match roll {
            0..15 if thread.running.is_none() => {
                let run = RunId(fresh_run);
                thread.running = Some(run.clone());
                Some(Event::RunStarted {
                    run: Run {
                        login: None,
                        id: run,
                        thread: thread.id.clone(),
                        status: RunStatus::Running,
                        started_at: 1,
                        ended_at: None,
                    },
                })
            }
            0..30 => {
                let id = TurnItemId(fresh_item);
                let ordinal = thread.next_ordinal;
                thread.next_ordinal += 1;
                thread.items.push(id.clone());
                Some(Event::ItemUpserted {
                    item: item(id, ordinal, thread.running.clone(), "a"),
                })
            }
            30..60 if !thread.items.is_empty() => {
                let at = rng.below(thread.items.len());
                Some(Event::ItemTextAppended {
                    thread: thread.id.clone(),
                    item: thread.items[at].clone(),
                    text: format!("{roll} "),
                })
            }
            60..65 if !thread.items.is_empty() => {
                // A whole upsert of an existing item, which resets its streamed text.
                let at = rng.below(thread.items.len());
                let id = thread.items[at].clone();
                Some(Event::ItemUpserted {
                    item: item(id, at as u64, None, "whole"),
                })
            }
            65..80 if thread.running.is_some() => {
                let run = thread.running.take().unwrap();
                Some(Event::RunFinished {
                    thread: thread.id.clone(),
                    run,
                    outcome: RunOutcome::Completed,
                })
            }
            80..88 => Some(Event::ThreadRenamed {
                thread: thread.id.clone(),
                title: format!("title {roll}"),
            }),
            88..95 => Some(Event::ThreadUnreadSet {
                thread: thread.id.clone(),
                unread: roll.is_multiple_of(2),
            }),
            95..100 => {
                let gone = self.threads.remove(pick);
                Some(Event::ThreadDeleted { thread: gone.id })
            }
            _ => None,
        }
    }

    fn log(&self) -> LogId {
        self.store.log().clone()
    }

    fn all(&self) -> Vec<EventRecord> {
        self.store.log_after(Seq(0), usize::MAX).unwrap()
    }
}

/// The log an event came from, by the prefix of the ids it names.
fn origin_of(event: &Event) -> &str {
    let id = match event {
        Event::ProjectAdded { project } | Event::ProjectUpdated { project } => project.id.as_str(),
        other => other.thread().map(ThreadId::as_str).unwrap_or_default(),
    };
    id.split('-').next().unwrap_or_default()
}

/// A satellite link as the commander sees it: its generation and how far its feed has sent.
#[derive(Clone)]
struct Link {
    generation: Generation,
    log: LogId,
    sent: Seq,
}

struct Satellite {
    machine: MachineId,
    origin: Origin,
    /// Logs this satellite had before being wiped.
    wiped: Vec<Origin>,
    epoch: u32,
    link: Option<Link>,
    /// An older link not yet noticed gone, still holding what it received.
    stale: Option<Link>,
}

/// A client following one thread, or the shell when `thread` is `None`.
struct Follower {
    thread: Option<ThreadId>,
    /// The mirror a thread follower reads.
    log: Option<LogId>,
    live: Option<broadcast::Receiver<EventRecord>>,
    snapshot: Seq,
    cursor: Seq,
    received: Vec<EventRecord>,
    /// Gone: the thread was deleted before the follower started.
    gone: bool,
}

pub struct Report {
    pub violations: Vec<String>,
    pub trace: Vec<String>,
}

struct Sim {
    rng: Rng,
    dir: tempfile::TempDir,
    core: Option<Core>,
    satellites: Vec<Satellite>,
    followers: Vec<Follower>,
    trace: Vec<String>,
    violations: Vec<String>,
}

impl Sim {
    fn new(seed: u64) -> Self {
        let mut rng = Rng(seed);
        let count = 1 + rng.below(3);
        let satellites = (0..count)
            .map(|index| Satellite {
                machine: MachineId(format!("sat-{index}")),
                origin: Origin::new(index, 0),
                wiped: Vec::new(),
                epoch: 0,
                link: None,
                stale: None,
            })
            .collect();
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path()).unwrap();
        Self {
            rng,
            dir,
            core: Some(core),
            satellites,
            followers: Vec::new(),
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
        let index = self.rng.below(self.satellites.len());
        let roll = self.rng.below(100);
        match roll {
            0..30 => {
                self.trace.push(format!("sat {index} appends"));
                let sat = &mut self.satellites[index];
                sat.origin.grow(&mut self.rng);
            }
            30..60 => self.deliver(index),
            60..64 => self.deliver_stale(index),
            64..70 => self.drop_link(index),
            70..80 => self.relink(index, false),
            80..83 => self.relink(index, true),
            83..86 => self.restart(),
            86..88 => self.crash(index),
            88..89 => self.wipe(index),
            89..95 => self.follow(),
            _ => self.poll(),
        }
        if !matches!(roll, 89..95) {
            self.poll();
        }
    }

    fn registration(sat: &Satellite) -> Registration {
        Registration {
            machine: sat.machine.clone(),
            log: sat.origin.log(),
            os: "sim".into(),
            arch: "sim".into(),
            software: "ftll sim".into(),
            load: Load::default(),
            backend: None,
            labels: Vec::new(),
            fleet: None,
        }
    }

    /// Sends the next batch on `index`'s link, sometimes starting a little before what was sent
    /// (a repeat the mirror must skip).
    fn deliver(&mut self, index: usize) {
        let Some(link) = self.satellites[index].link.clone() else {
            return;
        };
        let size = 1 + self.rng.below(12);
        let back = if self.rng.percent(10) {
            self.rng.below(3) as u64
        } else {
            0
        };
        let from = Seq(link.sent.0.saturating_sub(back));
        let records = self.satellites[index].origin.store.log_after(from, size).unwrap();
        let Some(last) = records.last().map(|record| record.seq) else {
            return;
        };
        self.trace
            .push(format!("sat {index} delivers {}..={}", from.0 + 1, last.0));
        match self.core().ingest(&link.log, link.generation, records) {
            Ok(_) => {
                let sent = last.max(link.sent);
                self.satellites[index].link.as_mut().unwrap().sent = sent;
            }
            Err(error) => self.violation(format!("sat {index}'s current link failed to deliver: {error}")),
        }
    }

    fn deliver_stale(&mut self, index: usize) {
        let Some(link) = self.satellites[index].stale.clone() else {
            return;
        };
        let records = self.satellites[index]
            .origin
            .store
            .log_after(link.sent, 5)
            .unwrap();
        self.trace
            .push(format!("sat {index}'s old link delivers {}", records.len()));
        match self.core().ingest(&link.log, link.generation, records) {
            Err(Error::Superseded) => {}
            Ok(_) => self.violation(format!("sat {index}'s superseded link wrote to the mirror")),
            Err(error) => self.violation(format!("sat {index}'s old link: {error}")),
        }
    }

    fn drop_link(&mut self, index: usize) {
        let machine = self.satellites[index].machine.clone();
        if let Some(stale) = self.satellites[index].stale.take() {
            self.trace.push(format!("sat {index}'s old link ends"));
            match self.core().disconnect(&machine, &stale.log, stale.generation, 1) {
                Ok(false) => {}
                Ok(true) => self.violation(format!("sat {index}'s old link took it offline")),
                Err(error) => self.violation(error.to_string()),
            }
            return;
        }
        let Some(link) = self.satellites[index].link.take() else {
            return;
        };
        self.trace.push(format!("sat {index}'s link drops"));
        match self.core().disconnect(&machine, &link.log, link.generation, 1) {
            Ok(true) => {}
            Ok(false) => self.violation(format!("sat {index}'s current link did not take it offline")),
            Err(error) => self.violation(error.to_string()),
        }
        let status = self.status(index);
        if status != Some(MachineStatus::Offline) {
            self.violation(format!("sat {index} is {status:?} after its link dropped"));
        }
    }

    fn status(&mut self, index: usize) -> Option<MachineStatus> {
        let machine = self.satellites[index].machine.clone();
        self.core()
            .machines()
            .into_iter()
            .find(|known| known.id == machine)
            .map(|known| known.status)
    }

    /// Registers a new link. With `early`, the old one is still around, not yet noticed gone.
    fn relink(&mut self, index: usize, early: bool) {
        if self.satellites[index].link.is_some() && !early {
            return;
        }
        self.trace.push(format!(
            "sat {index} links{}",
            if early { " again early" } else { "" }
        ));
        let registration = Self::registration(&self.satellites[index]);
        let log = registration.log.clone();
        let name = self.satellites[index].machine.to_string();
        match self.core().register(registration, name, 1) {
            Ok(registered) => {
                let last = self.satellites[index].origin.store.last_seq().unwrap();
                if registered.cursor > last {
                    self.violation(format!(
                        "sat {index}'s feed resumes at {}, past its log's end {}",
                        registered.cursor.0, last.0
                    ));
                }
                let sat = &mut self.satellites[index];
                let old = sat.link.replace(Link {
                    generation: registered.generation,
                    log,
                    sent: registered.cursor,
                });
                if old.is_some() {
                    sat.stale = old;
                }
            }
            Err(error) => self.violation(format!("sat {index} could not register: {error}")),
        }
        if self.status(index) != Some(MachineStatus::Online) {
            self.violation(format!("sat {index} is not online after registering"));
        }
    }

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
        for sat in &mut self.satellites {
            sat.link = None;
            sat.stale = None;
        }
        if self
            .core()
            .machines()
            .iter()
            .any(|m| m.status == MachineStatus::Online)
        {
            self.violation("a machine is online after a restart".into());
        }
        // Followers resume from their cursors on the new commander.
        for at in 0..self.followers.len() {
            self.followers[at].live = None;
        }
        self.check_prefixes(false);
    }

    fn crash(&mut self, index: usize) {
        let Some(link) = self.satellites[index].link.clone() else {
            return;
        };
        let records = self.satellites[index]
            .origin
            .store
            .log_after(link.sent, 8)
            .unwrap();
        if records.is_empty() {
            return;
        }
        self.trace.push(format!(
            "the construct crashes mirroring {} of sat {index}'s events",
            records.len()
        ));
        self.core().crash_after_next_mirror();
        match self.core().ingest(&link.log, link.generation, records) {
            Err(Error::Crashed) => {}
            other => self.violation(format!("the crash seam did not fire: {:?}", other.map(|_| ()))),
        }
        self.core = None;
        self.reopen();
    }

    fn wipe(&mut self, index: usize) {
        self.trace.push(format!("sat {index} is wiped"));
        // Its process restarts: every link it had ends.
        self.drop_link(index);
        self.drop_link(index);
        let sat = &mut self.satellites[index];
        sat.epoch += 1;
        let fresh = Origin::new(index, sat.epoch);
        let old = std::mem::replace(&mut sat.origin, fresh);
        sat.wiped.push(old);
    }

    /// A new client follows a thread (or the shell) from scratch.
    fn follow(&mut self) {
        let shell = self.rng.percent(25);
        let thread = if shell {
            None
        } else {
            let index = self.rng.below(self.satellites.len());
            let threads = &self.satellites[index].origin.threads;
            if threads.is_empty() {
                return;
            }
            Some(threads[self.rng.below(threads.len())].id.clone())
        };
        self.trace.push(match &thread {
            Some(thread) => format!("a client follows {thread}"),
            None => "a client follows the shell".into(),
        });
        let mut follower = Follower {
            thread,
            log: None,
            live: None,
            snapshot: Seq(0),
            cursor: Seq(0),
            received: Vec::new(),
            gone: false,
        };
        self.start(&mut follower, None);
        self.followers.push(follower);
    }

    /// (Re)subscribes `follower`, resuming after `after` when given.
    fn start(&mut self, follower: &mut Follower, after: Option<Seq>) {
        let core = self.core.as_ref().unwrap();
        match &follower.thread {
            None => {
                let (live, start, cursor) = core.shell_start(after).unwrap();
                match start {
                    ftll_commander::core::ShellStart::Snapshot(snapshot) => {
                        follower.snapshot = snapshot.seq;
                        follower.received.clear();
                    }
                    ftll_commander::core::ShellStart::Events(records) => follower.received.extend(records),
                }
                follower.cursor = cursor;
                follower.live = Some(live);
            }
            Some(thread) => match core.thread_start(thread, after, None).unwrap() {
                None => follower.gone = true,
                Some(feed) => {
                    match feed.start {
                        ftll_commander::core::ThreadStart::Raw(raw) => {
                            let snapshot = raw.fold().unwrap();
                            follower.snapshot = snapshot.seq;
                            follower.received.clear();
                        }
                        ftll_commander::core::ThreadStart::Events(records) => {
                            follower.received.extend(records)
                        }
                    }
                    follower.log = Some(feed.log);
                    follower.cursor = feed.cursor.max(follower.cursor);
                    follower.live = Some(feed.live);
                }
            },
        }
    }

    /// Every follower takes what its live feed has, catching up from the store when it lagged,
    /// and resubscribes from its cursor after a restart.
    fn poll(&mut self) {
        let mut followers = std::mem::take(&mut self.followers);
        for follower in &mut followers {
            if follower.gone {
                continue;
            }
            if follower.live.is_none() {
                let after = follower.cursor;
                self.start(follower, Some(after));
                if follower.gone {
                    continue;
                }
            }
            loop {
                let next = follower.live.as_mut().unwrap().try_recv();
                let records = match next {
                    Ok(record) => vec![record],
                    Err(broadcast::error::TryRecvError::Empty) => break,
                    Err(broadcast::error::TryRecvError::Lagged(_)) => {
                        let core = self.core.as_ref().unwrap();
                        match (&follower.thread, &follower.log) {
                            (Some(thread), Some(log)) => {
                                core.thread_after(log, thread, follower.cursor).unwrap()
                            }
                            _ => core.shell_after(follower.cursor).unwrap(),
                        }
                    }
                    Err(broadcast::error::TryRecvError::Closed) => {
                        follower.live = None;
                        break;
                    }
                };
                for record in records {
                    if record.seq <= follower.cursor {
                        continue;
                    }
                    follower.cursor = record.seq;
                    let wanted = match &follower.thread {
                        Some(thread) => record.event.thread() == Some(thread),
                        None => record.event.in_shell(),
                    };
                    if wanted {
                        follower.received.push(record);
                    }
                }
            }
        }
        self.followers = followers;
    }

    /// Mirrors are prefixes of their logs, and the commander's relayed events of their shell
    /// events.
    fn check_prefixes(&mut self, caught_up: bool) -> Seq {
        let events = self.core.as_ref().unwrap().events().unwrap();
        let mut relayed: BTreeMap<&str, Vec<(i64, &Event)>> = BTreeMap::new();
        for record in &events {
            if !record.event.is_commander_event() {
                relayed
                    .entry(origin_of(&record.event))
                    .or_default()
                    .push((record.at, &record.event));
            }
        }
        let mut problems = Vec::new();
        for sat in &self.satellites {
            for origin in sat.wiped.iter().chain([&sat.origin]) {
                let all = origin.all();
                let mirror = self
                    .core
                    .as_ref()
                    .unwrap()
                    .mirror_events(&origin.log())
                    .unwrap_or_default();
                if all.get(..mirror.len()) != Some(&mirror[..]) {
                    problems.push(format!(
                        "the mirror of {} is not a prefix of its log",
                        origin.prefix
                    ));
                }
                if caught_up && origin.prefix == sat.origin.prefix && mirror.len() != all.len() {
                    problems.push(format!("the mirror of {} is not its log", origin.prefix));
                }
                let shell: Vec<_> = mirror
                    .iter()
                    .filter(|record| record.event.in_shell())
                    .map(|record| (record.at, &record.event))
                    .collect();
                let got = relayed
                    .get(origin.prefix.as_str())
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                if got != shell {
                    problems.push(format!(
                        "the construct relayed {} shell events of {}, its mirror has {}",
                        got.len(),
                        origin.prefix,
                        shell.len()
                    ));
                }
            }
        }
        for problem in problems {
            self.violation(problem);
        }
        events.last().map(|r| r.seq).unwrap_or_default()
    }

    /// Links every satellite, delivers everything, and checks the end state.
    fn finish(mut self) -> Report {
        for index in 0..self.satellites.len() {
            if self.satellites[index].link.is_none() {
                self.relink(index, false);
            }
            loop {
                let link = self.satellites[index].link.clone().unwrap();
                let records = self.satellites[index]
                    .origin
                    .store
                    .log_after(link.sent, 64)
                    .unwrap();
                let Some(last) = records.last().map(|record| record.seq) else {
                    break;
                };
                if let Err(error) = self.core().ingest(&link.log, link.generation, records) {
                    self.violation(format!("final delivery: {error}"));
                    break;
                }
                self.satellites[index].link.as_mut().unwrap().sent = last;
            }
        }
        self.poll();
        let last = self.check_prefixes(true);
        let core = self.core.as_ref().unwrap();
        let mut problems = Vec::new();
        for sat in &self.satellites {
            let origin = &sat.origin;
            for thread in origin.store.threads().unwrap() {
                let want = origin.store.thread_snapshot(&thread.id).unwrap();
                let got = match core
                    .thread_start(&thread.id, None, None)
                    .unwrap()
                    .map(|feed| feed.start)
                {
                    Some(ftll_commander::core::ThreadStart::Raw(raw)) => Some(raw.fold().unwrap()),
                    _ => None,
                };
                if got != want {
                    problems.push(format!("the construct's snapshot of {} differs", thread.id));
                }
            }
        }
        // The shell snapshot is every live log's projects and threads.
        let snapshot = core.shell_snapshot().unwrap();
        let mut want_threads: Vec<Thread> = Vec::new();
        let mut want_projects: Vec<Project> = Vec::new();
        for sat in &self.satellites {
            for origin in sat.wiped.iter().chain([&sat.origin]) {
                let mirror = core.mirror_store(&origin.log());
                if let Some(mirror) = mirror {
                    // As a client sees them: naming the machine.
                    want_threads.extend(mirror.threads().unwrap().into_iter().map(|mut thread| {
                        thread.machine = Some(sat.machine.clone());
                        thread
                    }));
                    want_projects.extend(mirror.projects().unwrap());
                }
            }
            // The live log's projection is the satellite's own.
            let own = sat.origin.store.shell_snapshot().unwrap();
            let mirrored = core
                .mirror_store(&sat.origin.log())
                .unwrap()
                .shell_snapshot()
                .unwrap();
            if (own.projects, own.threads) != (mirrored.projects, mirrored.threads) {
                problems.push(format!(
                    "the mirror of {} projects differently",
                    sat.origin.prefix
                ));
            }
        }
        let by_id = |mut threads: Vec<Thread>| {
            threads.sort_by(|a, b| a.id.cmp(&b.id));
            threads
        };
        if by_id(snapshot.threads) != by_id(want_threads) {
            problems.push("the shell snapshot's threads are not the mirrors'".into());
        }
        if snapshot.projects.len() != want_projects.len() {
            problems.push("the shell snapshot's projects are not the mirrors'".into());
        }
        if snapshot.seq != last {
            problems.push("the shell snapshot is not at the log's end".into());
        }
        // Followers got exactly what followed their snapshot.
        for follower in &self.followers {
            if follower.gone {
                continue;
            }
            let want = match (&follower.thread, &follower.log) {
                (Some(thread), Some(log)) => core.thread_after(log, thread, follower.snapshot).unwrap(),
                _ => core.shell_after(follower.snapshot).unwrap(),
            };
            if follower.received != want {
                problems.push(format!(
                    "a client following {:?} got {} events, not the {} after its snapshot",
                    follower.thread,
                    follower.received.len(),
                    want.len()
                ));
            }
        }
        for problem in problems {
            self.violation(problem);
        }
        Report {
            violations: self.violations,
            trace: self.trace,
        }
    }
}

pub fn random(seed: u64) -> Report {
    let mut sim = Sim::new(seed);
    for step in 0..STEPS {
        sim.step();
        if step % 40 == 39 {
            sim.check_prefixes(false);
        }
    }
    sim.finish()
}

fn env(name: &str) -> Option<u64> {
    std::env::var(name).ok().and_then(|v| v.parse().ok())
}

fn run_seed(seed: u64) -> Result<(), String> {
    match std::panic::catch_unwind(|| random(seed)) {
        Ok(report) if report.violations.is_empty() => Ok(()),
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

#[test]
fn random_histories_keep_every_mirror_equal_to_its_log() {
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
                    if let Err(failure) = run_seed(seed) {
                        failures.lock().unwrap().push((seed, failure));
                    }
                }
            });
        }
    });
    let mut failures = failures.into_inner().unwrap();
    failures.sort_by_key(|(seed, _)| *seed);
    println!(
        "mirror simulation: {seeds} seeds from {first} on {threads} threads in {:.1}s, {} failed",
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
}
