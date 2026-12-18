//! Named swarm scenes: the sidebar's Swarms section with a project's swarm and a named one, the
//! named swarm's page (its agents beside its chat), its Drive, and the create sheet.

use ftll_client::{Topic, Update};
use ftll_protocol::captain::{Captain, DriveFile, DriveSummary, RunsOn};
use ftll_protocol::hub::memory::Actor;
use ftll_protocol::hub::{HubState, Hubs, Settings, Wake, WakeState, Worker};
use ftll_protocol::{
    ItemStatus, Run, RunStatus, Seq, StreamItem, Thread, ThreadSnapshot, ThreadStatus, TurnItem, TurnItemBody,
};
use rune::TextEdit;

use crate::app::State;
use crate::scenes::SCENE_EPOCH;

const PROJECT: &str = "p-ftll";
const LEAD: &str = "t-parity";
pub const ID: &str = "parity-19b";

fn worker(id: &str, title: &str, status: ThreadStatus) -> Worker {
    Worker {
        thread: id.into(),
        title: title.into(),
        machine: Some("studio".into()),
        status,
    }
}

/// A named swarm at work: three agents on studio, one waiting on you.
pub fn captain() -> Captain {
    Captain {
        repositories: Vec::new(),
        repository_revision: 0,
        id: ID.into(),
        project: PROJECT.into(),
        name: "Parity".into(),
        archived: false,
        state: HubState::Working,
        settings: Settings {
            goal: Some("Close the CORE parity gaps with T3 Code, one row at a time.".into()),
            machine: Some("this-mac".into()),
            ..Settings::default()
        },
        runs_on: RunsOn::Machines {
            machines: vec!["studio".into()],
        },
        thread: Some(LEAD.into()),
        machine: Some("this-mac".into()),
        model: Some("opencode/big-pickle".into()),
        turns: 7,
        session_started_at: SCENE_EPOCH - 2 * 3_600_000,
        sessions: vec![LEAD.into()],
        pending: Vec::new(),
        wakes: vec![
            Wake {
                id: 3,
                at: SCENE_EPOCH - 6 * 60_000,
                thread: LEAD.into(),
                events: 1,
                sources: vec!["t-diff".into()],
                state: WakeState::Done,
                rotation: false,
                summaries: vec!["Port the diff view finished on studio".into()],
            },
            Wake {
                id: 2,
                at: SCENE_EPOCH - 31 * 60_000,
                thread: LEAD.into(),
                events: 2,
                sources: vec!["t-keys".into(), "t-palette".into()],
                state: WakeState::Done,
                rotation: false,
                summaries: vec![
                    "Keybindings table finished on studio".into(),
                    "Palette search failed on studio".into(),
                ],
            },
        ],
        crew: vec![
            worker(
                "t-palette",
                "Palette search ranks recent threads",
                ThreadStatus::Running,
            ),
            worker("t-keys", "Keybindings table", ThreadStatus::NeedsApproval),
            worker("t-diff", "Port the diff view", ThreadStatus::Idle),
        ],
        alert: None,
        drive: DriveSummary {
            files: 3,
            revision: 5,
        },
        issues: 4,
        created_at: SCENE_EPOCH - 3 * 3_600_000,
    }
}

fn lead_thread() -> Thread {
    let mut thread = crate::scenes::scene_thread(LEAD, PROJECT, "Parity", ThreadStatus::Running);
    thread.machine = Some("this-mac".into());
    thread
}

fn item(id: &str, ordinal: u64, run: &str, body: TurnItemBody) -> TurnItem {
    TurnItem {
        id: id.into(),
        thread: LEAD.into(),
        run: Some(run.into()),
        ordinal,
        status: ItemStatus::Completed,
        body,
        parent: None,
        started_at: Some(SCENE_EPOCH - 9 * 60_000),
        ended_at: None,
    }
}

fn chat(s: &mut State) {
    let items = vec![
        item(
            "c1",
            0,
            "r1",
            TurnItemBody::UserMessage {
                text:
                    "Work down the CORE rows in PARITY.md. Keep each change small and run the parity checker."
                        .into(),
                attachments: Vec::new(),
            },
        ),
        item(
            "c2",
            1,
            "r1",
            TurnItemBody::AssistantMessage {
                text: "Three agents are out on studio: the diff view, the keybindings table and palette \
                       ranking. Each has CREW.md, so each runs the parity checker before it reports. I'll \
                       review each as it lands."
                    .into(),
                streaming: false,
            },
        ),
    ];
    s.apply(Update::Stream {
        topic: Topic::Thread(LEAD.into()),
        item: StreamItem::Thread(ThreadSnapshot {
            seq: Seq(4),
            thread: lead_thread(),
            runs: vec![Run {
                login: None,
                id: "r1".into(),
                thread: LEAD.into(),
                status: RunStatus::Completed,
                started_at: SCENE_EPOCH - 9 * 60_000,
                ended_at: Some(SCENE_EPOCH - 9 * 60_000 + 18_000),
            }],
            items,
            log: None,
            queue: Vec::new(),
            usage: None,
            session_from: None,
            undelivered: Vec::new(),
        }),
    });
}

fn base(s: &mut State) {
    crate::scenes::projects(s);
    s.store.shell.threads.push(crate::hub::scenes::pm_thread());
    s.store.shell.threads.push(lead_thread());
    s.sidebar.clock = Some(SCENE_EPOCH);
    s.apply(Update::Stream {
        topic: Topic::Hub,
        item: StreamItem::Hub(Box::new(Hubs {
            hubs: vec![crate::hub::scenes::hub()],
            captains: vec![captain()],
            ..Hubs::default()
        })),
    });
}

/// The Swarms section: the project's swarm and a named one, an ordinary thread open.
pub fn sidebar(s: &mut State) {
    crate::scenes::streaming(s);
    s.store.shell.threads.push(crate::hub::scenes::pm_thread());
    s.store.shell.threads.push(lead_thread());
    s.sidebar.clock = Some(SCENE_EPOCH);
    s.apply(Update::Stream {
        topic: Topic::Hub,
        item: StreamItem::Hub(Box::new(Hubs {
            hubs: vec![crate::hub::scenes::hub()],
            captains: vec![captain()],
            ..Hubs::default()
        })),
    });
}

pub fn directory(s: &mut State) {
    base(s);
    s.store.hubs.captains[0].repositories = vec!["p-site".into()];
    let mut paused = captain();
    paused.id = "release".into();
    paused.name = "Installer checks".into();
    paused.settings.goal = Some("Check the desktop installer before release.".into());
    paused.thread = None;
    paused.sessions.clear();
    paused.crew.clear();
    paused.wakes.clear();
    paused.state = HubState::Waiting;
    paused.alert = Some(ftll_protocol::hub::Alert {
        kind: ftll_protocol::hub::AlertKind::Failures,
        message: "The last three checks failed.".into(),
        at: SCENE_EPOCH,
        until: None,
    });
    s.store.hubs.captains.push(paused);
    s.open_swarms();
    s.swarms.named = true;
}

pub fn named_create(s: &mut State) {
    directory(s);
    s.new_named_across_projects();
    s.toggle_create_repository("p-site".into());
    if let Some(create) = &mut s.hub.captains.create {
        create.name = TextEdit::new("Desktop release".to_owned());
        create.goal = TextEdit::new("Prepare the next desktop release and report any blockers.".to_owned());
    }
}

/// The named swarm's page: its agents beside its chat.
pub fn page(s: &mut State) {
    base(s);
    s.open_captain(ID.into());
    chat(s);
    crate::queue::scenes::swarm_ask(s);
    if let Some(queue) = s.store.queue.as_mut() {
        let question = &mut queue.entries[0];
        question.thread = Some(LEAD.into());
        question.title = "Which shortcut should open the palette?".into();
        question.detail = "The current shortcut also opens quick search.".into();
        question.options = vec!["Keep the current shortcut".into(), "Use Command + K".into()];
    }
}

/// Its Drive, on the rules its threads get.
pub fn drive(s: &mut State) {
    page(s);
    s.hub.captains.tab = super::Tab::Drive;
    let file = |path: &str, revision: u64, actor: Actor, minutes: i64| DriveFile {
        path: path.into(),
        revision,
        bytes: 400,
        actor,
        at: SCENE_EPOCH - minutes * 60_000,
    };
    let drive = &mut s.hub.captains.drive;
    drive.captain = Some(ID.into());
    drive.files = vec![
        file("AGENTS.md", 1, Actor::User, 180),
        file("CREW.md", 3, Actor::Captain, 40),
        file("NOTES.md", 9, Actor::Captain, 6),
        file("skills/parity-check.md", 1, Actor::Captain, 120),
        file("reports/diff-view.md", 1, Actor::Captain, 5),
    ];
    drive.seen = Some(5);
    drive.path = "CREW.md".into();
    drive.shown = Some((
        "CREW.md".into(),
        3,
        "## Before changing a shortcut\n\nCheck the keybindings table for conflicts on macOS and Linux.\n\n## Before opening a pull request\n\nRun the parity checker and include the affected rows in the report.\n"
            .into(),
    ));
}

/// The create sheet over the page, filled in.
pub fn create(s: &mut State) {
    page(s);
    // Two machines hold the project, as a commander's projects say.
    if let Some(project) = s
        .store
        .shell
        .projects
        .iter_mut()
        .find(|p| p.id.as_str() == PROJECT)
    {
        project.checkouts = ["this-mac", "studio"]
            .into_iter()
            .map(|machine| ftll_protocol::Checkout {
                machine: machine.into(),
                path: "/Users/you/ftll".into(),
            })
            .collect();
    }
    // The settings' default model, as the first account set it.
    s.composer.prefs.default_model = Some("anthropic/claude-haiku-5-5".into());
    s.new_named_swarm(PROJECT.into());
    if let Some(create) = &mut s.hub.captains.create {
        create.name = TextEdit::new("Triage".to_owned());
        create.goal = TextEdit::new("Sort new issues and fix the small ones".to_owned());
        create.runs_on = vec!["studio".into()];
    }
}
