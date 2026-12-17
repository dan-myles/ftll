//! Deterministic simulation of the Board (`docs/COMMANDER.md` §3.3), driving the commander's core
//! directly with a clock of its own, as `project_board` and the Board's driver do.
//!
//! Three workers on two machines and a person create, claim, renew, release, complete (into review
//! or done), land, reopen, fail, cancel and grant at random; the clock jumps past leases; the
//! commander restarts; replies are lost and the same request is sent again. After every step:
//!
//! - at most one live lease per task: a task is in progress exactly when it has a lease, and no
//!   lease outlives the commander's clock once leases are swept;
//! - a claim of a task another worker holds is refused, and a won claim leaves the claimer holding;
//! - no task is done with open blockers, and a task's last blocker settling makes it ready in the
//!   same step, named in the outcome;
//! - no task goes to review past its cap, and only a person's grant lifts it;
//! - a request sent again replays its first outcome.
//!
//! At the end, each expired lease emitted `board.lease_expired` once and put one `lease_expired`
//! event in the swarm's inbox, and a `task_changed` automation fired once per task done.
//!
//! `FTLL_SIM_SEEDS` seeds (60 by default) from `FTLL_SIM_FIRST`, or one `FTLL_SIM_SEED`,
//! `FTLL_SIM_THREADS` at a time.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use ftll_commander::hub::board::{self, Op, Outcome, Who};
use ftll_commander::scheduler::{self, Sealed};
use ftll_commander::{Core, Error, Generation};
use ftll_protocol::automation::{self as auto, Action, Draft, Trigger};
use ftll_protocol::hub::board::{PostKind, TaskStatus};
use ftll_protocol::machine::{Load, Registration};
use ftll_protocol::{Event, MachineId, Millis, Project, ProjectId, RequestId, RpcError, Seq, ThreadId};

const PROJECT: &str = "p-app";
const START: Millis = 1_800_000_000_000;
const MINUTE: Millis = 60_000;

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
        self.next() % n.max(1)
    }

    fn percent(&mut self, p: u64) -> bool {
        self.below(100) < p
    }
}

/// The commander and one satellite's log, which holds the project.
struct World {
    dir: tempfile::TempDir,
    core: Option<Core>,
    origin: ftll_store::Store,
    generation: Generation,
    now: Millis,
    next: u64,
    trace: Vec<String>,
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path()).unwrap();
        let origin = ftll_store::Store::open_in_memory(&[]).unwrap();
        let mut world = Self {
            dir,
            core: Some(core),
            origin,
            generation: Generation(0),
            now: START,
            next: 0,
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
        let log = world.origin.log().clone();
        let records = world.origin.log_after(Seq(0), usize::MAX).unwrap();
        let generation = world.generation;
        match world.core().ingest(&log, generation, records) {
            Ok(_) | Err(Error::Crashed) => {}
            Err(error) => panic!("ingest failed: {error}"),
        }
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
            machine: "sat-1".into(),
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

    fn restart(&mut self) {
        self.trace.push(format!("restart at {}", self.now));
        self.core = None;
        self.core = Some(Core::open(self.dir.path()).unwrap());
        self.register();
    }

    fn request(&mut self) -> RequestId {
        self.next += 1;
        RequestId(format!("r{}", self.next))
    }

    fn apply(&mut self, request: &RequestId, who: &Who, op: Op) -> Result<Outcome, RpcError> {
        let project = ProjectId(PROJECT.into());
        board::apply(self.core(), request, who, &project, op)
    }

    fn rows(&mut self) -> Vec<(board::Row, u32)> {
        let project = ProjectId(PROJECT.into());
        board::audit(self.core(), &project).unwrap()
    }
}

fn worker(n: u64) -> Who {
    Who::Agent {
        thread: ThreadId(format!("w{n}")),
        machine: MachineId(if n == 2 { "sat-2" } else { "sat-1" }.into()),
        title: format!("Worker {n}"),
    }
}

fn holder(who: &Who) -> Option<&ThreadId> {
    match who {
        Who::Agent { thread, .. } => Some(thread),
        Who::User | Who::Commander => None,
    }
}

fn run_seed(seed: u64) -> Result<(), String> {
    let mut rng = Rng(seed);
    let mut world = World::new();
    let mut problems = Vec::new();
    let project = ProjectId(PROJECT.into());
    // The swarm, so the Board's events reach an inbox, and an automation on tasks done.
    let now = world.now;
    ftll_commander::hub::apply(
        world.core(),
        &"enable".into(),
        ftll_protocol::hub::Command::Enable {
            project: project.clone(),
            goal: None,
            machine: None,
        },
        now,
    )
    .map_err(|e| e.to_string())?;
    let draft = Draft {
        name: "On done".into(),
        trigger: Trigger::TaskChanged {
            state: Some("done".into()),
        },
        action: Action::WakeSwarm {
            hint: "look".into(),
            captain: None,
        },
    };
    let created = scheduler::apply(
        world.core(),
        &"automation".into(),
        auto::Command::Create {
            project: project.clone(),
            draft,
        },
        Sealed::default(),
        now,
    )
    .map_err(|e| e.to_string())?;
    let automation = match created.reply {
        ftll_protocol::Reply::Automation(auto::Reply::Created { automation, .. }) => automation,
        other => return Err(format!("{other:?}")),
    };

    // Every request sent, its sender and op, and the outcome it first got.
    let mut sent: Vec<(RequestId, Who, Op, Result<Outcome, RpcError>)> = Vec::new();
    let mut expired = 0usize;
    let mut done_moves = 0usize;
    let steps = 120 + rng.below(80);
    for step in 0..steps {
        let before: BTreeMap<u64, (board::Row, u32)> =
            world.rows().into_iter().map(|(r, o)| (r.seq, (r, o))).collect();
        let tasks = before.len() as u64;
        let pick = |rng: &mut Rng| rng.below(tasks + 1).max(1);
        let roll = rng.below(100);
        let who = if rng.percent(10) {
            Who::User
        } else {
            worker(1 + rng.below(3))
        };
        let op = match roll {
            0..14 => Op::Create {
                title: format!("Task {step}"),
                body: String::new(),
                priority: Some(rng.below(4) as u8),
                labels: if rng.percent(50) {
                    vec![format!("l{}", rng.below(3))]
                } else {
                    Vec::new()
                },
                depends_on: (0..rng.below(3))
                    .map(|_| pick(&mut rng))
                    .filter(|s| *s <= tasks)
                    .collect(),
                // S5: some link an artifact, without drawing from the seed's stream.
                artifacts: if step % 4 == 0 {
                    vec![format!("plan-{}", step % 3)]
                } else {
                    Vec::new()
                },
            },
            14..34 => Op::Claim {
                seq: rng.percent(80).then(|| pick(&mut rng)),
                lease_ms: Some(MINUTE * (1 + rng.below(30) as i64)),
            },
            34..40 => Op::Renew {
                seq: pick(&mut rng),
                lease_ms: None,
            },
            40..45 => Op::Release { seq: pick(&mut rng) },
            45..60 => {
                let review = rng.percent(60);
                Op::Complete {
                    seq: pick(&mut rng),
                    summary: Some("did it".into()),
                    branch: review.then(|| "feat/x".into()),
                    head: review.then(|| format!("h{step}")),
                    pr: None,
                }
            }
            60..66 => Op::Land {
                seq: pick(&mut rng),
                summary: None,
            },
            66..72 => Op::Reopen {
                seq: pick(&mut rng),
                summary: Some("changes".into()),
            },
            72..75 => Op::Fail {
                seq: pick(&mut rng),
                summary: "stuck".into(),
            },
            75..80 => {
                let seq = pick(&mut rng);
                let (ask, round, updated) = before
                    .get(&seq)
                    .map_or((0, 0, 0), |(r, _)| (r.review.ask, r.review.round, r.updated));
                if roll == 75 {
                    Op::ReviewChanges {
                        seq,
                        expected_round: round,
                        expected_ask: ask,
                        expected_updated: updated,
                        body: "Revise the heading.".into(),
                    }
                } else {
                    Op::Grant { seq, ask }
                }
            }
            80..84 => Op::SetStatus {
                seq: pick(&mut rng),
                status: [TaskStatus::Cancelled, TaskStatus::Todo, TaskStatus::Done][rng.below(3) as usize],
            },
            84..86 => Op::Post {
                channel: None,
                kind: PostKind::Question,
                body: "which way?".into(),
                task: None,
                mentions: Vec::new(),
                answers: None,
            },
            86..93 => {
                let jump = if rng.percent(40) {
                    31 + rng.below(60)
                } else {
                    1 + rng.below(10)
                } as i64;
                world.now += jump * MINUTE;
                world.trace.push(format!("{step}: clock +{jump}m"));
                // The driver sweeps.
                let leased: Vec<u64> = before
                    .values()
                    .filter(|(r, _)| r.lease.as_ref().is_some_and(|l| l.until <= world.now))
                    .map(|(r, _)| r.seq)
                    .collect();
                let now = world.now;
                board::expire(world.core(), now).map_err(|e| e.to_string())?;
                expired += leased.len();
                for seq in leased {
                    let after = world.rows();
                    let row = &after.iter().find(|(r, _)| r.seq == seq).unwrap().0;
                    if row.lease.is_some() || row.status == TaskStatus::InProgress {
                        problems.push(format!("{step}: #{seq}'s expired lease held on: {row:?}"));
                    }
                }
                continue;
            }
            93..96 => {
                world.restart();
                continue;
            }
            _ => {
                // A reply lost: the same request again replays the first outcome.
                if sent.is_empty() {
                    continue;
                }
                let at = rng.below(sent.len() as u64) as usize;
                let (request, who, op, first) = sent[at].clone();
                if rng.percent(50) {
                    world.restart();
                }
                let again = world.apply(&request, &who, op);
                if again != first {
                    problems.push(format!("{step}: {request} replayed {again:?}, first {first:?}"));
                }
                continue;
            }
        };
        let request = world.request();
        // Leases that run out by now are swept before the op; what the op sees is the rest.
        let live = |r: &board::Row| r.lease.as_ref().filter(|l| l.until > world.now).cloned();
        let claimed_by_other = match &op {
            Op::Claim { seq: Some(seq), .. } => before
                .get(seq)
                .and_then(|(r, _)| live(r))
                .is_some_and(|l| Some(&l.thread) != holder(&who)),
            _ => false,
        };
        let answer = world.apply(&request, &who, op.clone());
        world.trace.push(format!(
            "{step}: {who:?} {op:?} -> {}",
            match &answer {
                Ok(o) => format!(
                    "ok {:?} unblocked {:?}",
                    o.task.as_ref().map(|t| (t.seq, t.status)),
                    o.unblocked
                ),
                Err(e) => format!("refused: {}", e.message),
            }
        ));
        let after: BTreeMap<u64, (board::Row, u32)> =
            world.rows().into_iter().map(|(r, o)| (r.seq, (r, o))).collect();
        // Claims.
        if let Op::Claim { .. } = &op {
            if claimed_by_other && answer.is_ok() {
                problems.push(format!("{step}: a claim of a task another worker held won"));
            }
            if let Ok(Outcome { task: Some(task), .. }) = &answer {
                let held = after[&task.seq].0.lease.as_ref().map(|l| l.thread.clone());
                if held.as_ref() != holder(&who) {
                    problems.push(format!("{step}: #{} claimed but held by {held:?}", task.seq));
                }
            }
        }
        // Grants: a person's only.
        if let Op::Grant { .. } | Op::ReviewChanges { .. } = &op
            && who != Who::User
            && answer.is_ok()
        {
            problems.push(format!("{step}: an agent decided a review"));
        }
        // Unblocking: every task that lost its last open blocker this step is named.
        let freed: Vec<u64> = after
            .values()
            .filter(|(r, open)| {
                r.status == TaskStatus::Todo
                    && *open == 0
                    && before
                        .get(&r.seq)
                        .is_some_and(|(b, o)| b.status == TaskStatus::Todo && *o > 0)
            })
            .map(|(r, _)| r.seq)
            .collect();
        let named = answer.as_ref().map(|o| o.unblocked.clone()).unwrap_or_default();
        if freed != named {
            problems.push(format!("{step}: freed {freed:?} but the outcome named {named:?}"));
        }
        if answer.is_ok() {
            done_moves += after
                .iter()
                .filter(|(seq, (r, _))| {
                    r.status == TaskStatus::Done
                        && before.get(seq).is_some_and(|(b, _)| b.status != TaskStatus::Done)
                })
                .count();
        }
        sent.push((request, who, op, answer));
        // The invariants on every task.
        for (r, open) in after.values() {
            if (r.status == TaskStatus::InProgress) != r.lease.is_some() {
                problems.push(format!(
                    "{step}: #{} is {:?} with lease {:?}",
                    r.seq, r.status, r.lease
                ));
            }
            if r.status == TaskStatus::Done && *open > 0 {
                problems.push(format!("{step}: #{} is done with {open} open blockers", r.seq));
            }
            if r.review.round > r.review.cap {
                problems.push(format!(
                    "{step}: #{} went to review {} times, cap {}",
                    r.seq, r.review.round, r.review.cap
                ));
            }
        }
        if problems.len() > 3 {
            break;
        }
    }
    // Each expired lease emitted one event and one inbox event; each task done fired once.
    let core = world.core();
    let events = core.events().map_err(|e| e.to_string())?;
    let lease_events = events
        .iter()
        .filter(|r| {
            matches!(
                r.event,
                Event::Board(ftll_protocol::hub::board::Event::LeaseExpired { .. })
            )
        })
        .count();
    if lease_events != expired {
        problems.push(format!(
            "{lease_events} lease_expired events for {expired} expired leases"
        ));
    }
    let inbox = ftll_commander::hub::audit(core).map_err(|e| e.to_string())?.inbox;
    let expiries = inbox
        .iter()
        .filter(|(origin, _)| {
            origin
                .as_deref()
                .is_some_and(|o| o.starts_with("board:board/expire/"))
        })
        .count();
    if expiries != expired {
        problems.push(format!(
            "{expiries} lease_expired inbox events for {expired} expired leases"
        ));
    }
    let paused = events.iter().any(|r| {
        matches!(&r.event, Event::Automation(auto::Event::Paused { automation: a, .. }) if *a == automation)
    });
    let fires = scheduler::fire::audit(core)
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|(key, ..)| key.starts_with(&format!("{automation}/")))
        .count();
    if (!paused && fires != done_moves) || fires > done_moves {
        problems.push(format!(
            "{fires} fires for {done_moves} tasks done (paused: {paused})"
        ));
    }
    if problems.is_empty() {
        Ok(())
    } else {
        let tail = world.trace.len().saturating_sub(40);
        Err(format!(
            "{}\nhistory (last 40):\n{}",
            problems.join("\n"),
            world.trace[tail..].join("\n")
        ))
    }
}

fn env(name: &str) -> Option<u64> {
    std::env::var(name).ok().and_then(|v| v.parse().ok())
}

#[test]
fn the_board_holds_its_invariants_under_races_expiry_restarts_and_resends() {
    if let Some(seed) = env("FTLL_SIM_SEED") {
        run_seed(seed).unwrap();
        return;
    }
    let seeds = env("FTLL_SIM_SEEDS").unwrap_or(ftll_testkit::tier::seeds(60));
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
