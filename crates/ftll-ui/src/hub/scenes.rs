//! Swarm scenes: a live swarm's page (its overview beside the orchestrator's chat), the same swarm
//! stopped by its circuit breaker and waiting on you, and the sidebar with the swarm's row while
//! an ordinary thread is open.

use ftll_client::{Topic, Update};
use ftll_protocol::hub::{
    Alert, AlertKind, Hub, HubState, Hubs, InboxEvent, InboxKind, Settings, Wake, WakeState, Worker, inbox,
};
use ftll_protocol::{
    ItemStatus, Run, RunStatus, Seq, StreamItem, Thread, ThreadSnapshot, ThreadStatus, TurnItem, TurnItemBody,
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
        state: HubState::Working,
        settings: Settings {
            goal: Some(
                "Ship the hub: a swarm per project that plans, delegates and wakes on its own.".into(),
            ),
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
        metrics: Default::default(),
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
        item(
            "h3",
            2,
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
                3,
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
                    id: "r1".into(),
                    thread: PM.into(),
                    status: RunStatus::Completed,
                    started_at: 0,
                    ended_at: Some(1),
                },
                Run {
                    id: "r2".into(),
                    thread: PM.into(),
                    status: RunStatus::Running,
                    started_at: 2,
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

/// The sidebar's Swarms section with the live swarm, an ordinary thread open.
pub fn sidebar(s: &mut State) {
    crate::scenes::streaming(s);
    s.store.shell.threads.push(pm_thread());
    s.sidebar.clock = Some(SCENE_EPOCH);
    with_hubs(s, vec![hub()]);
}
