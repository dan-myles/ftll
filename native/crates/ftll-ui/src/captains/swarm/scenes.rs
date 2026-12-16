//! Batch scenes: the card filling in and settling (A1's `motion-batch` and `batch-settled`, now
//! fed real batches through the hub stream), the batch view running and settled, and the start
//! sheet. The batch is one ask over twelve crates, four at a time, on two machines.

use ftll_client::{Topic, Update};
use ftll_protocol::StreamItem;
use ftll_protocol::hub::Hubs;
use ftll_protocol::swarm::{Batch, BatchId, BatchState, Collect, Item, ItemState, Owner, Retry};
use rune::TextEdit;

use crate::app::State;
use crate::motion::{Feed, Step};
use crate::scenes::SCENE_EPOCH;

const PROJECT: &str = "p-ftll";
pub const BATCH: &str = "batch-edition-2024";
const TITLE: &str = "Move crates to edition 2024";
const PARALLEL: usize = 4;

/// Each agent: the crate it moves, where it runs, how long it takes (scene seconds), and how it
/// ends.
const AGENTS: &[(&str, &str, f64, ItemState)] = &[
    ("ftll-protocol", "studio", 1.0, ItemState::Done),
    ("ftll-client", "this-mac", 1.5, ItemState::Done),
    ("ftll-store", "studio", 0.9, ItemState::Done),
    ("ftll-link", "this-mac", 1.2, ItemState::Failed),
    ("ftll-mcp", "studio", 0.8, ItemState::Done),
    ("ftll-backend", "this-mac", 1.1, ItemState::Done),
    ("ftll-opencode", "studio", 1.3, ItemState::Done),
    ("ftll-satellite", "this-mac", 0.9, ItemState::Done),
    ("ftll-commander", "studio", 1.4, ItemState::Done),
    ("ftll-design", "this-mac", 0.7, ItemState::Done),
    ("ftll-ui", "studio", 1.2, ItemState::Done),
    ("ftll-keychain", "this-mac", 0.6, ItemState::Done),
];

/// Scene seconds as the batch's own clock: the whole batch took 4m 12s.
const SCALE: f64 = 63_000.0;

/// When each agent starts and lands: four at a time, the next taking the first slot that frees.
fn timeline() -> Vec<(f64, f64)> {
    let mut slots = [0.0f64; PARALLEL];
    AGENTS
        .iter()
        .enumerate()
        .map(|(i, (_, _, takes, _))| {
            let slot = (0..PARALLEL)
                .min_by(|a, b| slots[*a].total_cmp(&slots[*b]))
                .unwrap_or(0);
            let stagger = if i < PARALLEL { 0.1 + 0.08 * i as f64 } else { 0.0 };
            let start = slots[slot].max(stagger);
            let end = start + takes;
            slots[slot] = end;
            (start, end)
        })
        .collect()
}

fn at(t: f64) -> i64 {
    SCENE_EPOCH - 252_000 + (t * SCALE) as i64
}

/// The batch `t` scene seconds in.
pub fn batch_at(owner: Owner, t: f64) -> Batch {
    let times = timeline();
    let items: Vec<Item> = AGENTS
        .iter()
        .zip(&times)
        .map(|((key, machine, _, ends), (start, end))| {
            let state = if t >= *end {
                *ends
            } else if t >= *start {
                ItemState::Running
            } else {
                ItemState::Queued
            };
            Item {
                project: PROJECT.into(),
                key: (*key).into(),
                model: None,
                state,
                attempt: if *key == "ftll-link" && state.settled() {
                    2
                } else {
                    1
                },
                machine: (state != ItemState::Queued).then(|| (*machine).into()),
                thread: (state != ItemState::Queued).then(|| format!("t-{key}").as_str().into()),
                started_at: (state != ItemState::Queued).then(|| at(*start)),
                ended_at: state.settled().then(|| at(*end)),
                note: (state == ItemState::Failed).then(|| "its agent's turn failed both times".into()),
                answer: (state == ItemState::Done)
                    .then(|| format!("Moved {key} to edition 2024; cargo test passes.")),
            }
        })
        .collect();
    let settled = items.iter().all(|i| i.state.settled());
    let last = times.iter().map(|(_, end)| *end).fold(0.0, f64::max);
    Batch {
        id: BATCH.into(),
        project: PROJECT.into(),
        owner,
        title: TITLE.into(),
        by: "user".into(),
        state: if settled {
            BatchState::Done
        } else {
            BatchState::Running
        },
        max_parallel: PARALLEL as u32,
        retry: Retry::default(),
        collect: Collect::Report,
        models: Vec::new(),
        items,
        created_at: at(0.0),
        ended_at: settled.then(|| at(last)),
        report: settled,
    }
}

/// When the last agent lands.
fn ends() -> f64 {
    timeline().iter().map(|(_, end)| *end).fold(0.0, f64::max)
}

fn hubs_with(s: &State, batch: Batch) -> Update {
    let hubs = Hubs {
        batches: vec![batch],
        ..s.store.hubs.clone()
    };
    Update::Stream {
        topic: Topic::Hub,
        item: StreamItem::Hub(Box::new(hubs)),
    }
}

/// The project swarm's page, its batch filling in as agents land, then settling.
pub fn motion(s: &mut State) {
    crate::hub::scenes::page(s);
    let first = hubs_with(s, batch_at(Owner::Project, 0.0));
    s.apply(first);
    let times = timeline();
    let mut moments: Vec<f64> = times.iter().flat_map(|(a, b)| [*a, *b]).collect();
    moments.sort_by(f64::total_cmp);
    moments.dedup();
    let steps = moments
        .into_iter()
        .map(|t| (t, Step::update(hubs_with(s, batch_at(Owner::Project, t)))))
        .collect();
    s.motion.play(Feed::new(steps));
}

/// Several completions can share one hub update when a satellite reconnects.
pub fn catch_up(s: &mut State) {
    crate::hub::scenes::page(s);
    s.apply(hubs_with(s, batch_at(Owner::Project, 1.7)));
    s.motion.play(Feed::new(
        [(0.4, 2.4), (0.9, 2.9), (1.4, ends())]
            .into_iter()
            .map(|(at, t)| (at, Step::update(hubs_with(s, batch_at(Owner::Project, t)))))
            .collect(),
    ));
}

/// The batch once every agent has landed.
pub fn settled(s: &mut State) {
    crate::hub::scenes::page(s);
    let update = hubs_with(s, batch_at(Owner::Project, ends() + 1.0));
    s.apply(update);
}

fn named() -> Owner {
    Owner::Named {
        captain: crate::captains::scenes::ID.into(),
    }
}

/// The named swarm's page with its batch open, part way: some landed, four at work, one waiting
/// on you, the rest queued.
pub fn view(s: &mut State) {
    crate::captains::scenes::page(s);
    crate::machines::scenes::with_fleet(s, crate::machines::scenes::fleet());
    let mut batch = batch_at(named(), 2.2);
    if let Some(item) = batch.items.iter_mut().find(|i| i.state == ItemState::Running) {
        item.state = ItemState::Waiting;
    }
    let mut hubs = s.store.hubs.clone();
    hubs.captains[0].name = "Rust upgrades".into();
    hubs.captains[0].settings.goal = Some("Move the workspace to Rust edition 2024".into());
    hubs.captains[0].runs_on = ftll_protocol::captain::RunsOn::Any;
    hubs.batches = vec![batch];
    s.apply(Update::Stream {
        topic: Topic::Hub,
        item: StreamItem::Hub(Box::new(hubs)),
    });
    s.open_batch(BatchId(BATCH.into()));
}

/// The batch settled, its report read.
pub fn view_settled(s: &mut State) {
    crate::captains::scenes::page(s);
    let batch = batch_at(named(), ends() + 1.0);
    let report = format!(
        "# {TITLE}\n\n{} · 4m 12s\n\n## ftll-protocol · done\n\non studio · thread t-ftll-protocol\n\nMoved \
         ftll-protocol to edition 2024; cargo test passes.\n\n## ftll-link · failed\n\non this-mac · try 2\n\n\
         its agent's turn failed both times\n",
        batch.rollup().words()
    );
    let update = hubs_with(s, batch);
    s.apply(update);
    s.hub.batches.report = Some((BATCH.into(), report));
    s.open_batch(BatchId(BATCH.into()));
}

/// The start sheet over the named swarm's page, filled in.
pub fn review(s: &mut State) {
    start(s);
    s.start_collect(Collect::Review);
}

pub fn start(s: &mut State) {
    crate::captains::scenes::page(s);
    s.start_batch(None);
    if let Some(start) = s.hub.batches.start.as_mut() {
        start.advanced = true;
        start.title = TextEdit::new(TITLE);
        start.brief = TextEdit::new("Move {key} to edition 2024 and fix what breaks");
        start.items = TextEdit::new("ftll-store, ftll-link, ftll-mcp, ftll-ui, ftll-client");
    }
}

/// A named swarm spanning the home project and a second repository.
pub fn repositories(s: &mut State) {
    crate::swarms::scenes::list(s);
    let Some(other) = s
        .store
        .shell
        .projects
        .iter()
        .find(|p| p.name == "website")
        .map(|p| p.id.clone())
    else {
        return;
    };
    let mut hubs = s.store.hubs.clone();
    let lead = &mut hubs.captains[0];
    lead.repositories = vec![other.clone()];
    lead.repository_revision = 1;
    lead.name = "Rust upgrades".into();
    lead.runs_on = ftll_protocol::captain::RunsOn::Any;
    s.apply(Update::Stream {
        topic: Topic::Hub,
        item: StreamItem::Hub(Box::new(hubs)),
    });
    s.start_batch(Some((PROJECT.into(), named())));
    if let Some(start) = &mut s.hub.batches.start {
        start.repositories.push(other);
        start.title = TextEdit::new("Rust toolchain upgrade");
        start.brief = TextEdit::new(
            "Update the toolchain to the latest stable Rust release. Run the tests and open a pull request if they pass.",
        );
        start.parallel = 6;
    }
}

/// Each completed item and its newly queued reviewer arrive in the same hub update.
pub fn review_results(s: &mut State) {
    crate::captains::scenes::page(s);
    s.outbox = Some(std::sync::Arc::new(crate::scenes::motion::Asked::default()));
    let mut batch = batch_at(named(), 0.5);
    batch.items.truncate(2);
    batch.collect = Collect::Review;
    batch.max_parallel = 2;
    s.apply(hubs_with(s, batch.clone()));
    s.open_batch(batch.id.clone());

    let mut steps = Vec::new();
    for (i, t) in [(0, 0.45), (1, 1.05)] {
        let item = &mut batch.items[i];
        item.state = ItemState::Done;
        item.ended_at = Some(at(t));
        item.answer = Some("Updated the edition and ran the crate tests.".into());
        let reviewer = Item {
            project: item.project.clone(),
            key: format!("Review #{} · {}", i + 1, item.key),
            state: ItemState::Queued,
            attempt: 1,
            machine: None,
            thread: None,
            model: None,
            started_at: None,
            ended_at: None,
            note: None,
            answer: None,
        };
        batch.items.push(reviewer);
        steps.push((t, Step::update(hubs_with(s, batch.clone()))));
        let reviewer = &mut batch.items[i + 2];
        reviewer.state = ItemState::Running;
        reviewer.machine = Some("studio".into());
        reviewer.thread = Some(format!("review-{i}").as_str().into());
        reviewer.started_at = Some(at(t + 0.25));
        steps.push((t + 0.25, Step::update(hubs_with(s, batch.clone()))));
    }
    for (i, t) in [(2, 1.9), (3, 2.5)] {
        let item = &mut batch.items[i];
        item.state = ItemState::Done;
        item.answer = Some("Checked the manifest and test output. No findings.".into());
        item.ended_at = Some(at(t));
        if batch.items.iter().all(|i| i.state.settled()) {
            batch.state = BatchState::Done;
            batch.ended_at = Some(at(t));
            batch.report = true;
        }
        steps.push((t, Step::update(hubs_with(s, batch.clone()))));
    }
    steps.push((
        2.9,
        Step::Answer(|s| {
            let (request, id) = s.hub.batches.asked.clone()?;
            let batch = s.batch(&id)?;
            let mut text = format!("# {TITLE}\n\n{}\n", batch.rollup().words());
            for i in [0, 2, 1, 3] {
                let item = batch.items.get(i)?;
                text.push_str(&format!(
                    "\n## {} · done\n\n{}\n",
                    item.key,
                    item.answer.as_ref()?
                ));
            }
            Some(Update::Replied {
                request,
                reply: ftll_protocol::Reply::Swarm(ftll_protocol::swarm::Reply::Report { batch: id, text }),
            })
        }),
    ));
    s.motion.play(Feed::new(steps));
}
