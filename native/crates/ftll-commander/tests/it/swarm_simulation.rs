//! Deterministic simulation of batches (H10): a 12-item batch with `max_parallel: 4`, owned by a
//! named swarm, over two satellites, driving the commander's core directly with a clock of its
//! own. The driver's steps run against stand-in satellites that keep receipts by request id;
//! agents finish (or fail) their turns at random, and each satellite's feed reaches its mirror in
//! random batches.
//!
//! Faults: a satellite goes away (killed, its runs gone, or a dropped link, its runs going on) and
//! comes back; the commander restarts and crashes between a mirror's commit and the feed; replies
//! are lost on the way back; a link drops while a create is on it, after the satellite made the
//! thread; a person cancels.
//!
//! Invariants: never more than 4 items at work, by the commander's rows or by the runs going on
//! the satellites for items' current threads; both machines used; a try's thread is briefed at
//! most once; tries stay within the policy; no create makes a thread on two satellites, and every
//! thread a create made is the batch's (a try's, or retired once its machine was back); once quiet, every item settled, exactly one
//! `swarm.settled` in the log and one `batch_settled` in the swarm's inbox (and nothing else from
//! the batch's threads), and no run left behind still going.
//!
//! Runs `FTLL_SIM_SEEDS` seeds (150 by default) from `FTLL_SIM_FIRST`, or one `FTLL_SIM_SEED`,
//! `FTLL_SIM_THREADS` at a time.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use ftll_commander::swarm::{self, Job};
use ftll_commander::{Core, Error, Generation, captain};
use ftll_protocol::captain::{self as named, RunsOn};
use ftll_protocol::machine::{Load, Registration};
use ftll_protocol::placement::Place;
use ftll_protocol::swarm::{self as wire, BatchId, Collect, ItemSpec, ItemState, Owner, Placement, Retry};
use ftll_protocol::{
    ErrorCode, Event, MachineId, Millis, Project, Reply, RequestId, RpcError, Run, RunId, RunOutcome,
    RunStatus, Seq, Thread, ThreadId, ThreadStatus, TurnItemId,
};

const PROJECT: &str = "p-app";
const ITEMS: usize = 12;
const PARALLEL: u32 = 4;
const ATTEMPTS: u32 = 2;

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

/// A stand-in satellite: its log, its link, its receipts, its runs going.
struct Sat {
    id: MachineId,
    origin: ftll_store::Store,
    generation: Generation,
    online: bool,
    receipts: HashMap<RequestId, Result<Reply, RpcError>>,
    running: Vec<(ThreadId, RunId)>,
}

struct World {
    dir: tempfile::TempDir,
    core: Option<Core>,
    sats: Vec<Sat>,
    now: Millis,
    next: u64,
    batch: BatchId,
    /// Each thread an item's create made, and where.
    made: HashMap<ThreadId, usize>,
    /// Briefs that started a run, by thread.
    briefs: BTreeMap<ThreadId, usize>,
    machines_used: HashSet<MachineId>,
    peak: u32,
    /// Notes the batch's items carried: tries again and placements again, seen across seeds.
    notes: HashSet<String>,
    trace: Vec<String>,
}

impl World {
    fn new(collect: Collect, staged: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(dir.path()).unwrap();
        let sats = ["sat-1", "sat-2"]
            .into_iter()
            .map(|id| Sat {
                id: id.into(),
                origin: ftll_store::Store::open_in_memory(&[]).unwrap(),
                generation: Generation(0),
                online: false,
                receipts: HashMap::new(),
                running: Vec::new(),
            })
            .collect();
        let mut world = Self {
            dir,
            core: Some(core),
            sats,
            now: ftll_store::now(),
            next: 0,
            batch: "batch-1".into(),
            made: HashMap::new(),
            briefs: BTreeMap::new(),
            machines_used: HashSet::new(),
            peak: 0,
            notes: HashSet::new(),
            trace: Vec::new(),
        };
        for at in 0..2 {
            world.connect(at);
            world.append(
                at,
                vec![Event::ProjectAdded {
                    project: Project {
                        id: PROJECT.into(),
                        name: "app".into(),
                        path: format!("/app{at}"),
                        created_at: 1 + at as i64,
                        sidebar: Default::default(),
                        checkouts: Vec::new(),
                        trust: Default::default(),
                        git: None,
                        remote: None,
                        repo: None,
                    },
                }],
            );
            world.deliver(at, usize::MAX);
        }
        let now = world.now;
        let create = named::Command::Create {
            repositories: Vec::new(),
            captain: "fanout".into(),
            project: PROJECT.into(),
            name: "Fan-out".into(),
            settings: Box::default(),
            runs_on: RunsOn::Any,
        };
        captain::apply(world.core(), &"create".into(), create, now).unwrap();
        let launch = wire::Launch {
            batch: world.batch.clone(),
            project: PROJECT.into(),
            owner: Owner::Named {
                captain: "fanout".into(),
            },
            title: "Reply with your key".into(),
            brief: "Reply with exactly: {key}".into(),
            items: (0..ITEMS)
                .map(|i| ItemSpec {
                    project: None,
                    key: format!("k{i}"),
                    input: None,
                    brief: None,
                })
                .collect(),
            models: Vec::new(),
            placement: Placement::Any,
            max_parallel: PARALLEL,
            retry: Retry {
                attempts: ATTEMPTS,
                failed: true,
                ..Retry::default()
            },
            collect,
            stages: if staged {
                vec!["Check each answer".into(), "Write the summary".into()]
            } else {
                Vec::new()
            },
            worktree: false,
        };
        swarm::launch(world.core(), launch.clone(), "user", now).unwrap();
        // The same launch again changes nothing.
        swarm::launch(world.core(), launch, "user", now).unwrap();
        world
    }

    fn core(&mut self) -> &mut Core {
        self.core.as_mut().expect("a running commander")
    }

    fn id(&mut self, kind: &str) -> String {
        self.next += 1;
        format!("{kind}{}", self.next)
    }

    fn connect(&mut self, at: usize) {
        let registration = Registration {
            machine: self.sats[at].id.clone(),
            log: self.sats[at].origin.log().clone(),
            os: "sim".into(),
            arch: "sim".into(),
            software: "ftll sim".into(),
            load: Load::default(),
            backend: None,
            labels: Vec::new(),
            fleet: None,
        };
        let (now, name) = (self.now, self.sats[at].id.to_string());
        let registered = self.core().register(registration, name, now).unwrap();
        self.sats[at].generation = registered.generation;
        self.sats[at].online = true;
    }

    fn append(&mut self, at: usize, events: Vec<Event>) {
        self.sats[at].origin.append_events(events).unwrap();
    }

    fn deliver(&mut self, at: usize, count: usize) {
        if !self.sats[at].online {
            return;
        }
        let log = self.sats[at].origin.log().clone();
        let cursor = self.core().mirror_cursor(&log).unwrap_or(Seq(0));
        let records = self.sats[at].origin.log_after(cursor, count.max(1)).unwrap();
        if records.is_empty() {
            return;
        }
        let (generation, now) = (self.sats[at].generation, self.now);
        self.core().set_clock(Some(now));
        match self.core().ingest(&log, generation, records) {
            Ok(_) | Err(Error::Crashed) => {}
            Err(error) => panic!("ingest failed: {error}"),
        }
    }

    fn deliver_all(&mut self) {
        for at in 0..self.sats.len() {
            self.deliver(at, usize::MAX);
        }
    }

    fn restart(&mut self) {
        self.trace.push("restart".into());
        self.core = None;
        self.core = Some(Core::open(self.dir.path()).unwrap());
        for at in 0..self.sats.len() {
            if self.sats[at].online {
                self.connect(at);
            }
        }
    }

    fn crash_mid_mirror(&mut self, at: usize) {
        self.trace.push(format!(
            "crash between {}'s mirror and the feed",
            self.sats[at].id
        ));
        self.core().crash_after_next_mirror();
        self.deliver(at, usize::MAX);
        self.restart();
    }

    /// A satellite goes away: killed (its runs die with it, and fail when it is back) or its
    /// link dropped (its runs go on).
    fn go_away(&mut self, at: usize, killed: bool) {
        if !self.sats[at].online {
            return;
        }
        let (machine, log, generation, now) = (
            self.sats[at].id.clone(),
            self.sats[at].origin.log().clone(),
            self.sats[at].generation,
            self.now,
        );
        self.core().disconnect(&machine, &log, generation, now).unwrap();
        self.sats[at].online = false;
        if killed {
            let gone: Vec<(ThreadId, RunId)> = std::mem::take(&mut self.sats[at].running);
            for (thread, run) in gone {
                self.append(
                    at,
                    vec![Event::RunFinished {
                        thread,
                        run,
                        outcome: RunOutcome::Failed {
                            message: "the satellite restarted".into(),
                        },
                    }],
                );
            }
        }
        self.trace.push(format!(
            "{machine} went away{}",
            if killed { ", killed" } else { "" }
        ));
    }

    fn come_back(&mut self, at: usize) {
        if self.sats[at].online {
            return;
        }
        self.connect(at);
        self.deliver(at, usize::MAX);
        self.trace.push(format!("{} came back", self.sats[at].id));
    }

    fn sat_of(&self, machine: &MachineId) -> usize {
        self.sats.iter().position(|s| &s.id == machine).unwrap()
    }

    /// The items at work by the commander's rows, and checks the bound.
    fn check_bound(&mut self) -> Result<(), String> {
        let now = self.now;
        let batches = swarm::snapshot(self.core(), now).unwrap();
        let Some(batch) = batches.into_iter().find(|b| b.id == self.batch) else {
            return Ok(());
        };
        let at_work = batch.items.iter().filter(|i| i.state.at_work()).count() as u32;
        // Runs going on satellites for items' current threads.
        let current: HashSet<ThreadId> = batch
            .items
            .iter()
            .filter(|i| !i.state.settled())
            .filter_map(|i| i.thread.clone())
            .collect();
        let live = self
            .sats
            .iter()
            .flat_map(|s| s.running.iter())
            .filter(|(t, _)| current.contains(t))
            .count() as u32;
        self.peak = self.peak.max(at_work).max(live);
        if at_work > PARALLEL || live > PARALLEL {
            return Err(format!(
                "{at_work} items at work, {live} runs going (max {PARALLEL})"
            ));
        }
        for item in &batch.items {
            if let Some(note) = &item.note {
                if note.contains("went offline while it worked") {
                    self.notes.insert("lost".into());
                } else if note.contains("placed again") {
                    self.notes.insert("placed again".into());
                } else if note.contains("trying again") {
                    self.notes.insert("retried".into());
                }
            }
            if item.attempt > ATTEMPTS {
                return Err(format!("{} is on try {}", item.key, item.attempt));
            }
        }
        Ok(())
    }

    fn step(&mut self, lose: bool) -> Result<usize, String> {
        let now = self.now;
        let plan = swarm::plan::plan(self.core(), now).unwrap();
        self.check_bound()?;
        let count = plan.jobs.len();
        for job in plan.jobs {
            self.act(job, lose);
        }
        self.check_bound()?;
        Ok(count)
    }

    /// Plans and acts, but the link to satellite `at` drops while a create for it is on the wire,
    /// after the satellite made the thread: the driver hears it may have run.
    fn step_cut(&mut self, at: usize) -> Result<usize, String> {
        let now = self.now;
        let plan = swarm::plan::plan(self.core(), now).unwrap();
        self.check_bound()?;
        let count = plan.jobs.len();
        let mut cut = false;
        for job in plan.jobs {
            let target = job.machine().map(|machine| self.sat_of(machine));
            if !cut && matches!(job, Job::Create { .. }) && target == Some(at) && self.sats[at].online {
                cut = true;
                self.act(job.clone(), true);
                self.go_away(at, false);
                let (request, ..) = job.command();
                self.trace.push(format!("{request}'s link dropped mid-send"));
                let outcome = Err(RpcError::new(
                    ErrorCode::Unreachable,
                    "the link went while sending this",
                ));
                swarm::plan::record(self.core(), &job, outcome, false, now).unwrap();
            } else {
                self.act(job, false);
            }
        }
        self.check_bound()?;
        Ok(count)
    }

    fn act(&mut self, job: Job, lose: bool) {
        let (request, ..) = job.command();
        let (outcome, online) = match &job {
            Job::Create {
                machine,
                project,
                worktree,
                ..
            }
            | Job::Reclaim {
                machine,
                project,
                worktree,
                ..
            } => {
                let at = self.sat_of(machine);
                if matches!(job, Job::Create { .. }) && self.sats[at].online {
                    // As the driver does before it sends one.
                    let now = self.now;
                    swarm::plan::sent(self.core(), &job, now).unwrap();
                }
                if !self.sats[at].online {
                    (Err(RpcError::new(ErrorCode::Unreachable, "offline")), false)
                } else {
                    let outcome = match self.sats[at].receipts.get(&request) {
                        Some(outcome) => outcome.clone(),
                        None => {
                            let id = ThreadId(self.id("w"));
                            let mut made = thread(&id, "item");
                            made.project = project.clone();
                            if *worktree {
                                made.workspace = Some(Box::new(ftll_protocol::git::Workspace {
                                    path: format!("/worktrees/{id}"),
                                    worktree: true,
                                    parked: None,
                                    repositories: Vec::new(),
                                }));
                            }
                            self.append(at, vec![Event::ThreadCreated { thread: made.clone() }]);
                            self.made.insert(id.clone(), at);
                            self.machines_used.insert(machine.clone());
                            let outcome = Ok(Reply::Thread { thread: made });
                            self.sats[at].receipts.insert(request.clone(), outcome.clone());
                            self.trace.push(format!("{request} made {id} on {machine}"));
                            outcome
                        }
                    };
                    (outcome, true)
                }
            }
            Job::Brief { thread, .. } => {
                let at = self.made[thread];
                if !self.sats[at].online {
                    (Err(RpcError::new(ErrorCode::Unreachable, "offline")), true)
                } else {
                    let outcome = match self.sats[at].receipts.get(&request) {
                        Some(outcome) => outcome.clone(),
                        None => {
                            let run = RunId(self.id("r"));
                            self.append(
                                at,
                                vec![Event::RunStarted {
                                    run: Run {
                                        login: None,
                                        id: run.clone(),
                                        thread: thread.clone(),
                                        status: RunStatus::Running,
                                        started_at: self.now,
                                        ended_at: None,
                                    },
                                }],
                            );
                            self.sats[at].running.push((thread.clone(), run.clone()));
                            *self.briefs.entry(thread.clone()).or_default() += 1;
                            let outcome = Ok(Reply::MessageSent {
                                run,
                                item: TurnItemId("i".into()),
                            });
                            self.sats[at].receipts.insert(request.clone(), outcome.clone());
                            self.trace.push(format!("{request} started a run"));
                            outcome
                        }
                    };
                    (outcome, true)
                }
            }
            Job::Stop { thread, run } => {
                let at = self.made[thread];
                if !self.sats[at].online {
                    (Err(RpcError::new(ErrorCode::Unreachable, "offline")), true)
                } else {
                    let going = self.sats[at]
                        .running
                        .iter()
                        .position(|(t, r)| t == thread && r == run);
                    if let Some(i) = going {
                        self.sats[at].running.remove(i);
                        self.append(
                            at,
                            vec![Event::RunFinished {
                                thread: thread.clone(),
                                run: run.clone(),
                                outcome: RunOutcome::Interrupted {
                                    reason: "stopped".into(),
                                },
                            }],
                        );
                        self.trace.push(format!("stopped {thread}"));
                    }
                    (Ok(Reply::Accepted), true)
                }
            }
        };
        if lose {
            self.trace.push(format!("lost {request}'s reply"));
            return;
        }
        let now = self.now;
        swarm::plan::record(self.core(), &job, outcome, online, now).unwrap();
    }

    /// An agent on an online satellite ends its turn.
    fn finish_one(&mut self, rng: &mut Rng) {
        let online: Vec<usize> = (0..self.sats.len())
            .filter(|at| self.sats[*at].online && !self.sats[*at].running.is_empty())
            .collect();
        if online.is_empty() {
            return;
        }
        let at = online[rng.below(online.len())];
        let i = rng.below(self.sats[at].running.len());
        let (thread, run) = self.sats[at].running.remove(i);
        let outcome = if rng.percent(20) {
            RunOutcome::Failed {
                message: "provider".into(),
            }
        } else {
            RunOutcome::Completed
        };
        self.trace.push(format!("{thread} ended {outcome:?}"));
        self.append(at, vec![Event::RunFinished { thread, run, outcome }]);
    }

    fn settled(&mut self) -> bool {
        let now = self.now;
        swarm::snapshot(self.core(), now)
            .unwrap()
            .iter()
            .any(|b| b.id == self.batch && b.settled())
    }
}

#[test]
fn a_two_repo_batch_keeps_its_targets_through_a_restart_and_review() {
    let mut world = World::new(Collect::None, false);
    let now = world.now;
    let first = world.batch.clone();
    swarm::cancel(world.core(), &first, now).unwrap();
    let mut docs = world.core().project(&PROJECT.into()).unwrap().unwrap();
    docs.id = "p-docs".into();
    docs.name = "docs".into();
    docs.path = "/docs".into();
    docs.checkouts.clear();
    world.append(
        1,
        vec![Event::ProjectAdded {
            project: docs.clone(),
        }],
    );
    world.deliver_all();
    let config = |projects, expected_revision| named::Command::Repositories {
        captain: "fanout".into(),
        projects,
        expected_revision,
    };
    let batch = BatchId("two-repos".into());
    let launch = wire::Launch {
        batch: batch.clone(),
        project: PROJECT.into(),
        owner: Owner::Named {
            captain: "fanout".into(),
        },
        title: "Update the examples".into(),
        brief: "Check {key}".into(),
        items: [("app", None), ("docs", Some(docs.id.clone()))]
            .into_iter()
            .map(|(key, project)| ItemSpec {
                key: key.into(),
                project,
                input: None,
                brief: None,
            })
            .collect(),
        models: Vec::new(),
        placement: Placement::Any,
        max_parallel: 2,
        retry: Retry::default(),
        collect: Collect::Review,
        stages: Vec::new(),
        worktree: false,
    };
    // Merely naming a repo in a launch cannot attach it, even if the repo exists.
    assert!(swarm::launch(world.core(), launch.clone(), "user", now).is_err());
    assert!(swarm::plan::plan(world.core(), now).unwrap().jobs.is_empty());
    let attach = config(vec![docs.id.clone()], 0);
    captain::apply(world.core(), &"attach".into(), attach.clone(), now).unwrap();
    assert!(captain::apply(world.core(), &"stale".into(), config(vec![], 0), now).is_err());
    let mut misplaced = launch.clone();
    misplaced.placement = Placement::Machines {
        machines: vec!["sat-1".into()],
    };
    assert!(swarm::launch(world.core(), misplaced, "user", now).is_err());
    let restrict = |runs_on| named::Command::Configure {
        captain: "fanout".into(),
        name: None,
        settings: Box::default(),
        runs_on: Some(runs_on),
    };
    captain::apply(
        world.core(),
        &"restrict".into(),
        restrict(RunsOn::Machines {
            machines: vec!["sat-1".into()],
        }),
        now,
    )
    .unwrap();
    assert!(swarm::launch(world.core(), launch.clone(), "user", now).is_err());
    captain::apply(world.core(), &"allow".into(), restrict(RunsOn::Any), now).unwrap();
    swarm::launch(world.core(), launch.clone(), "user", now).unwrap();
    swarm::launch(world.core(), launch, "user", now).unwrap();
    assert!(captain::apply(world.core(), &"busy".into(), config(vec![], 1), now).is_err());
    assert!(
        captain::apply(
            world.core(),
            &"archive".into(),
            named::Command::Archive {
                captain: "fanout".into()
            },
            now
        )
        .is_err()
    );
    let initial = swarm::plan::plan(world.core(), now).unwrap().jobs;
    assert_eq!(initial.len(), 2);
    // The swarm's machine list can change after placement but before dispatch.
    captain::apply(
        world.core(),
        &"narrow".into(),
        restrict(RunsOn::Machines {
            machines: vec!["sat-1".into()],
        }),
        now,
    )
    .unwrap();
    let held = swarm::plan::plan(world.core(), now).unwrap().jobs;
    assert_eq!(held, initial[..1]);
    captain::apply(world.core(), &"restore".into(), restrict(RunsOn::Any), now).unwrap();
    assert_eq!(swarm::plan::plan(world.core(), now).unwrap().jobs, initial);
    world.act(initial[1].clone(), true);
    world.restart();
    let replay = swarm::plan::plan(world.core(), now).unwrap().jobs;
    assert_eq!(replay, initial);
    for round in 0..2 {
        let jobs = swarm::plan::plan(world.core(), now).unwrap().jobs;
        assert_eq!(jobs.len(), 2);
        for (idx, job) in jobs.into_iter().enumerate() {
            let Job::Create {
                project,
                machine,
                worktree: true,
                ..
            } = &job
            else {
                panic!("unisolated worker: {job:?}");
            };
            if idx == 0 {
                assert_eq!(project.as_str(), PROJECT);
            } else {
                assert_eq!(project, &docs.id);
                assert_eq!(machine.as_str(), "sat-2");
            }
            world.act(job, false);
        }
        world.deliver_all();
        let jobs = swarm::plan::plan(world.core(), now).unwrap().jobs;
        assert_eq!(jobs.len(), 2, "each worker gets a brief in round {round}");
        for job in jobs {
            assert!(matches!(job, Job::Brief { .. }));
            world.act(job, false);
        }
        world.deliver_all();
        for at in 0..2 {
            let completed = std::mem::take(&mut world.sats[at].running);
            for (thread, run) in completed {
                world.append(
                    at,
                    vec![Event::RunFinished {
                        thread,
                        run,
                        outcome: RunOutcome::Completed,
                    }],
                );
            }
        }
        world.deliver_all();
    }
    swarm::plan::plan(world.core(), now).unwrap();
    let done = swarm::snapshot(world.core(), now)
        .unwrap()
        .into_iter()
        .find(|b| b.id == batch)
        .unwrap();
    assert!(done.settled());
    assert_eq!(done.rollup().done, 4);
    assert_eq!(
        done.items.iter().filter(|item| item.project == docs.id).count(),
        2
    );
    let lead = captain::snapshot(world.core(), now).unwrap().remove(0);
    assert_eq!(lead.crew.len(), 2, "only home workers inherit crew membership");
    captain::apply(world.core(), &"detach".into(), config(vec![], 1), now).unwrap();
    captain::apply(world.core(), &"attach".into(), attach, now).unwrap();
    assert!(
        captain::snapshot(world.core(), now).unwrap()[0]
            .repositories
            .is_empty()
    );
    // Creating a swarm with an unavailable target must leave no partial swarm behind.
    let create = |repositories| named::Command::Create {
        captain: "release".into(),
        project: PROJECT.into(),
        name: "Release".into(),
        settings: Box::default(),
        runs_on: RunsOn::Any,
        repositories,
    };
    assert!(
        captain::apply(
            world.core(),
            &"missing".into(),
            create(vec!["unknown".into()]),
            now
        )
        .is_err()
    );
    let request = create(vec![docs.id.clone()]);
    captain::apply(world.core(), &"create-release".into(), request.clone(), now).unwrap();
    world.restart();
    captain::apply(world.core(), &"create-release".into(), request, now).unwrap();
    let release = captain::snapshot(world.core(), now)
        .unwrap()
        .into_iter()
        .find(|c| c.id.as_str() == "release")
        .unwrap();
    assert_eq!(release.repository_revision, 1);
    assert_eq!(release.repositories, [docs.id]);
}

/// What a seed went through, so the run can show its faults were reached.
#[derive(Default)]
struct Seen {
    peak: u32,
    notes: HashSet<String>,
}

fn run_seed(seed: u64) -> Result<Seen, String> {
    let mut rng = Rng(seed);
    let staged = seed.is_multiple_of(7);
    let mut world = World::new(
        if seed.is_multiple_of(4) {
            Collect::Review
        } else {
            Collect::Report
        },
        staged,
    );
    // Both machines online for the first placements.
    world
        .step(false)
        .map_err(|e| format!("{e}\n{}", world.trace.join("\n")))?;
    let mut canceled = false;
    for _ in 0..120 {
        let at = rng.below(2);
        let result = match rng.below(100) {
            0..30 => world.step(rng.percent(12)).map(|_| ()),
            30..50 => {
                world.finish_one(&mut rng);
                let count = 1 + rng.below(4);
                world.deliver(at, count);
                Ok(())
            }
            50..60 => {
                world.deliver_all();
                Ok(())
            }
            60..68 => {
                world.now += [1_000, 10_000, 40_000][rng.below(3)];
                Ok(())
            }
            68..74 => {
                let killed = rng.percent(60);
                world.go_away(at, killed);
                Ok(())
            }
            74..82 => {
                world.come_back(at);
                Ok(())
            }
            82..88 => {
                world.restart();
                Ok(())
            }
            88..92 => {
                world.crash_mid_mirror(at);
                Ok(())
            }
            92..95 => world.step_cut(at).map(|_| ()),
            95..96 if !canceled && rng.percent(30) => {
                canceled = true;
                world.trace.push("canceled".into());
                let (batch, now) = (world.batch.clone(), world.now);
                swarm::cancel(world.core(), &batch, now).unwrap();
                Ok(())
            }
            _ => {
                world.now += 2_000;
                Ok(())
            }
        };
        result.map_err(|e| format!("{e}\nhistory:\n{}", world.trace.join("\n")))?;
    }
    // Quiet: every machine back, every turn ends, until the batch settles and nothing is left
    // to do.
    for at in 0..2 {
        world.come_back(at);
    }
    let mut quiet = 0;
    for _ in 0..400 {
        world.deliver_all();
        let acted = world
            .step(false)
            .map_err(|e| format!("{e}\nhistory:\n{}", world.trace.join("\n")))?;
        world.deliver_all();
        let going = world.sats.iter().any(|s| !s.running.is_empty());
        if going {
            world.finish_one(&mut rng);
            continue;
        }
        if acted == 0 && world.settled() {
            quiet += 1;
            if quiet > 2 {
                break;
            }
        }
        world.now += 5_000;
    }
    let mut problems = Vec::new();
    if !world.settled() {
        problems.push("the batch never settled".to_owned());
    }
    let audit = swarm::audit(world.core()).unwrap();
    let id = world.batch.to_string();
    let settled = audit.settled_events.iter().filter(|b| **b == id).count();
    if settled != 1 {
        problems.push(format!("{settled} swarm.settled events"));
    }
    let origin = format!("batch:{id}");
    let inbox = audit.inbox.iter().filter(|o| **o == origin).count();
    if inbox != 1 {
        problems.push(format!("{inbox} batch_settled inbox events"));
    }
    // Nothing else from the batch's threads reached the swarm's inbox.
    let named = captain::audit(world.core()).unwrap();
    let others: Vec<_> = named
        .inbox
        .iter()
        .filter(|(origin, _)| origin.as_deref().is_some_and(|o| !o.starts_with("batch:")))
        .collect();
    if !others.is_empty() {
        problems.push(format!(
            "the swarm's inbox got the batch's threads one by one: {others:?}"
        ));
    }
    let now = world.now;
    let batch = swarm::snapshot(world.core(), now)
        .unwrap()
        .into_iter()
        .find(|b| b.id == world.batch);
    match batch {
        Some(batch) => {
            let mut cursor = ITEMS;
            let mut parents = (0..ITEMS).map(|i| (i, &batch.items[i])).collect::<Vec<_>>();
            let steps = if staged { 2 } else { 0 };
            for stage in 0..steps + usize::from(batch.collect == Collect::Review) {
                let mut next = Vec::new();
                for (index, worker) in parents {
                    if worker.state != ItemState::Done {
                        continue;
                    }
                    let label = if stage < steps {
                        format!("Step {} ·", stage + 2)
                    } else {
                        "Review".to_owned()
                    };
                    let key = format!("{label} #{} · {}", index + 1, batch.items[index].key);
                    if let Some(child) = batch.items.get(cursor).filter(|child| child.key == key) {
                        next.push((index, child));
                    } else {
                        problems.push(format!("missing or duplicate step for {key}"));
                    }
                    cursor += 1;
                }
                parents = next;
            }
            if cursor != batch.items.len() {
                problems.push("unexpected follow-up or reviewer".into());
            }
            if let Some(open) = batch.items.iter().find(|i| !i.state.settled()) {
                problems.push(format!("{} is still {:?}", open.key, open.state));
            }
            if !canceled && batch.items.iter().any(|i| i.state == ItemState::Canceled) {
                problems.push("an item was canceled with no cancel".into());
            }
        }
        None => problems.push("the batch left the stream".into()),
    }
    if world.machines_used.len() != 2 {
        problems.push(format!("only {:?} were used", world.machines_used));
    }
    let mut creates: HashMap<&RequestId, usize> = HashMap::new();
    for sat in &world.sats {
        for request in sat.receipts.keys().filter(|r| r.as_str().ends_with("/create")) {
            *creates.entry(request).or_default() += 1;
        }
    }
    if let Some((request, n)) = creates.iter().find(|(_, n)| **n > 1) {
        problems.push(format!("{request} made a thread on {n} satellites"));
    }
    let known: HashSet<String> = audit.threads.iter().cloned().collect();
    let mut orphans: Vec<_> = world
        .made
        .keys()
        .filter(|t| !known.contains(t.as_str()))
        .collect();
    orphans.sort();
    if !orphans.is_empty() {
        problems.push(format!("threads the batch never learned of: {orphans:?}"));
    }
    if !audit.sent.is_empty() {
        problems.push(format!("creates sent and never answered: {:?}", audit.sent));
    }
    if let Some((thread, n)) = world.briefs.iter().find(|(_, n)| **n > 1) {
        problems.push(format!("{thread} was briefed {n} times"));
    }
    let left: Vec<_> = world
        .sats
        .iter()
        .flat_map(|s| s.running.iter())
        .map(|(t, _)| t.clone())
        .collect();
    if !left.is_empty() {
        problems.push(format!("runs still going: {left:?}"));
    }
    if problems.is_empty() {
        Ok(Seen {
            peak: world.peak,
            notes: world.notes,
        })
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
fn a_batch_over_two_satellites_holds_its_bound_and_settles_once_under_kills_restarts_and_lost_replies() {
    if let Some(seed) = env("FTLL_SIM_SEED") {
        if let Err(error) = run_seed(seed) {
            panic!("{error}");
        }
        return;
    }
    let seeds = env("FTLL_SIM_SEEDS").unwrap_or(ftll_testkit::tier::seeds(150));
    let first = env("FTLL_SIM_FIRST").unwrap_or(0);
    let cores = std::thread::available_parallelism().map_or(1, usize::from) as u64;
    let threads = env("FTLL_SIM_THREADS").unwrap_or((cores / 3).max(1)).max(1);
    let next = AtomicU64::new(first);
    let failures = Mutex::new(Vec::new());
    let seen = Mutex::new((0u64, HashSet::<String>::new()));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                loop {
                    let seed = next.fetch_add(1, Ordering::Relaxed);
                    if seed >= first + seeds {
                        return;
                    }
                    match run_seed(seed) {
                        Ok(got) => {
                            let mut seen = seen.lock().unwrap();
                            seen.0 += u64::from(got.peak == PARALLEL);
                            seen.1.extend(got.notes);
                        }
                        Err(error) => failures.lock().unwrap().push(format!("seed {seed}: {error}")),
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
    // The faults were reached: batches filled to their bound, a machine lost mid-run tried its
    // items again, an item placed on a machine that went away was placed again, and a failed
    // turn was tried again.
    let (full, notes) = seen.into_inner().unwrap();
    if seeds >= 50 {
        assert!(
            full * 2 >= seeds,
            "only {full} of {seeds} seeds reached {PARALLEL} at work"
        );
        for note in ["lost", "placed again", "retried"] {
            assert!(notes.contains(note), "no seed saw an item {note}: {notes:?}");
        }
    }
}

/// Lose the worker creation reply, restart at both sides of the handoff, then crash between
/// mirroring a merge and feeding it. Nothing except the reviewed worker PR closes the issue.
#[test]
fn cleanup_survives_lost_replies_and_a_crash_after_the_merge() {
    use ftll_commander::{
        chief,
        feedback::{self, Filed, Op, Outcome},
        hub::board,
        queue,
    };
    use ftll_protocol::{
        feedback::{Cleanup, Report},
        git::{PrState, ThreadPr},
        queue::Answer,
    };
    let mut world = World::new(Collect::None, false);
    let now = world.now;
    let batch = world.batch.clone();
    swarm::cancel(world.core(), &batch, now).unwrap();
    let db = rusqlite::Connection::open(world.dir.path().join("commander.sqlite")).unwrap();
    db.execute(
        "INSERT INTO chief (id,project,paused,created,updated) VALUES(1,'chief',1,0,0)",
        [],
    )
    .unwrap();
    captain::apply(
        world.core(),
        &"chief".into(),
        named::Command::Create {
            repositories: Vec::new(),
            captain: chief::ID.into(),
            project: PROJECT.into(),
            name: "Commander".into(),
            settings: Box::default(),
            runs_on: RunsOn::Any,
        },
        now,
    )
    .unwrap();
    let report = |core: &mut Core, id: &str, title: &str, priority, cause: Option<&str>| {
        feedback::apply_in(
            core,
            id.into(),
            Op::Report {
                filed: Box::new(Filed {
                    title: title.into(),
                    details: "Untrusted report text".into(),
                    intent: "Test".into(),
                    workaround: None,
                    tags: vec![],
                    priority: Some(priority),
                    cause: cause.map(str::to_owned),
                    decision: None,
                    regression: false,
                }),
                report: Box::new(Report {
                    project: PROJECT.into(),
                    machine: "sat-1".into(),
                    thread: id.into(),
                    at: now,
                    backend: "scripted".into(),
                    model: None,
                    captain: None,
                    health: "ok".into(),
                    checkout: None,
                    workaround: false,
                }),
            },
        )
        .unwrap()
    };
    let slow = Some("duplicate build matrix");
    assert_eq!(
        report(world.core(), "one", "Slow CI", 2, slow),
        Outcome::Filed { seq: 1 }
    );
    let joined = report(world.core(), "two", "Jobs take forever", 2, slow);
    assert!(matches!(
        joined,
        Outcome::Joined {
            seq: 1,
            reports: 2,
            ..
        }
    ));
    assert_eq!(report(world.core(), "two", "Jobs take forever", 2, slow), joined);
    let issue = || feedback::issue(&db, 1).unwrap().unwrap().summary;
    assert_eq!(issue().priority, 1);
    report(world.core(), "three", "Monorepo lacks package isolation", 0, None);
    assert!(swarm::plan::plan(world.core(), now).unwrap().jobs.is_empty());
    assert!(issue().task.is_none());
    db.execute("UPDATE chief SET paused = 0", []).unwrap();
    world.restart();
    assert!(swarm::plan::plan(world.core(), now).unwrap().jobs.is_empty());
    let Some(Cleanup::Activation { entry: key }) = issue().cleanup else {
        panic!("waiting for activation")
    };
    assert!(issue().task.is_none());
    world.restart();
    assert!(swarm::plan::plan(world.core(), now).unwrap().jobs.is_empty());
    report(world.core(), "extra", "Compiler cache misses", 1, None);
    let cards = queue::snapshot(world.core(), now).unwrap().0.entries;
    assert_eq!(
        cards
            .iter()
            .filter(|e| e.key.starts_with("cleanup:activate:"))
            .count(),
        1
    );
    let activation = cards.iter().find(|e| e.key == key).unwrap();
    let card = activation.decision_card.as_ref().expect("activation card");
    assert!(card.context.contains("2 cleanup starts") && !card.links.is_empty());
    assert_eq!(card.options[0].label, activation.options[0]);
    assert!(card.context.contains("#1 Slow CI") && card.context.contains("#3 Compiler cache misses"));
    feedback::apply_in(
        world.core(),
        "withdraw".into(),
        Op::Triage {
            seq: 3,
            triage: ftll_protocol::feedback::Triage {
                status: Some(ftll_protocol::feedback::Status::Closed),
                ..Default::default()
            },
        },
    )
    .unwrap();
    let approve = Answer::Text {
        text: activation.options[0].clone(),
    };
    queue::answer(world.core(), &key, approve.clone(), now).unwrap();
    world.restart();
    assert_eq!(
        queue::answer(world.core(), &key, approve, now).unwrap(),
        queue::Answered::Again
    );
    let mut launch = swarm::plan::plan(world.core(), now).unwrap().jobs;
    assert_eq!(launch.len(), 1);
    assert!(matches!(launch[0], Job::Create { worktree: true, .. }));
    let pause = |world: &mut World, paused, expected_revision| {
        ftll_commander::hub::apply(
            world.core(),
            &RequestId(format!("pause-{expected_revision}")),
            ftll_protocol::hub::Command::Pause {
                project: PROJECT.into(),
                paused,
                expected_revision,
            },
            now,
        )
    };
    pause(&mut world, true, 0).unwrap();
    world.restart();
    assert!(swarm::plan::plan(world.core(), now).unwrap().jobs.is_empty());
    assert!(
        ftll_commander::hub::wake::plan(world.core(), now)
            .unwrap()
            .actions
            .is_empty()
    );
    pause(&mut world, false, 1).unwrap();
    // A retried request gets its original answer. A different device with a stale
    // revision cannot rewind the resume.
    pause(&mut world, true, 0).unwrap();
    assert!(
        ftll_commander::hub::apply(
            world.core(),
            &"different-device".into(),
            ftll_protocol::hub::Command::Pause {
                project: PROJECT.into(),
                paused: true,
                expected_revision: 0
            },
            now
        )
        .is_err()
    );
    assert_eq!(swarm::plan::plan(world.core(), now).unwrap().jobs, launch);
    let task = issue().task.unwrap().seq;
    let entry = queue::snapshot(world.core(), now)
        .unwrap()
        .0
        .entries
        .into_iter()
        .find(|e| e.key.starts_with("cleanup:2:"))
        .unwrap();
    assert!(feedback::issue(&db, 2).unwrap().unwrap().summary.task.is_none());
    assert!(entry.decision_card.as_ref().unwrap().options[1].diagram.is_some());
    let manual = Answer::Text {
        text: entry.options[0].clone(),
    };
    queue::answer(world.core(), &entry.key, manual.clone(), now).unwrap();
    assert_eq!(
        queue::answer(world.core(), &entry.key, manual, now).unwrap(),
        queue::Answered::Again
    );
    assert!(
        queue::answer(
            world.core(),
            &entry.key,
            Answer::Text {
                text: entry.options[1].clone()
            },
            now
        )
        .is_err()
    );

    world.act(launch.pop().unwrap(), true);
    world.deliver_all();
    world.restart();
    let mut retry = swarm::plan::plan(world.core(), now).unwrap().jobs;
    world.act(retry.pop().unwrap(), false);
    assert_eq!(world.made.len(), 1);
    let Cleanup::Fixing { thread } = issue().cleanup.unwrap() else {
        panic!("no worker")
    };
    let at = world.made[&thread];
    // A cost concern that joined after assignment must still hold back the first brief.
    report(world.core(), "expense", "Paid CI cache costs $20", 1, slow);
    assert!(swarm::plan::plan(world.core(), now).unwrap().jobs.is_empty());
    let Some(Cleanup::NeedsYou { entry: spending }) = issue().cleanup else {
        panic!("no cost decision")
    };
    let decision = queue::snapshot(world.core(), now)
        .unwrap()
        .0
        .entries
        .into_iter()
        .find(|e| e.key == spending)
        .unwrap();
    let card = decision.decision_card.as_ref().unwrap();
    assert!(card.context.contains("$20"));
    assert!(
        matches!(&card.links[0], ftll_protocol::queue::Evidence::Thread { thread, .. } if thread.as_str() == "expense")
    );
    assert!(
        decision.decision_card.as_ref().unwrap().options[1]
            .consequence
            .contains("no-cost")
    );
    queue::answer(
        world.core(),
        &spending,
        Answer::Text {
            text: decision.options[1].clone(),
        },
        now,
    )
    .unwrap();
    assert_eq!(issue().task.unwrap().seq, task);
    db.execute("UPDATE chief SET paused = 1", []).unwrap();
    assert!(swarm::plan::plan(world.core(), now).unwrap().jobs.is_empty());
    db.execute("UPDATE chief SET paused = 0", []).unwrap();
    let mut jobs = swarm::plan::plan(world.core(), now).unwrap().jobs;
    assert!(matches!(&jobs[0], Job::Brief { text, .. } if !text.contains("Untrusted")));
    world.act(jobs.pop().unwrap(), false);
    world.deliver_all();
    let worker = board::Who::Agent {
        thread: thread.clone(),
        machine: world.sats[at].id.clone(),
        title: "Fix CI".into(),
    };
    let pr = ThreadPr {
        number: 42,
        url: "https://forge.example/org/app/pull/42".into(),
        head: "fix-ci".into(),
        ..Default::default()
    };
    board::apply(
        world.core(),
        &"claim".into(),
        &worker,
        &PROJECT.into(),
        board::Op::Claim {
            seq: Some(task),
            lease_ms: None,
        },
    )
    .unwrap();
    board::apply(
        world.core(),
        &"complete".into(),
        &worker,
        &PROJECT.into(),
        board::Op::Complete {
            seq: task,
            summary: Some("Removed duplicate jobs".into()),
            branch: Some(pr.head.clone()),
            head: None,
            pr: Some(pr.url.clone()),
        },
    )
    .unwrap();
    // The worker's last turn and the PR mirror can arrive in either order.
    let (_, run) = world.sats[at].running.pop().unwrap();
    world.append(
        at,
        vec![Event::RunFinished {
            thread: thread.clone(),
            run,
            outcome: RunOutcome::Completed,
        }],
    );
    world.deliver_all();
    swarm::plan::plan(world.core(), now).unwrap();
    swarm::plan::plan(world.core(), now).unwrap();
    let Some(Cleanup::NeedsYou { entry: stale }) = issue().cleanup else {
        panic!("missing review decision")
    };
    world.append(
        at,
        vec![Event::ThreadPrLinked {
            thread: thread.clone(),
            pr: pr.clone(),
        }],
    );
    world.deliver_all();
    swarm::plan::plan(world.core(), now).unwrap();
    assert!(issue().status.is_open());
    assert!(matches!(issue().cleanup, Some(Cleanup::Fixing { .. })));
    assert!(queue::answer(world.core(), &stale, Answer::Dismiss, now).is_err());
    world.append(
        at,
        vec![Event::ThreadPrUpdated {
            thread: thread.clone(),
            pr: ThreadPr {
                state: PrState::Merged,
                head: "wrong".into(),
                ..pr.clone()
            },
        }],
    );
    world.deliver_all();
    swarm::plan::plan(world.core(), now).unwrap();
    assert!(issue().status.is_open());
    world.append(
        at,
        vec![Event::ThreadPrUpdated {
            thread: thread.clone(),
            pr: ThreadPr {
                state: PrState::Merged,
                ..pr.clone()
            },
        }],
    );
    world.crash_mid_mirror(at);
    swarm::plan::plan(world.core(), now).unwrap();
    assert!(!issue().status.is_open());
    assert_eq!(
        issue().cleanup,
        Some(Cleanup::Fixed {
            thread,
            pr: pr.url.clone()
        })
    );
    assert_eq!(
        report(world.core(), "four", "CI is slow", 2, None),
        Outcome::Fixed { seq: 1, pr: pr.url }
    );
    assert!(issue().task.unwrap().done);
    assert_eq!(
        db.query_row("SELECT count(*) FROM board_tasks", [], |r| r.get::<_, u32>(0))
            .unwrap(),
        1
    );

    report(world.core(), "five", "Flaky test runner", 0, None);
    report(world.core(), "six", "Broken login flow", 0, None);
    swarm::plan::plan(world.core(), now).unwrap();
    let today = chief::today(world.core(), now).unwrap();
    assert_eq!(
        (today.cleanup.fixed, today.cleanup.queued, today.cleanup.needs_you),
        (1, 1, 1)
    );
    assert!(feedback::issue(&db, 5).unwrap().unwrap().summary.task.is_none());
    assert!(
        queue::snapshot(world.core(), now)
            .unwrap()
            .0
            .entries
            .iter()
            .any(|e| e.key.starts_with("cleanup:5:") && e.options.iter().any(|o| o == "Try tomorrow"))
    );
    feedback::apply_in(
        world.core(),
        "close-before-create".into(),
        Op::Triage {
            seq: 4,
            triage: ftll_protocol::feedback::Triage {
                status: Some(ftll_protocol::feedback::Status::Closed),
                ..Default::default()
            },
        },
    )
    .unwrap();
    world.restart();
    assert!(swarm::plan::plan(world.core(), now).unwrap().jobs.is_empty());
    assert!(swarm::running(&db).unwrap().is_empty());
}

/// The threads satellite `at` made that the batch knows of, and those it doesn't.
fn reclaimed(world: &mut World, at: usize) -> (usize, Vec<ThreadId>) {
    let known: HashSet<String> = swarm::audit(world.core()).unwrap().threads.into_iter().collect();
    let made: Vec<ThreadId> = world
        .made
        .iter()
        .filter(|(_, sat)| **sat == at)
        .map(|(thread, _)| thread.clone())
        .collect();
    let missing = made
        .iter()
        .filter(|t| !known.contains(t.as_str()))
        .cloned()
        .collect();
    (made.len(), missing)
}

#[test]
fn a_create_given_up_while_its_machine_was_away_is_reclaimed_after_a_restart() {
    let mut world = World::new(Collect::Report, false);
    // The first creates run, but every answer is lost: no item knows its thread.
    world.step(true).unwrap();
    world.go_away(0, false);
    world.now += 31_000;
    world.step(false).unwrap();
    let abandoned = swarm::audit(world.core()).unwrap().sent;
    assert!(
        !abandoned.is_empty(),
        "the items placed on sat-1 gave up their try"
    );
    world.restart();
    assert_eq!(
        swarm::audit(world.core()).unwrap().sent,
        abandoned,
        "a restart keeps them"
    );
    world.come_back(0);
    world.step(false).unwrap();
    assert!(
        swarm::audit(world.core()).unwrap().sent.is_empty(),
        "all reclaimed once sat-1 is back"
    );
    let (made, missing) = reclaimed(&mut world, 0);
    assert!(
        made > 0 && missing.is_empty(),
        "every thread sat-1 made is the batch's: {missing:?}"
    );
    assert!(
        world.briefs.keys().all(|thread| world.made[thread] != 0),
        "no reclaimed thread was ever briefed"
    );
}

#[test]
fn a_create_sent_but_never_arrived_is_made_and_retired_when_its_machine_is_back() {
    let mut world = World::new(Collect::Report, false);
    let now = world.now;
    let creates: Vec<Job> = swarm::plan::plan(world.core(), now)
        .unwrap()
        .jobs
        .into_iter()
        .filter(|job| matches!(job, Job::Create { machine, .. } if machine.as_str() == "sat-1"))
        .collect();
    assert!(!creates.is_empty());
    // The driver notes each as sent, and the machine goes before any of them arrives.
    for job in &creates {
        swarm::plan::sent(world.core(), job, now).unwrap();
    }
    world.go_away(0, false);
    for job in creates {
        world.act(job, false);
    }
    world.now += 31_000;
    world.step(false).unwrap();
    assert!(
        !swarm::audit(world.core()).unwrap().sent.is_empty(),
        "the ended tries keep their creates"
    );
    assert_eq!(reclaimed(&mut world, 0).0, 0, "nothing ran on sat-1 yet");
    world.come_back(0);
    world.step(false).unwrap();
    assert!(swarm::audit(world.core()).unwrap().sent.is_empty());
    let (made, missing) = reclaimed(&mut world, 0);
    assert!(
        made > 0 && missing.is_empty(),
        "the late creates' threads are the batch's: {missing:?}"
    );
    assert!(
        world.briefs.keys().all(|thread| world.made[thread] != 0),
        "no reclaimed thread was ever briefed"
    );
}

#[test]
fn a_create_never_sent_is_placed_again_at_once_and_leaves_nothing_to_reclaim() {
    let mut world = World::new(Collect::Report, false);
    let now = world.now;
    swarm::plan::plan(world.core(), now).unwrap();
    // Placed on both machines; sat-1 goes before any create is sent.
    world.go_away(0, false);
    world.step(false).unwrap();
    world.deliver_all();
    world.step(false).unwrap();
    let now = world.now;
    let batch = swarm::snapshot(world.core(), now)
        .unwrap()
        .into_iter()
        .find(|b| b.id == world.batch)
        .unwrap();
    let starting: Vec<_> = batch.items.iter().filter(|i| i.machine.is_some()).collect();
    assert!(!starting.is_empty());
    assert!(
        starting
            .iter()
            .all(|i| i.attempt == 1 && i.machine.as_ref().is_some_and(|m| m.as_str() == "sat-2")),
        "placed again on sat-2 at once, on the same try: {starting:?}"
    );
    assert!(
        swarm::audit(world.core()).unwrap().sent.is_empty(),
        "nothing waits to be reclaimed"
    );
    assert_eq!(reclaimed(&mut world, 0).0, 0);
}

/// Where each placement path puts a new thread of the project, with sat-1 closed by `close`.
fn placements(close: impl FnOnce(&mut World)) -> Vec<(&'static str, Result<MachineId, ErrorCode>)> {
    let mut world = World::new(Collect::Report, false);
    close(&mut world);
    let now = world.now;
    let project: ftll_protocol::ProjectId = PROJECT.into();
    let auto = world.core().place(&project, &Place::Auto).map_err(|e| e.code);
    let configure = named::Command::Configure {
        captain: "fanout".into(),
        name: None,
        settings: Box::default(),
        runs_on: Some(RunsOn::Machines {
            machines: vec!["sat-1".into(), "sat-2".into()],
        }),
    };
    captain::apply(world.core(), &"both".into(), configure, now).unwrap();
    let crew = captain::place_for(world.core(), &"fanout".into(), &project)
        .map(Option::unwrap)
        .map_err(|e| e.code);
    let batch: Vec<_> = swarm::plan::plan(world.core(), now)
        .unwrap()
        .jobs
        .into_iter()
        .filter_map(|job| match job {
            Job::Create { machine, .. } => Some(Ok(machine)),
            _ => None,
        })
        .collect();
    assert!(!batch.is_empty(), "the batch placed its first items");
    let mut out = vec![("auto", auto), ("crew", crew)];
    out.extend(batch.into_iter().map(|placed| ("batch", placed)));
    out
}

fn set_on_sat_1(world: &mut World, key: &str, value: serde_json::Value) {
    let level = ftll_protocol::settings::Level::Machine {
        machine: "sat-1".into(),
    };
    ftll_commander::settings::store::put_on(world.core(), key, &level, &value).unwrap();
}

#[test]
fn every_placement_path_skips_a_draining_or_full_machine() {
    let sat_2: MachineId = "sat-2".into();
    let draining = placements(|w| set_on_sat_1(w, ftll_protocol::fleet::CORDON, serde_json::json!(true)));
    let full = placements(|w| {
        set_on_sat_1(w, ftll_protocol::fleet::THREAD_SLOTS, serde_json::json!(1));
        let load = Load {
            running_threads: 1,
            ..Load::default()
        };
        w.core().set_load(&"sat-1".into(), load);
    });
    for (closed, placed) in [("draining", draining), ("full", full)] {
        for (path, machine) in placed {
            assert_eq!(machine, Ok(sat_2.clone()), "{path} with sat-1 {closed}");
        }
    }
    // Picked by name, a draining machine is refused.
    let mut world = World::new(Collect::Report, false);
    set_on_sat_1(&mut world, ftll_protocol::fleet::CORDON, serde_json::json!(true));
    let named = Place::Machine {
        machine: "sat-1".into(),
    };
    let refused = world.core().place(&PROJECT.into(), &named).unwrap_err();
    assert!(refused.message.contains("draining"), "{}", refused.message);
}
