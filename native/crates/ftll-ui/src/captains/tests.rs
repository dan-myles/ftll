//! Named swarms driven as a person would: a project's menu opens the create sheet, typing and
//! picking machines makes the create, the page opens once the stream has it; its row opens its
//! page, whose tabs and buttons send the commander's commands; a thread's menu makes it one.

use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Topic, Update};
use ftll_protocol::captain::{self as wire, RunsOn};
use ftll_protocol::hub::Hubs;
use ftll_protocol::{Command, Delivery, Reply, RequestId, StreamItem, ThreadId};
use rune::{Env, Runtime};

use super::scenes::{self, ID};
use crate::app::{self, State};
use crate::sidebar::{MenuState, Target};
use crate::view;
use crate::widgets::MenuAt;

#[derive(Default)]
struct Recorder(Mutex<Vec<Command>>);

impl Outbox for Recorder {
    fn send(&self, command: Command) -> RequestId {
        let mut sent = self.0.lock().unwrap();
        sent.push(command);
        RequestId(format!("r{}", sent.len()))
    }

    fn resend(&self, _: RequestId, _: Command, _: Delivery) {}

    fn watch(&self, _: ThreadId) {}

    fn unwatch(&self, _: ThreadId) {}
}

fn runtime(scene: fn(&mut State)) -> (Runtime<State>, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let mut state = State::default();
    scene(&mut state);
    state.outbox = Some(recorder.clone());
    let mut rt = Runtime::new(
        state,
        view,
        (1180.0, 760.0),
        Env {
            system_dark: true,
            scale: 2.0,
        },
    );
    rt.on_key = Some(app::on_key);
    rt.frame(0.0);
    (rt, recorder)
}

fn press(rt: &mut Runtime<State>, key: &str) {
    assert!(rt.find(key).is_some(), "{key} is on screen");
    rt.click(key);
    rt.frame(1.0 / 60.0);
}

fn sent(recorder: &Recorder) -> Vec<Command> {
    recorder.0.lock().unwrap().clone()
}

fn last(recorder: &Recorder) -> Command {
    sent(recorder).last().cloned().expect("a command was sent")
}

fn reply(rt: &mut Runtime<State>, request: usize, reply: Reply) {
    rt.update(move |s: &mut State, _| {
        s.apply(Update::Replied {
            request: RequestId(format!("r{request}")),
            reply,
        })
    });
    rt.frame(1.0 / 60.0);
}

#[test]
fn a_named_swarms_row_opens_its_page_whose_tabs_and_buttons_send_its_commands() {
    let (mut rt, recorder) = runtime(scenes::sidebar);
    assert!(rt.find("thread-t-parity").is_none(), "its chat is its row");
    press(&mut rt, &format!("orchestrator-{}", super::row_id(&ID.into())));
    assert!(rt.find("named-agent-t-keys").is_some(), "its page, its agents");
    assert_eq!(rt.state.selected, Some("t-parity".into()), "its chat beside them");
    assert!(rt.state.hub.captains.open.is_some());

    // Drive: listing and reading CREW.md, then an edit saved from the revision it read.
    press(&mut rt, "panel-tab-named-drive");
    let asked = sent(&recorder);
    assert!(asked.contains(&Command::Captain(wire::Command::DriveList { captain: ID.into() })));
    assert!(asked.contains(&Command::Captain(wire::Command::DriveRead {
        captain: ID.into(),
        path: "CREW.md".into(),
        revision: None,
    })));
    let read = asked.len();
    reply(
        &mut rt,
        read,
        Reply::Captain(wire::Reply::File {
            captain: ID.into(),
            path: "CREW.md".into(),
            revision: 2,
            text: "Run the checker.".into(),
        }),
    );
    press(&mut rt, "drive-tab-files");
    assert!(rt.find("drive-edit").is_none());
    press(&mut rt, "drive-file-CREW.md");
    press(&mut rt, "drive-history-open");
    assert!(
        matches!(last(&recorder), Command::Captain(wire::Command::DriveHistory { path, .. }) if path == "CREW.md")
    );
    let history = sent(&recorder).len();
    assert!(rt.state.shows_drive_answer(&RequestId(format!("r{history}"))));
    reply(
        &mut rt,
        history,
        Reply::Captain(wire::Reply::History {
            captain: ID.into(),
            path: wire::CREW.into(),
            revisions: vec![wire::DriveRevision {
                revision: 1,
                actor: ftll_protocol::hub::memory::Actor::User,
                thread: None,
                at: 1,
                bytes: 4,
            }],
        }),
    );
    press(&mut rt, "drive-revision-1");
    let preview = sent(&recorder).len();
    assert!(matches!(
        last(&recorder),
        Command::Captain(wire::Command::DriveRead {
            revision: Some(1),
            ..
        })
    ));
    let pending = RequestId(format!("r{preview}"));
    assert!(rt.state.shows_drive_answer(&pending));
    press(&mut rt, "drive-tab-rules");
    assert!(!rt.state.shows_drive_answer(&pending));
    reply(
        &mut rt,
        preview,
        Reply::Captain(wire::Reply::File {
            captain: ID.into(),
            path: wire::CREW.into(),
            revision: 1,
            text: "Old.".into(),
        }),
    );
    press(&mut rt, "drive-edit");
    rt.click("drive-editor");
    rt.paste(" Then report.");
    rt.frame(1.0 / 60.0);
    press(&mut rt, "drive-save");
    let Command::Captain(wire::Command::DriveWrite {
        path,
        text,
        expected_revision,
        ..
    }) = last(&recorder)
    else {
        panic!("a Drive write");
    };
    assert_eq!((path.as_str(), expected_revision), ("CREW.md", 2));
    assert!(
        text.contains("Then report.") && text.contains("Run the checker.") && !text.contains("Old."),
        "{text}"
    );

    // The stable key still opens the Board with just this swarm's tasks.
    assert!(rt.elements().iter().any(|e| {
        e.key.as_deref() == Some("panel-tab-named-issues") && e.label.as_deref() == Some("Board")
    }));
    press(&mut rt, "panel-tab-named-issues");
    assert!(rt.state.hub.board.shown);
    assert_eq!(rt.state.hub.board.labels, vec![wire::label(&ID.into())]);
    press(&mut rt, "panel-tab-named-chat");
    assert!(!rt.state.hub.board.shown && rt.state.hub.board.labels.is_empty());

    // The Board action in ⌘K applies the same filter as the tab.
    rt.poll = Some(app::poll);
    rt.update(|s, tx| s.open_palette(tx));
    rt.frame(1.0 / 60.0);
    rt.key(rune::KeyEvent {
        key: rune::Key::Text(">Open swarm Board".into()),
        mods: rune::Mods::default(),
    });
    rt.frame(1.0 / 60.0);
    press(&mut rt, "palette-action-swarm.board");
    assert!(rt.state.hub.board.shown);
    assert_eq!(rt.state.hub.board.labels, vec![wire::label(&ID.into())]);
    press(&mut rt, "panel-tab-named-chat");
    press(&mut rt, "named-wake");
    assert_eq!(
        last(&recorder),
        Command::Captain(wire::Command::Wake { captain: ID.into() })
    );
    // Delete asks twice.
    let before = sent(&recorder).len();
    press(&mut rt, "named-delete");
    assert_eq!(sent(&recorder).len(), before, "the first press only asks");
    press(&mut rt, "named-delete");
    assert_eq!(
        last(&recorder),
        Command::Captain(wire::Command::Delete { captain: ID.into() })
    );
    assert!(rt.find("named-agent-t-keys").is_none(), "its page closes");
}

#[test]
fn the_create_sheet_makes_a_named_swarm_and_its_page_opens_once_the_stream_has_it() {
    let (mut rt, recorder) = runtime(scenes::create);
    // The scene opened the sheet from its project; start it over from the project's menu.
    rt.update(|s: &mut State, _| {
        s.close_create();
        // A commander's fleet: only a commander has swarms.
        s.store.fleet = Some(Default::default());
        s.sidebar.menu = Some(MenuState::new(
            Target::Project("p-ftll".into()),
            MenuAt::Point(200.0, 200.0),
        ));
    });
    rt.frame(1.0 / 60.0);
    press(&mut rt, "menu-project-named");
    rt.click("named-swarm-name");
    rt.paste("Triage");
    rt.frame(1.0 / 60.0);
    press(&mut rt, "named-swarm-runs-studio");
    press(&mut rt, "named-swarm-create");
    let Command::Captain(wire::Command::Create {
        captain,
        project,
        name,
        runs_on,
        ..
    }) = last(&recorder)
    else {
        panic!("a create");
    };
    assert_eq!((project.as_str(), name.as_str()), ("p-ftll", "Triage"));
    assert_eq!(
        runs_on,
        RunsOn::Machines {
            machines: vec!["studio".into()]
        }
    );
    assert!(captain.as_str().starts_with("triage-"), "{captain}");
    let request = sent(&recorder).len();
    reply(&mut rt, request, Reply::Accepted);
    assert!(rt.state.hub.captains.create.is_none(), "the sheet closes");
    // The stream brings it, and its page opens.
    let mut made = scenes::captain();
    made.id = captain.clone();
    made.name = "Triage".into();
    made.thread = Some("t-triage".into());
    made.sessions = vec!["t-triage".into()];
    let mut hubs = rt.state.store.hubs.clone();
    hubs.captains.push(made);
    rt.update(move |s: &mut State, _| {
        s.apply(Update::Stream {
            topic: Topic::Hub,
            item: StreamItem::Hub(Box::new(Hubs { ..hubs })),
        })
    });
    rt.frame(1.0 / 60.0);
    assert_eq!(rt.state.hub.captains.open, Some(captain));
    assert_eq!(rt.state.selected, Some("t-triage".into()));

    // A thread's menu makes that thread one.
    rt.update(|s: &mut State, _| {
        s.sidebar.menu = Some(MenuState::new(
            Target::Thread("t-stream".into()),
            MenuAt::Point(200.0, 200.0),
        ));
    });
    rt.frame(1.0 / 60.0);
    press(&mut rt, "menu-make-swarm");
    press(&mut rt, "named-swarm-create");
    let Command::Captain(wire::Command::Promote { thread, name, .. }) = last(&recorder) else {
        panic!("a promote");
    };
    assert_eq!(thread.as_str(), "t-stream");
    assert!(!name.is_empty(), "its title is its name");
}

#[test]
fn the_directory_selects_repositories_before_creating_a_named_swarm() {
    let (mut rt, recorder) = runtime(scenes::directory);
    assert!(rt.find("directory-named-release").is_some());
    press(&mut rt, "directory-back");
    press(&mut rt, "swarms-by-type");
    press(&mut rt, "directory-new");
    press(&mut rt, "named-swarm-name");
    rt.paste("Check release");
    rt.frame(1. / 60.);
    press(&mut rt, "named-create-repo-p-site");
    press(&mut rt, "named-create-repo-p-ftll");
    press(&mut rt, "named-create-repo-p-ftll");
    press(&mut rt, "named-swarm-create");
    let Command::Captain(wire::Command::Create {
        project,
        repositories,
        ..
    }) = last(&recorder)
    else {
        panic!("expected creation")
    };
    assert_eq!(project.as_str(), "p-site");
    assert_eq!(repositories, [ftll_protocol::ProjectId::from("p-ftll")]);
}
