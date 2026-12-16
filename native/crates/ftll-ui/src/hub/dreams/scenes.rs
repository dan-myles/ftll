//! Dream scenes (H8), on the swarm page's Memory tab: a dream running (`dreaming`), played from
//! its first file to its end through the same updates a commander sends (`motion-dream`), and
//! once it ended (`dream-settled`); one cut short at its cap (`dream-partial`); and the Dreams
//! list after a revert (`dream-reverted`).

use ftll_client::{Topic, Update};
use ftll_protocol::hub::dream::{
    Dreams, ProposedHabit, ProposedTask, Run, RunState, Step, StepState, Trigger,
};
use ftll_protocol::hub::{Hub, Hubs};
use ftll_protocol::{ProjectId, StreamItem};

use crate::app::State;
use crate::hub::memory::Pick;
use crate::motion::{Feed, Step as Beat};
use crate::scenes::SCENE_EPOCH;

const PROJECT: &str = "p-ftll";
const MINUTE: i64 = 60_000;

fn file(path: &str, state: StepState, before: u64, after: u64, writes: u32) -> Step {
    Step {
        path: path.into(),
        state,
        before,
        after,
        writes,
    }
}

fn inputs(state: StepState) -> Step {
    file(ftll_protocol::hub::dream::INPUTS, state, 0, 0, 0)
}

fn run(id: u64, state: RunState, steps: Vec<Step>) -> Run {
    Run {
        id,
        project: PROJECT.into(),
        trigger: Trigger::Nightly,
        state,
        thread: Some("t-dream".into()),
        machine: Some("this-mac".into()),
        model: None,
        started: SCENE_EPOCH - 3 * MINUTE,
        cap_at: SCENE_EPOCH + 17 * MINUTE,
        ended: (!state.live()).then_some(SCENE_EPOCH),
        summary: None,
        message: None,
        inputs: 14,
        steps,
        tasks: Vec::new(),
        habits: Vec::new(),
        reverted: None,
    }
}

/// The files a dream reaches, in order, and the revisions it leaves them at.
const FILES: &[(&str, u64, u64, u32)] = &[
    ("facts/build.md", 3, 4, 2),
    ("facts/opencode.md", 2, 3, 1),
    ("topics/hub.md", 1, 2, 1),
    ("MEMORY.md", 4, 5, 1),
];

/// The dream after `done` files, reading the next when `reading`.
fn moment(done: usize, reading: bool) -> Run {
    let mut steps = vec![inputs(if done == 0 && !reading {
        StepState::Reading
    } else {
        StepState::Done
    })];
    for (path, before, after, writes) in &FILES[..done] {
        steps.push(file(path, StepState::Done, *before, *after, *writes));
    }
    if reading && let Some((path, ..)) = FILES.get(done) {
        steps.push(file(path, StepState::Reading, 0, 0, 0));
    }
    run(7, RunState::Running, steps)
}

fn finished() -> Run {
    let mut run = moment(FILES.len(), false);
    run.state = RunState::Finished;
    run.ended = Some(SCENE_EPOCH);
    run.summary = Some(
        "Folded this week's journal into facts: the build moved to cargo and the swarm's wake loop is \
         documented in topics/hub.md."
            .into(),
    );
    run.tasks = vec![ProposedTask {
        seq: 41,
        title: "Pin the cargo toolchain".into(),
    }];
    run.habits = vec![ProposedHabit {
        id: 2,
        text: "Read facts/build.md before starting a build. It lists the flags this machine needs.".into(),
    }];
    run
}

fn older() -> Vec<Run> {
    let mut partial = run(
        6,
        RunState::Partial,
        vec![
            inputs(StepState::Done),
            file("facts/opencode.md", StepState::Done, 1, 2, 1),
        ],
    );
    partial.trigger = Trigger::Idle;
    partial.started = SCENE_EPOCH - 26 * 60 * MINUTE;
    partial.ended = Some(SCENE_EPOCH - 26 * 60 * MINUTE + 20 * MINUTE);
    partial.message = Some("It ran past its 20-minute cap. What it wrote is kept.".into());
    let mut failed = run(5, RunState::Failed, Vec::new());
    failed.trigger = Trigger::Manual;
    failed.inputs = 0;
    failed.started = SCENE_EPOCH - 3 * 24 * 60 * MINUTE;
    failed.ended = Some(SCENE_EPOCH - 3 * 24 * 60 * MINUTE + 10 * MINUTE);
    failed.message = Some("No machine with this project's checkout came online to dream on.".into());
    vec![partial, failed]
}

fn hubs_with(s: &State, runs: Vec<Run>) -> Update {
    let mut hub: Hub = s
        .store
        .hubs
        .get(&ProjectId::from(PROJECT))
        .cloned()
        .expect("the swarm page's hub");
    hub.dream = Dreams {
        runs,
        waiting: 0,
        ..Dreams::default()
    };
    Update::Stream {
        topic: Topic::Hub,
        item: StreamItem::Hub(Box::new(Hubs {
            hubs: vec![hub],
            ..Hubs::default()
        })),
    }
}

/// The Memory tab on its rules, with `runs` on the swarm.
fn memory(s: &mut State, runs: Vec<Run>) {
    crate::hub::memory::scenes::rules(s);
    let update = hubs_with(s, runs);
    s.apply(update);
    // The visit begins once the dreams are known, as the tab opening does.
    s.dreams_visit(&PROJECT.into());
    s.hub.memory.pick = Pick::Dreams;
}

/// A dream running: its inputs read, two files revised, the third being rewritten.
pub fn dreaming(s: &mut State) {
    let mut runs = vec![moment(2, true)];
    runs.extend(older());
    memory(s, runs);
}

/// A dream from its first file to its end, fed as a commander sends it.
pub fn motion(s: &mut State) {
    let mut start = vec![moment(0, false)];
    // The journal count arrives with the first completed step.
    start[0].inputs = 0;
    start.extend(older());
    memory(s, start);
    s.hub.memory.pick = Pick::default();
    let at = |done: usize, reading: bool| {
        let mut runs = vec![moment(done, reading)];
        runs.extend(older());
        runs
    };
    let mut beats = vec![(0.6, at(0, true))];
    for done in 1..=FILES.len() {
        beats.push((0.6 + 0.8 * done as f64, at(done, done < FILES.len())));
    }
    let mut end = vec![finished()];
    end.extend(older());
    beats.push((0.6 + 0.8 * FILES.len() as f64 + 0.5, end));
    let steps = beats
        .into_iter()
        .map(|(at, runs)| (at, Beat::update(hubs_with(s, runs))))
        .collect();
    s.motion.play(Feed::new(steps));
}

/// Watch the same run on the full Dreams tab.
pub fn progress(s: &mut State) {
    motion(s);
    s.hub.memory.pick = Pick::Dreams;
}

/// The dream just ended: the band holds still, every revision settled, its proposals named.
pub fn settled(s: &mut State) {
    let mut runs = vec![finished()];
    runs.extend(older());
    memory(s, runs);
}

/// A dream cut short at its cap: what it wrote is kept.
pub fn partial(s: &mut State) {
    let mut cut = moment(2, true);
    cut.state = RunState::Partial;
    cut.trigger = Trigger::Idle;
    cut.started = SCENE_EPOCH - 20 * MINUTE;
    cut.cap_at = SCENE_EPOCH;
    cut.ended = Some(SCENE_EPOCH);
    cut.message = Some("Two revisions were saved before the run stopped.".into());
    let mut runs = vec![cut];
    runs.extend(older());
    memory(s, runs);
}

/// The Dreams list after the latest dream was reverted: every run, with what each did.
pub fn reverted(s: &mut State) {
    let mut back = finished();
    back.state = RunState::Reverted;
    back.reverted = Some(SCENE_EPOCH - 2 * MINUTE);
    back.started = SCENE_EPOCH - 43 * MINUTE;
    back.cap_at = back.started + 20 * MINUTE;
    back.ended = Some(SCENE_EPOCH - 40 * MINUTE);
    let mut runs = vec![back];
    runs.extend(older());
    memory(s, runs);
}
