//! Swarm scenes: a live swarm's page (its overview beside the orchestrator's chat), the same swarm
//! stopped by its circuit breaker and waiting on you, and the sidebar with the swarm's row while
//! an ordinary thread is open.

use ftll_client::{Topic, Update};
use ftll_protocol::hub::{
    Alert, AlertKind, Hub, HubState, Hubs, InboxEvent, InboxKind, Settings, Wake, WakeState, Worker, inbox,
};
use ftll_protocol::{
    ItemStatus, Run, RunStatus, Seq, StreamItem, Thread, ThreadId, ThreadSnapshot, ThreadStatus, TurnItem,
    TurnItemBody,
};

use crate::app::State;
use crate::scenes::SCENE_EPOCH;

const PROJECT: &str = "p-ftll";
const PM: &str = "t-pm";

fn worker(id: &str, title: &str, machine: &str, status: ThreadStatus) -> Worker {
    Worker {
        thread: id.into(),
        title: title.into(),
        machine: Some(machine.into()),
        status,
    }
}

fn wake(id: u64, summaries: &[&str], source: &str, state: WakeState) -> Wake {
    Wake {
        id,
        at: SCENE_EPOCH - i64::try_from(id).unwrap_or_default() * 7 * 60_000,
        thread: PM.into(),
        events: u32::try_from(summaries.len()).unwrap_or_default(),
        sources: vec![source.into()],
        state,
        rotation: false,
        summaries: summaries.iter().map(|s| (*s).to_owned()).collect(),
    }
}

/// The swarm every scene starts from: working, two agents out, one done.
pub(crate) fn hub() -> Hub {
    Hub {
        project: PROJECT.into(),
        enabled: true,
        paused: false,
        pause_revision: 0,
        state: HubState::Working,
        settings: Settings {
            goal: Some("Ship the protocol split and event log".into()),
            ..Settings::default()
        },
        pm: Some(PM.into()),
        machine: Some("this-mac".into()),
        model: Some("opencode/big-pickle".into()),
        turns: 12,
        session_started_at: SCENE_EPOCH - 3 * 3_600_000,
        sessions: vec![PM.into()],
        pending: vec![InboxEvent {
            id: 9,
            kind: InboxKind::ThreadCompleted,
            thread: Some("t-sqlite".into()),
            machine: Some("studio".into()),
            summary: "Event log in SQLite finished on studio".into(),
            at: SCENE_EPOCH - 4_000,
        }],
        wakes: vec![
            wake(
                1,
                &["Split the protocol into modules finished on studio"],
                "t-proto",
                WakeState::Sent,
            ),
            wake(
                2,
                &[
                    "Event log in SQLite finished on studio",
                    "Stream replies into the transcript failed on this-mac",
                ],
                "t-sqlite",
                WakeState::Done,
            ),
            wake(4, &["You asked it to look"], "t-proto", WakeState::Done),
        ],
        workers: vec![
            worker(
                "t-stream",
                "Stream replies into the transcript",
                "this-mac",
                ThreadStatus::Running,
            ),
            worker("t-sqlite", "Event log in SQLite", "studio", ThreadStatus::Idle),
            worker(
                "t-proto",
                "Split the protocol into modules",
                "studio",
                ThreadStatus::NeedsApproval,
            ),
        ],
        alert: None,
        // Memory (H2)
        memory: Default::default(),
        // Board
        board: Default::default(),
        // Artifacts (H5)
        artifacts: Default::default(),
        // Dreaming (H8)
        dream: Default::default(),
        // Hub finish (H11)
        rank: None,
        metrics: ftll_protocol::hub::Metrics {
            wakes_day: 14,
            finished_day: 9,
            failed_day: 1,
            tasks_open: 6,
            tasks_done: 11,
            usage: vec![
                ftll_protocol::hub::RoleUsage {
                    role: Some(ftll_protocol::hub::UsageRole::Orchestrator),
                    runs: 12,
                    input: 412_000,
                    output: 18_400,
                    cost: 1.38,
                },
                ftll_protocol::hub::RoleUsage {
                    role: Some(ftll_protocol::hub::UsageRole::Worker),
                    runs: 23,
                    input: 2_940_000,
                    output: 121_000,
                    cost: 6.71,
                },
                ftll_protocol::hub::RoleUsage {
                    role: Some(ftll_protocol::hub::UsageRole::Dream),
                    runs: 1,
                    input: 88_000,
                    output: 3_100,
                    cost: 0.0,
                },
            ],
        },
    }
}

pub(crate) fn with_hubs(s: &mut State, hubs: Vec<Hub>) {
    s.apply(Update::Stream {
        topic: Topic::Hub,
        item: StreamItem::Hub(Box::new(Hubs {
            hubs,
            ..Hubs::default()
        })),
    });
}

/// The commander's word that an agent started each of `threads` (S5), as live shell events
/// after what the shell holds.
pub(crate) fn launched<'a>(s: &mut State, threads: impl IntoIterator<Item = &'a ThreadId>) {
    for thread in threads {
        let seq = ftll_protocol::Seq(s.store.shell.seq.map_or(1, |seq| seq.0 + 1));
        s.apply(Update::Stream {
            topic: Topic::Shell,
            item: StreamItem::Event(ftll_protocol::EventRecord {
                seq,
                at: SCENE_EPOCH,
                event: ftll_protocol::Event::ThreadLaunched {
                    thread: thread.clone(),
                },
            }),
        });
    }
}

pub(crate) fn pm_thread() -> Thread {
    let mut thread = crate::scenes::scene_thread(PM, PROJECT, "ftll swarm", ThreadStatus::Running);
    thread.machine = Some("this-mac".into());
    thread
}

fn item(id: &str, ordinal: u64, run: &str, body: TurnItemBody) -> TurnItem {
    TurnItem {
        id: id.into(),
        thread: PM.into(),
        run: Some(run.into()),
        ordinal,
        status: ItemStatus::Completed,
        body,
        parent: None,
        started_at: Some(SCENE_EPOCH - 7 * 60_000),
        ended_at: None,
    }
}

/// The orchestrator's chat: the user's ask, its plan, then a wake and its answer.
fn chat(s: &mut State) {
    let items = vec![
        item(
            "h1",
            0,
            "r1",
            TurnItemBody::UserMessage {
                text: "Split the hub work across the machines and keep me posted.".into(),
                attachments: Vec::new(),
            },
        ),
        item(
            "h2",
            1,
            "r1",
            TurnItemBody::AssistantMessage {
                text: "Three workers are out: the transcript stream on this Mac, the event log and the \
                       protocol split on studio. I'll check each one as it finishes."
                    .into(),
                streaming: false,
            },
        ),
        // Hub finish (H11): a turn a worker's finish started, handled without the user: "For me"
        // folds it into its wake's card.
        item(
            "hb1",
            2,
            "rb",
            TurnItemBody::UserMessage {
                text: format!(
                    "{} events=\"1\">\n{}{}\nRead what you need with ftll_thread (read, wait), then decide what happens next.",
                    inbox::WAKE_OPEN,
                    inbox::wake_line(
                        InboxKind::ThreadCompleted,
                        "Event log in SQLite finished on studio",
                        "thread t-sqlite; its last message: \"Done, 14 tests pass.\"",
                    ),
                    inbox::WAKE_CLOSE,
                ),
                attachments: Vec::new(),
            },
        ),
        item(
            "hb2",
            3,
            "rb",
            TurnItemBody::Tool {
                name: "ftll_thread".into(),
                input: serde_json::json!({ "action": "read", "thread": "t-sqlite" }),
                output: Some("Done, 14 tests pass.".into()),
                images: Vec::new(),
                metadata: serde_json::Value::Null,
            },
        ),
        item(
            "hb3",
            4,
            "rb",
            TurnItemBody::AssistantMessage {
                text: "The event log landed with its tests passing. Task #2 is in review.".into(),
                streaming: false,
            },
        ),
        item(
            "h3",
            5,
            "r2",
            TurnItemBody::UserMessage {
                text: format!(
                    "{} events=\"1\">\n{}{}\nRead what you need with ftll_thread (read, wait), then decide what happens next.",
                    inbox::WAKE_OPEN,
                    inbox::wake_line(
                        InboxKind::ThreadCompleted,
                        "Split the protocol into modules finished on studio",
                        "thread t-proto; its last message: \"Done, rpc.rs is split.\"",
                    ),
                    inbox::WAKE_CLOSE,
                ),
                attachments: Vec::new(),
            },
        ),
        TurnItem {
            status: ItemStatus::Running,
            ..item(
                "h4",
                6,
                "r2",
                TurnItemBody::AssistantMessage {
                    text: "The protocol split is waiting on an approval to move `rpc.rs`. Reading its last"
                        .into(),
                    streaming: true,
                },
            )
        },
    ];
    s.apply(Update::Stream {
        topic: Topic::Thread(PM.into()),
        item: StreamItem::Thread(ThreadSnapshot {
            seq: Seq(9),
            thread: pm_thread(),
            runs: vec![
                Run {
                    login: None,
                    id: "r1".into(),
                    thread: PM.into(),
                    status: RunStatus::Completed,
                    started_at: SCENE_EPOCH - 7 * 60_000,
                    ended_at: Some(SCENE_EPOCH - 7 * 60_000 + 18_000),
                },
                Run {
                    login: None,
                    id: "rb".into(),
                    thread: PM.into(),
                    status: RunStatus::Completed,
                    started_at: SCENE_EPOCH - 5 * 60_000,
                    ended_at: Some(SCENE_EPOCH - 5 * 60_000 + 9_000),
                },
                Run {
                    login: None,
                    id: "r2".into(),
                    thread: PM.into(),
                    status: RunStatus::Running,
                    started_at: SCENE_EPOCH - 15_000,
                    ended_at: None,
                },
            ],
            items,
            log: None,
            // Composer
            queue: Vec::new(),
            usage: None,
            session_from: None,
            undelivered: Vec::new(),
        }),
    });
}

fn base(s: &mut State, hub: Hub) {
    crate::scenes::projects(s);
    for (id, minutes) in [("t-stream", 14), ("t-sqlite", 12), ("t-proto", 10)] {
        if let Some(t) = s.store.shell.threads.iter_mut().find(|t| t.id.as_str() == id) {
            t.created_at = SCENE_EPOCH - minutes * 60_000;
        }
    }
    s.store.shell.threads.push(pm_thread());
    s.sidebar.clock = Some(SCENE_EPOCH);
    with_hubs(s, vec![hub]);
}

/// A live swarm's page.
pub fn page(s: &mut State) {
    base(s, hub());
    s.open_hub(PROJECT.into());
    chat(s);
}

/// The same swarm, its breaker tripped: it waits on you to resume it.
pub fn waiting(s: &mut State) {
    let mut hub = hub();
    hub.state = HubState::Waiting;
    hub.wakes[0].state = WakeState::Done;
    hub.alert = Some(Alert {
        kind: AlertKind::Churn,
        message:
            "Split the protocol into modules woke it 5 times in 3 minutes, so it's paused for 5 minutes."
                .into(),
        at: SCENE_EPOCH - 60_000,
        until: Some(SCENE_EPOCH + 240_000),
    });
    base(s, hub);
    s.open_hub(PROJECT.into());
    chat(s);
}

/// A swarm set up but never started: no goal, no agents, no wakes, nothing in its chat yet.
pub fn empty(s: &mut State) {
    let mut hub = hub();
    hub.enabled = false;
    hub.state = HubState::Idle;
    hub.settings.goal = None;
    hub.pending.clear();
    hub.wakes.clear();
    hub.workers.clear();
    hub.turns = 0;
    hub.model = None;
    // Never started, it has no orchestrator yet.
    hub.pm = None;
    hub.sessions.clear();
    crate::scenes::projects(s);
    s.sidebar.clock = Some(SCENE_EPOCH);
    with_hubs(s, vec![hub]);
    s.open_hub(PROJECT.into());
}

// Hub finish (H11)
/// The live swarm's page with its chat showing all activity: the background turn unfolded.
pub fn all_activity(s: &mut State) {
    page(s);
    s.show_all_activity(true);
}

/// The live swarm's page with its overview dragged wider.
/// Its question waits in the Inbox, so the overview's Outbox leads with it.
pub fn split(s: &mut State) {
    page(s);
    crate::queue::scenes::swarm_ask(s);
    s.hub.split = Some(712.0);
}

pub fn overview(s: &mut State) {
    page(s);
    // The user has opened these threads, so the chart has run intervals, not just wake times.
    for (id, intervals) in [
        ("t-stream", [(14, 11), (9, 6), (5, 0)]),
        ("t-sqlite", [(12, 9), (8, 6), (4, 1)]),
        ("t-proto", [(10, 9), (8, 5), (3, 0)]),
    ] {
        let Some(thread) = s.store.shell.thread(&id.into()).cloned() else {
            continue;
        };
        let runs = intervals
            .into_iter()
            .enumerate()
            .map(|(i, (start, end))| Run {
                login: None,
                id: format!("{id}-{i}").as_str().into(),
                thread: thread.id.clone(),
                status: if end == 0 {
                    RunStatus::Running
                } else {
                    RunStatus::Completed
                },
                started_at: SCENE_EPOCH - start * 60_000,
                ended_at: (end > 0).then_some(SCENE_EPOCH - end * 60_000),
            })
            .collect();
        s.apply(Update::Stream {
            topic: Topic::Thread(thread.id.clone()),
            item: StreamItem::Thread(ThreadSnapshot {
                seq: Seq(6),
                thread,
                runs,
                items: vec![],
                log: None,
                queue: vec![],
                usage: None,
                session_from: None,
                undelivered: vec![],
            }),
        });
    }
    crate::queue::scenes::swarm_ask(s);
    s.show_project_overview();
}

pub fn paused(s: &mut State) {
    overview(s);
    s.store.hubs.hubs[0].paused = true;
}

pub fn decision(s: &mut State) {
    overview(s);
    s.inspect_question("notice:n:merge");
}

pub fn activity(s: &mut State) {
    overview(s);
    s.hub.workspace = super::workspace::Page::Activity { tools_only: false };
}

pub fn tools(s: &mut State) {
    overview(s);
    s.hub.workspace = super::workspace::Page::Activity { tools_only: true };
}

/// The project's threads beside its orchestrator: the three agents it launched, and three of
/// yours, one with a reminder, one settled and one archived.
fn project_threads(s: &mut State) {
    use ftll_protocol::sidebar::Shelf;
    let mut add = |id: &str, title: &str, machine: &str, status: ThreadStatus, shelf: Shelf, age: i64| {
        let threads = &mut s.store.shell.threads;
        let at = match threads.iter().position(|t| t.id.as_str() == id) {
            Some(at) => at,
            None => {
                threads.push(crate::scenes::scene_thread(id, PROJECT, title, status));
                threads.len() - 1
            }
        };
        let thread = &mut threads[at];
        (thread.project, thread.title, thread.status) = (PROJECT.into(), title.into(), status);
        thread.machine = Some(machine.into());
        thread.sidebar.shelf = shelf;
        thread.updated_at = SCENE_EPOCH - age * 60_000;
    };
    add(
        "t-proto",
        "Split the protocol into modules",
        "studio",
        ThreadStatus::NeedsApproval,
        Shelf::Active,
        3,
    );
    add(
        "t-stream",
        "Stream replies into the transcript",
        "this-mac",
        ThreadStatus::Running,
        Shelf::Active,
        1,
    );
    add(
        "t-sqlite",
        "Event log in SQLite",
        "studio",
        ThreadStatus::Idle,
        Shelf::Active,
        12,
    );
    add(
        "t-docs",
        "Write the hub section of the README",
        "this-mac",
        ThreadStatus::Idle,
        Shelf::Active,
        40,
    );
    add(
        "t-bench",
        "Benchmark the wake loop at 10k events",
        "studio",
        ThreadStatus::Idle,
        Shelf::Snoozed {
            until: Some(SCENE_EPOCH + 3 * 3_600_000),
        },
        95,
    );
    add(
        "t-icons",
        "Pick the swarm row's mark",
        "this-mac",
        ThreadStatus::Idle,
        Shelf::Settled,
        300,
    );
    add(
        "t-old",
        "An archived spike",
        "this-mac",
        ThreadStatus::Idle,
        Shelf::Archived,
        900,
    );
}

/// The swarm's Threads tab: its project's threads in their five groups.
pub fn threads(s: &mut State) {
    base(s, hub());
    project_threads(s);
    let workers: Vec<ThreadId> = hub().workers.into_iter().map(|w| w.thread).collect();
    launched(s, &workers);
    s.open_hub(PROJECT.into());
    chat(s);
    s.show_threads(true);
}

/// S5: a swarm whose agents started 60 threads, of which its snapshot lists the newest 50 (as
/// the commander caps it), and one thread of the user's. The ten oldest launches were touched
/// last, so they lead the Idle group.
pub fn sixty_agents(s: &mut State) {
    let mut hub = hub();
    let id = |n: usize| format!("t-a{n:02}");
    hub.workers = (10..60)
        .rev()
        .map(|n| worker(&id(n), &format!("Agent task {n}"), "studio", ThreadStatus::Idle))
        .collect();
    base(s, hub);
    for n in 0..60 {
        let mut thread =
            crate::scenes::scene_thread(&id(n), PROJECT, &format!("Agent task {n}"), ThreadStatus::Idle);
        thread.updated_at = SCENE_EPOCH - if n < 10 { n as i64 } else { 1_000 + n as i64 } * 60_000;
        s.store.shell.threads.push(thread);
    }
    let mut mine = crate::scenes::scene_thread("t-mine", PROJECT, "My own question", ThreadStatus::Idle);
    mine.updated_at = SCENE_EPOCH;
    s.store.shell.threads.push(mine);
    let agents: Vec<ThreadId> = (0..60).map(|n| ThreadId(id(n))).collect();
    launched(s, &agents);
    s.open_hub(PROJECT.into());
    chat(s);
    s.show_threads(true);
}

/// The sidebar's Swarms section with the live swarm, an ordinary thread open.
pub fn sidebar(s: &mut State) {
    crate::scenes::streaming(s);
    s.store.shell.threads.push(pm_thread());
    s.sidebar.clock = Some(SCENE_EPOCH);
    with_hubs(s, vec![hub()]);
}

/// A project stays open while the swarm pauses, answers are inspected
/// and the overview gives way to the chat and its right column.
pub fn workspace_motion(s: &mut State) {
    use super::workspace::Page;
    use crate::motion::{Feed, Step};
    overview(s);
    let pause = |paused, revision| {
        let mut hubs = s.store.hubs.clone();
        hubs.hubs[0].paused = paused;
        hubs.hubs[0].pause_revision = revision;
        Step::update(Update::Stream {
            topic: Topic::Hub,
            item: StreamItem::Hub(Box::new(hubs)),
        })
    };
    s.motion.play(Feed::new(vec![
        (0.4, pause(true, 1)),
        (1.1, pause(false, 2)),
        (1.8, Step::Act(|s| s.inspect_question("notice:n:merge"))),
        (
            2.5,
            Step::Act(|s| {
                if let Page::Question { selected, .. } = &mut s.hub.workspace {
                    *selected = Some(1)
                }
            }),
        ),
        (3.2, Step::Act(State::show_project_overview)),
        (
            3.9,
            Step::Act(|s| s.hub.workspace = Page::Activity { tools_only: false }),
        ),
        (
            4.6,
            Step::Act(|s| s.hub.workspace = Page::Activity { tools_only: true }),
        ),
        (
            5.3,
            Step::Act(|s| s.hub.workspace = Page::Activity { tools_only: false }),
        ),
        (6.0, Step::Act(State::show_project_overview)),
        (6.7, Step::Act(State::open_chat)),
        (7.4, Step::Act(|s| s.show_threads(true))),
        (8.1, Step::Act(State::show_project_overview)),
    ]));
}
