//! Deterministic simulation of the scheduler (`docs/COMMANDER.md` §3.6), driving the commander's
//! core directly with a clock of its own, as the driver does: plan, carry out each job against a
//! stand-in satellite that keeps receipts by request id (as a real one does), record the outcome.
//!
//! The named test is H6's injected-clock evidence: a fixed time in another zone fires at the right
//! instant across a daylight-saving change, and a schedule missed while the commander was down
//! fires once when it is back. The seeded one restarts the commander at random (also between a
//! step's send and its record), loses replies on the way back, and jumps the clock far ahead.
//! Invariants, once everything settles: every fire started exactly one thread and briefed it
//! exactly once, no plan claimed a schedule twice, and every fire ended done.
//!
//! `FTLL_SIM_SEEDS` seeds (100 by default) from `FTLL_SIM_FIRST`, or one `FTLL_SIM_SEED`.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use ftll_commander::scheduler::{self, Job, Sealed, fire};
use ftll_commander::{Core, Error, Generation};
use ftll_protocol::automation::{self as auto, Action, Draft, Schedule, Template, Trigger};
use ftll_protocol::machine::{Load, Registration};
use ftll_protocol::{
    Command, Event, MachineId, Millis, Project, Reply, RequestId, RpcError, RunId, Seq, Thread, ThreadId,
    ThreadStatus, TurnItemId,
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

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    fn percent(&mut self, p: u64) -> bool {
        self.below(100) < p
    }
}

fn utc(text: &str) -> Millis {
    // RFC 3339, UTC: parsed by hand to keep jiff out of this crate's tests.
    let (date, time) = text.trim_end_matches('Z').split_once('T').unwrap();
    let d: Vec<i64> = date.split('-').map(|p| p.parse().unwrap()).collect();
    let t: Vec<i64> = time.split(':').map(|p| p.parse().unwrap()).collect();
    // Days from 1970-01-01 (Howard Hinnant's civil-from-days, inverted).
    let (y, m) = if d[1] <= 2 {
        (d[0] - 1, d[1] + 9)
    } else {
        (d[0], d[1] - 3)
    };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + d[2] - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    ((days * 24 + t[0]) * 60 + t[1]) * 60_000 + t[2] * 1000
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

/// The commander, one satellite's log and that satellite's receipts.
struct World {
    dir: tempfile::TempDir,
    core: Option<Core>,
    machine: MachineId,
    origin: ftll_store::Store,
    generation: Generation,
    now: Millis,
    next: u64,
    receipts: HashMap<RequestId, Result<Reply, RpcError>>,
    /// Every thread the satellite made, by the request id that made it.
    created: BTreeMap<RequestId, ThreadId>,
    /// Every message the satellite took: its request id, thread and text.
    sent: Vec<(RequestId, ThreadId, String)>,
    trace: Vec<String>,
}

impl World {
    fn new(now: Millis) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path()).unwrap();
        let origin = ftll_store::Store::open_in_memory(&[]).unwrap();
        let mut world = Self {
            dir,
            core: Some(core),
            machine: "sat-1".into(),
            origin,
            generation: Generation(0),
            now,
            next: 0,
            receipts: HashMap::new(),
            created: BTreeMap::new(),
            sent: Vec::new(),
            trace: Vec::new(),
        };
        world.register();
        world
            .origin
            .append_events(vec![Event::ProjectAdded {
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
            }])
            .unwrap();
        world.deliver();
        world
    }

    fn core(&mut self) -> &mut Core {
        let now = self.now;
        let core = self.core.as_mut().expect("a running commander");
        core.set_clock(Some(now));
        core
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

    fn deliver(&mut self) {
        let log = self.origin.log().clone();
        let cursor = self.core().mirror_cursor(&log).unwrap_or(Seq(0));
        let records = self.origin.log_after(cursor, usize::MAX).unwrap();
        if records.is_empty() {
            return;
        }
        let generation = self.generation;
        match self.core().ingest(&log, generation, records) {
            Ok(_) | Err(Error::Crashed) => {}
            Err(error) => panic!("ingest failed: {error}"),
        }
    }

    fn restart(&mut self) {
        self.trace.push(format!("restart at {}", self.now));
        self.core = None;
        self.core = Some(Core::open(self.dir.path()).unwrap());
        self.register();
    }

    fn create(&mut self, request: &str, draft: Draft) -> auto::AutomationId {
        let now = self.now;
        let command = auto::Command::Create {
            project: PROJECT.into(),
            draft,
        };
        let applied =
            scheduler::apply(self.core(), &request.into(), command, Sealed::default(), now).unwrap();
        match applied.reply {
            Reply::Automation(auto::Reply::Created { automation, .. }) => automation,
            other => panic!("{other:?}"),
        }
    }

    /// The stand-in satellite runs one command, once per request id.
    fn satellite(&mut self, request: RequestId, command: Command) -> Result<Reply, RpcError> {
        if let Some(first) = self.receipts.get(&request) {
            return first.clone();
        }
        let reply = match command {
            Command::Placement(ftll_protocol::placement::Command::ThreadCreate { title, .. }) => {
                self.next += 1;
                let id = ThreadId(format!("t{}", self.next));
                self.origin
                    .append_events(vec![Event::ThreadCreated {
                        thread: thread(&id, title.as_deref().unwrap_or_default()),
                    }])
                    .unwrap();
                self.created.insert(request.clone(), id.clone());
                Ok(Reply::Thread {
                    thread: thread(&id, title.as_deref().unwrap_or_default()),
                })
            }
            Command::MessageSend { thread, text, .. } => {
                self.next += 1;
                self.sent.push((request.clone(), thread, text));
                Ok(Reply::MessageSent {
                    run: RunId(format!("r{}", self.next)),
                    item: TurnItemId(format!("i{}", self.next)),
                })
            }
            other => panic!("the scheduler sent {other:?}"),
        };
        self.receipts.insert(request, reply.clone());
        reply
    }

    /// One pass of the driver: plan, then each job sent and recorded. Returns the plan's new
    /// fires, by automation.
    fn pass(&mut self, rng: Option<&mut Rng>) -> BTreeMap<String, usize> {
        let before: BTreeSet<String> = self.fires().into_iter().map(|f| f.0).collect();
        let now = self.now;
        let plan = fire::plan(self.core(), now).unwrap();
        let mut claimed = BTreeMap::new();
        for (key, ..) in self.fires() {
            if !before.contains(&key) {
                *claimed
                    .entry(key.split('/').next().unwrap().to_owned())
                    .or_insert(0) += 1;
            }
        }
        let mut rng = rng;
        for job in plan.jobs {
            let (request, command, _) = job.command();
            let outcome = self.satellite(request, command);
            self.deliver();
            if let Some(rng) = rng.as_deref_mut() {
                if rng.percent(10) {
                    self.trace.push(format!("lost the reply to {}", job.key()));
                    continue;
                }
                if rng.percent(5) {
                    // Died between the satellite doing it and the record.
                    self.restart();
                    continue;
                }
            }
            self.record(&job, outcome);
        }
        claimed
    }

    fn record(&mut self, job: &Job, outcome: Result<Reply, RpcError>) {
        let now = self.now;
        fire::record(self.core(), job, outcome, true, now).unwrap();
    }

    fn fires(&mut self) -> Vec<(String, String, Option<String>, Millis)> {
        fire::audit(self.core.as_ref().unwrap()).unwrap()
    }

    /// Passes with no faults until nothing is left to do.
    fn settle(&mut self) {
        for _ in 0..10 {
            self.pass(None);
        }
    }
}

fn start(name: &str, schedule: Schedule) -> Draft {
    Draft {
        name: name.into(),
        trigger: Trigger::Schedule { schedule },
        action: Action::StartThread {
            template: Template {
                brief: format!("{name}: say pong"),
                ..Template::default()
            },
        },
    }
}

#[test]
fn streaming_checkpoints_the_feed_and_recovers_an_unread_finish_once() {
    use ftll_protocol::{Run, RunOutcome, RunStatus, Usage};
    use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let mut world = World::new(1_000);
    world.create(
        "on-finish",
        Draft {
            name: "Follow up".into(),
            trigger: Trigger::ThreadFinished {
                ending: auto::Ending::Completed,
                thread: None,
            },
            action: Action::StartThread {
                template: Template {
                    brief: "Review the work".into(),
                    ..Template::default()
                },
            },
        },
    );
    let id: ThreadId = "work".into();
    world
        .origin
        .append_events(vec![
            Event::ThreadCreated {
                thread: thread(&id, "Work"),
            },
            Event::RunStarted {
                run: Run {
                    login: None,
                    id: "run".into(),
                    thread: id.clone(),
                    status: RunStatus::Running,
                    started_at: 1,
                    ended_at: None,
                },
            },
        ])
        .unwrap();
    world.deliver();
    // A read of events.shell identifies a feed scan. Appending to the mirror still reads
    // the sequence number to verify that the log advances.
    let log = world.origin.log().clone();
    let scans = Arc::new(AtomicUsize::new(0));
    let count = scans.clone();
    let mirror = world.core().mirror_store(&log).unwrap();
    mirror.conn().authorizer(Some(move |ctx: AuthContext<'_>| {
        if matches!(
            ctx.action,
            AuthAction::Read {
                table_name: "events",
                column_name: "shell"
            }
        ) {
            count.fetch_add(1, Ordering::Relaxed);
        }
        Authorization::Allow
    }));
    // This connection sees only commits to the commander database.
    let db = rusqlite::Connection::open(world.dir.path().join(ftll_commander::core::DATABASE)).unwrap();
    let version = || {
        db.query_row("PRAGMA data_version", [], |row| row.get::<_, i64>(0))
            .unwrap()
    };
    let detail = |n| Event::ThreadUsage {
        thread: id.clone(),
        usage: Usage {
            context_tokens: n,
            context_window: None,
        },
    };
    let mut last = version();
    let mut writes = 0;
    for n in 1..=1_025 {
        world.origin.append_events(vec![detail(n)]).unwrap();
        world.deliver();
        let next = version();
        writes += usize::from(next != last);
        last = next;
    }
    assert_eq!(
        (writes, scans.load(Ordering::Relaxed)),
        (2, 0),
        "one checkpoint per 512 records and no shell scans"
    );

    // Recovery relays the finish. The next batch contains only transcript detail, but must
    // still retry the unfinished automation feed before the scheduler's next plan.
    world
        .origin
        .append_events(vec![Event::RunFinished {
            thread: id.clone(),
            run: "run".into(),
            outcome: RunOutcome::Completed,
        }])
        .unwrap();
    world.core().crash_after_next_mirror();
    world.deliver();
    world.restart();
    assert!(world.fires().is_empty());
    world.origin.append_events(vec![detail(1_026)]).unwrap();
    world.deliver();
    assert_eq!(world.fires().len(), 1);
    world.restart();
    world.settle();
    assert_eq!(world.sent.len(), 1);
}

/// H6 evidence, with an injected clock: 09:00 every day in New York fires at 14:00 UTC before
/// clocks go forward (Sunday 8 March 2026) and at 13:00 UTC after; with the commander down from
/// before Monday's 09:00 to after Wednesday's, it fires once when it is back, for Monday's slot,
/// says it was missed, and goes on from Thursday.
#[test]
fn a_fixed_time_in_another_zone_fires_on_time_across_dst_and_once_after_a_restart() {
    let mut world = World::new(utc("2026-03-06T20:00:00Z"));
    let id = world.create(
        "create-standup",
        start(
            "Standup",
            Schedule::FixedTime {
                time: "09:00".into(),
                weekdays: vec![],
                timezone: "America/New_York".into(),
            },
        ),
    );
    let at = |world: &mut World, when: &str| {
        world.now = utc(when);
        world.pass(None)
    };
    assert!(at(&mut world, "2026-03-07T13:59:59Z").is_empty());
    assert_eq!(at(&mut world, "2026-03-07T14:00:00Z").get(id.as_str()), Some(&1));
    assert!(at(&mut world, "2026-03-08T12:59:59Z").is_empty());
    assert_eq!(at(&mut world, "2026-03-08T13:00:00Z").get(id.as_str()), Some(&1));
    world.settle();
    let slots: Vec<String> = world.fires().into_iter().map(|f| f.0).collect();
    assert_eq!(
        slots,
        [
            format!("{id}/at/{}", utc("2026-03-07T14:00:00Z")),
            format!("{id}/at/{}", utc("2026-03-08T13:00:00Z")),
        ]
    );
    assert!(
        world.fires().iter().all(|f| f.1 == "done" && f.2.is_some()),
        "{:?}",
        world.fires()
    );

    // Down from Sunday evening to Wednesday noon: three slots missed, one fire.
    world.now = utc("2026-03-08T20:00:00Z");
    world.restart();
    world.now = utc("2026-03-11T16:00:00Z");
    world.restart();
    let claimed = world.pass(None);
    assert_eq!(claimed.get(id.as_str()), Some(&1), "{claimed:?}");
    assert!(world.pass(None).is_empty(), "no burst");
    world.settle();
    let automations = scheduler::snapshot(world.core(), None).unwrap();
    let standup = automations.get(&id).unwrap();
    let last = standup.last().unwrap();
    assert_eq!(last.key, format!("{id}/at/{}", utc("2026-03-09T13:00:00Z")));
    assert!(last.reason.contains("missed"), "{}", last.reason);
    assert_eq!(standup.next_at, Some(utc("2026-03-12T13:00:00Z")));
    assert_eq!(standup.words, "Every day at 09:00, America/New_York");
    // Three fires, three threads, each briefed once.
    assert_eq!(world.created.len(), 3);
    assert_eq!(world.sent.len(), 3);
}

fn seeds() -> Vec<u64> {
    if let Some(seed) = std::env::var("FTLL_SIM_SEED").ok().and_then(|s| s.parse().ok()) {
        return vec![seed];
    }
    let count = std::env::var("FTLL_SIM_SEEDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| ftll_testkit::tier::seeds(100));
    let first = std::env::var("FTLL_SIM_FIRST")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0u64);
    (first..first + count).collect()
}

fn run_seed(seed: u64) -> Result<(), String> {
    let mut rng = Rng(seed);
    let mut world = World::new(utc("2026-10-30T12:00:00Z"));
    let every = world.create(
        "create-every",
        start("Every two minutes", Schedule::Interval { every_ms: 120_000 }),
    );
    let daily = world.create(
        "create-daily",
        start(
            "Daily",
            Schedule::FixedTime {
                time: "01:30".into(),
                weekdays: vec![],
                timezone: "America/New_York".into(),
            },
        ),
    );
    // A create resent under its id makes nothing more.
    assert_eq!(
        world.create(
            "create-every",
            start("Every two minutes", Schedule::Interval { every_ms: 120_000 })
        ),
        every
    );
    let start = world.now;
    for _ in 0..60 {
        // Mostly short steps, now and then a long jump (the commander down for days), within the
        // month settled fires are kept for, so every fire is still there to check.
        let room = 25 * 24 * 3_600_000 - (world.now - start);
        let step = if rng.percent(10) && room > 3 * 24 * 3_600_000 {
            rng.below(3 * 24 * 3_600_000) as Millis
        } else {
            rng.below(150_000) as Millis
        };
        world.now += step;
        if rng.percent(8) {
            world.restart();
        }
        let claimed = world.pass(Some(&mut rng));
        for (automation, n) in &claimed {
            if *n > 1 {
                return Err(format!(
                    "{automation} fired {n} times in one plan: {:?}",
                    world.trace
                ));
            }
        }
    }
    world.settle();
    let fires = world.fires();
    let keys: BTreeSet<&String> = fires.iter().map(|f| &f.0).collect();
    if keys.len() != fires.len() {
        return Err("a key fired twice".into());
    }
    // Done with its thread; or, held up past a day with nothing sent, given up with none.
    if fires
        .iter()
        .any(|f| (f.1 == "done") != f.2.is_some() || !matches!(f.1.as_str(), "done" | "failed"))
    {
        return Err(format!("a fire ended wrong: {fires:?} {:?}", world.trace));
    }
    // One thread per fire that made one, under its key's create id, and none for the rest; each
    // briefed under exactly one id.
    let made: BTreeSet<String> = world.created.keys().map(|r| r.0.clone()).collect();
    let wanted: BTreeSet<String> = fires
        .iter()
        .filter(|f| f.2.is_some())
        .map(|f| format!("auto/{}/create", f.0))
        .collect();
    if made != wanted {
        return Err(format!("threads made {made:?}, fires {wanted:?}"));
    }
    let mut briefs: HashMap<&ThreadId, usize> = HashMap::new();
    for (_, thread, _) in &world.sent {
        *briefs.entry(thread).or_default() += 1;
    }
    if briefs.len() != wanted.len() || briefs.values().any(|n| *n != 1) {
        return Err(format!("briefs per thread: {briefs:?}"));
    }
    let _ = daily;
    Ok(())
}

/// Fires carry out once through restarts, lost replies and long gaps.
#[test]
fn fires_start_one_thread_each_through_restarts_lost_replies_and_gaps() {
    let failures: Vec<(u64, String)> = seeds()
        .into_iter()
        .filter_map(|seed| run_seed(seed).err().map(|error| (seed, error)))
        .take(3)
        .collect();
    assert!(
        failures.is_empty(),
        "failing seeds (FTLL_SIM_SEED=<n> to rerun one): {failures:?}"
    );
}
