//! Scenes of a move: asking where to, moving, moved, and a move that couldn't finish. The thread
//! is "Event log in SQLite", on this Mac, in a project studio and the pi (offline) also hold.

use ftll_client::{Topic, Update};
use ftll_protocol::placement::Checkout;
use ftll_protocol::transfer::{Carried, Move, Step};
use ftll_protocol::{ItemStatus, Seq, StreamItem, ThreadSnapshot, TurnItem, TurnItemBody};

use crate::app::State;
use crate::machines::scenes::{fleet, with_fleet};

/// The thread open, its project held on three machines, nothing moving yet.
pub fn base(s: &mut State) {
    crate::scenes::projects(s);
    with_fleet(s, fleet());
    for project in &mut s.store.shell.projects {
        if project.id.as_str() == "p-ftll" {
            project.checkouts = ["this-mac", "studio", "pi"]
                .into_iter()
                .map(|m| Checkout {
                    machine: m.into(),
                    path: "/Users/you/src/ftll".into(),
                })
                .collect();
        }
    }
    for thread in &mut s.store.shell.threads {
        thread.machine = Some("this-mac".into());
    }
    let mut thread = s
        .store
        .shell
        .thread(&"t-sqlite".into())
        .cloned()
        .expect("the projects scene has t-sqlite");
    thread.machine = Some("this-mac".into());
    let item = |id: &str, ordinal, body| TurnItem {
        id: id.into(),
        thread: thread.id.clone(),
        run: Some("r1".into()),
        ordinal,
        status: ItemStatus::Completed,
        body,
        parent: None,
        started_at: None,
        ended_at: None,
    };
    s.select(thread.id.clone());
    s.apply(Update::Stream {
        topic: Topic::Thread(thread.id.clone()),
        item: StreamItem::Thread(ThreadSnapshot {
            seq: Seq(4),
            runs: vec![],
            items: vec![
                item(
                    "m1",
                    0,
                    TurnItemBody::UserMessage {
                        text: "Move the event log to WAL mode and keep the projections in the same transaction.".into(),
                        attachments: Vec::new(),
                    },
                ),
                item(
                    "m2",
                    1,
                    TurnItemBody::AssistantMessage {
                        text: "Done in `ftll-store`: the log opens in WAL mode, and each append writes its projections before it commits. Two tests cover a crash between them.".into(),
                        streaming: false,
                    },
                ),
            ],
            thread,
            log: None,
            queue: Vec::new(),
            usage: None,
            session_from: None,
            undelivered: Vec::new(),
        }),
    });
}

/// The thread's move as the fleet shows it.
fn showing(s: &mut State, step: Step, change: impl FnOnce(&mut Move)) {
    let mut moving = Move {
        id: "mv_1".into(),
        thread: "t-sqlite".into(),
        from: "this-mac".into(),
        to: "studio".into(),
        step,
        started_at: 0,
        updated_at: 0,
        error: None,
        carried: None,
        note: None,
    };
    change(&mut moving);
    let mut shown = fleet();
    shown.moves = vec![moving];
    with_fleet(s, shown);
}

/// "Move to which machine?" over the open thread.
pub fn dialog(s: &mut State) {
    base(s);
    s.apply(Update::Stream {
        topic: Topic::Flows,
        item: StreamItem::Flows(Box::new(crate::fleet::map::scenes::flows())),
    });
    s.ask_move("t-sqlite".into());
}

/// Halfway: the work is on its way to studio.
pub fn moving(s: &mut State) {
    base(s);
    showing(s, Step::Carrying, |_| {});
}

/// It runs on studio now, its session whole.
pub fn moved(s: &mut State) {
    base(s);
    for thread in &mut s.store.shell.threads {
        if thread.id.as_str() == "t-sqlite" {
            thread.machine = Some("studio".into());
        }
    }
    showing(s, Step::Done, |m| m.carried = Some(Carried::Session));
}

/// It couldn't land on studio, and stays here.
pub fn failed(s: &mut State) {
    base(s);
    showing(s, Step::Failed, |m| {
        m.error = Some(
            "The checkout there lacks commits the thread builds on (bad object 4f1c2e9). Pull it there and move the thread again."
                .into(),
        );
    });
}

/// The active branch is tracked, another checkout is online, and one is offline.
pub fn code(s: &mut State) {
    use crate::thread::scenes::{command, reply, user};
    crate::scenes::code::history(
        s,
        vec![
            (
                540,
                18,
                vec![
                    command("git push -u origin feat/first-token", "Branch pushed", Some(0)),
                    command("gh pr create", "https://github.com/you/ftll/pull/128", Some(0)),
                ],
            ),
            (
                180,
                2,
                vec![reply("All three checks passed.\nThe branch is ready to merge.")],
            ),
            (
                3,
                3,
                vec![
                    user("Can I finish this on Studio without losing the conversation?"),
                    reply(
                        "Yes. Studio has a checkout of ftll. The branch is pushed and this worktree is clean. Moving the thread takes the conversation with it. You can send another message once the move finishes.",
                    ),
                ],
            ),
        ],
    );
    let mut machines = fleet();
    machines.machines[0].machine.label = Some("This Mac".into());
    machines.machines[1].machine.label = Some("Studio".into());
    with_fleet(s, machines);
    let id = s.selected.clone().unwrap();
    let project = s.current_project().unwrap();
    s.store
        .shell
        .projects
        .iter_mut()
        .find(|p| p.id == project)
        .unwrap()
        .checkouts = ["this-mac", "studio", "pi"]
        .map(|machine| Checkout {
            machine: machine.into(),
            path: "/Users/you/src/ftll".into(),
        })
        .into();
    s.store
        .shell
        .threads
        .iter_mut()
        .find(|t| t.id == id)
        .unwrap()
        .machine = Some("this-mac".into());
    s.store.git.get_mut(&id).unwrap().ahead = 0;
    s.ask_move(id);
}
