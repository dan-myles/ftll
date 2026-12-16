//! The Memory tab driven as a person would: open it, read a file, go through its history and
//! revert, promote a habit; and answers that no longer fit what shows are dropped.

use std::sync::{Arc, Mutex};

use ftll_client::{Outbox, Topic, Update};
use ftll_protocol::hub::Hubs;
use ftll_protocol::hub::memory::{self as wire, Actor, HabitAction, Revision};
use ftll_protocol::{Command, Delivery, Reply, RequestId, StreamItem, ThreadId};
use rune::{Env, Runtime};

use crate::app::{self, State};
use crate::view;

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

fn runtime() -> (Runtime<State>, Arc<Recorder>) {
    let recorder = Arc::new(Recorder::default());
    let mut state = State::default();
    crate::hub::scenes::page(&mut state);
    state.outbox = Some(recorder.clone());
    let mut rt = Runtime::new(
        state,
        view,
        (1440.0, 900.0),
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

/// The memory commands sent so far, with the id each went under.
fn sent(recorder: &Recorder) -> Vec<(RequestId, wire::Command)> {
    recorder
        .0
        .lock()
        .unwrap()
        .iter()
        .enumerate()
        .filter_map(|(n, command)| match command {
            Command::Memory(command) => Some((RequestId(format!("r{}", n + 1)), command.clone())),
            _ => None,
        })
        .collect()
}

/// The id of the last memory command `which` picks.
fn id_of(recorder: &Recorder, which: impl Fn(&wire::Command) -> bool) -> RequestId {
    sent(recorder)
        .into_iter()
        .rev()
        .find(|(_, c)| which(c))
        .map(|(id, _)| id)
        .expect("that command was sent")
}

fn reply(rt: &mut Runtime<State>, request: RequestId, reply: wire::Reply) {
    rt.update(move |s: &mut State, _| {
        s.apply(Update::Replied {
            request,
            reply: Reply::Memory(reply),
        })
    });
    rt.frame(1.0 / 60.0);
}

fn file(path: &str, revision: u64, text: &str) -> wire::Reply {
    wire::Reply::File {
        project: "p-ftll".into(),
        path: path.into(),
        revision,
        text: text.into(),
    }
}

fn listing() -> wire::Reply {
    wire::Reply::Listing {
        project: "p-ftll".into(),
        summary: Default::default(),
        files: Vec::new(),
        requests: Vec::new(),
        habits: vec![wire::Habit {
            id: 2,
            text: "Ask before deleting a worktree.".into(),
            state: wire::HabitState::Probation,
            actor: Actor::Worker,
            thread: None,
            at: 0,
            updated: 0,
        }],
    }
}

#[test]
fn the_memory_tab_reads_a_file_reverts_through_its_history_and_promotes_a_habit() {
    let (mut rt, recorder) = runtime();
    press(&mut rt, "panel-tab-swarm-memory");
    assert!(
        rt.find("memory-list").is_some() && rt.find("hub-overview").is_none(),
        "the index takes the overview's place"
    );
    let read = id_of(
        &recorder,
        |c| matches!(c, wire::Command::Read { path, .. } if path == wire::RULES),
    );
    assert!(
        sent(&recorder)
            .iter()
            .any(|(_, c)| matches!(c, wire::Command::List { .. }))
    );
    reply(
        &mut rt,
        read,
        file(wire::RULES, 2, "# Rules\n\n- Work in a worktree.\n"),
    );
    assert!(rt.find("memory-text").is_some(), "the rules render");

    // History: a revision opens to its diff, and Revert goes from the revision shown now.
    press(&mut rt, "memory-history");
    let history = id_of(&recorder, |c| matches!(c, wire::Command::History { .. }));
    let revision = |n: u64| Revision {
        revision: n,
        actor: Actor::User,
        thread: None,
        at: 0,
        note: "write".into(),
        size: 10,
    };
    reply(
        &mut rt,
        history,
        wire::Reply::History {
            project: "p-ftll".into(),
            path: wire::RULES.into(),
            revisions: vec![revision(2), revision(1)],
        },
    );
    press(&mut rt, "memory-revision-1");
    let diff = id_of(&recorder, |c| {
        matches!(c, wire::Command::Diff { revision: 1, .. })
    });
    reply(
        &mut rt,
        diff,
        wire::Reply::Diff {
            project: "p-ftll".into(),
            path: wire::RULES.into(),
            revision: 1,
            patch: "@@ -0,0 +1,1 @@\n+# Rules\n".into(),
        },
    );
    assert!(rt.find("memory-diff-1").is_some());
    press(&mut rt, "memory-revert");
    assert!(matches!(
        sent(&recorder).last(),
        Some((_, wire::Command::Revert { revision: 1, expected_revision: 2, path, .. })) if path == wire::RULES
    ));

    // A habit is promoted as the user; the answer reads the memory again.
    press(&mut rt, "memory-habits");
    let list = id_of(&recorder, |c| matches!(c, wire::Command::List { .. }));
    reply(&mut rt, list, listing());
    press(&mut rt, "memory-habit-2-promote");
    let (promote, command) = sent(&recorder).last().cloned().unwrap();
    assert!(matches!(
        command,
        wire::Command::Habit {
            habit: 2,
            action: HabitAction::Promote,
            ..
        }
    ));
    let before = sent(&recorder).len();
    reply(&mut rt, promote, listing());
    assert!(sent(&recorder).len() > before, "a change's answer reads again");

    press(&mut rt, "panel-tab-swarm-chat");
    assert!(rt.find("memory").is_none() && rt.find("hub-overview").is_some());
}

#[test]
fn a_stale_answer_is_dropped_and_an_agents_write_reads_the_memory_again() {
    let (mut rt, recorder) = runtime();
    press(&mut rt, "panel-tab-swarm-memory");
    let rules = id_of(
        &recorder,
        |c| matches!(c, wire::Command::Read { path, .. } if path == wire::RULES),
    );
    // The user moves to Notes before the rules arrive: the rules' answer no longer fits.
    press(&mut rt, "memory-notes");
    reply(&mut rt, rules, file(wire::RULES, 2, "# Rules\n"));
    assert!(rt.state.hub.memory.file.is_none());
    assert!(rt.find("memory-loading").is_some());

    // An agent writes: the hub's memory summary moves, and the tab reads the notes again.
    let before = sent(&recorder).len();
    let mut hubs = rt.state.store.hubs.clone();
    hubs.hubs[0].memory.revision += 1;
    rt.update(move |s: &mut State, _| {
        s.apply(Update::Stream {
            topic: Topic::Hub,
            item: StreamItem::Hub(Box::new(Hubs {
                hubs: hubs.hubs,
                ..Hubs::default()
            })),
        })
    });
    rt.frame(1.0 / 60.0);
    let again = sent(&recorder);
    assert!(again.len() > before);
    assert!(
        again[before..]
            .iter()
            .any(|(_, c)| matches!(c, wire::Command::Read { path, .. } if path == wire::NOTES))
    );
}

#[test]
fn the_user_edits_the_rules_and_a_conflict_never_overwrites_without_their_choice() {
    let (mut rt, recorder) = runtime();
    press(&mut rt, "panel-tab-swarm-memory");
    let read = id_of(
        &recorder,
        |c| matches!(c, wire::Command::Read { path, .. } if path == wire::RULES),
    );
    reply(&mut rt, read, file(wire::RULES, 2, "# Rules\n"));
    press(&mut rt, "memory-edit");
    press(&mut rt, "memory-editor");
    rt.key(rune::KeyEvent {
        key: rune::Key::Text("Work in a worktree.".into()),
        mods: rune::Mods::default(),
    });
    rt.frame(1.0 / 60.0);
    press(&mut rt, "memory-save");
    let (save, command) = sent(&recorder).last().cloned().unwrap();
    let wire::Command::Write {
        path,
        text,
        expected_revision,
        ..
    } = command
    else {
        panic!("{command:?}")
    };
    assert_eq!((path.as_str(), expected_revision), (wire::RULES, 2));
    assert!(
        text.contains("Work in a worktree.") && text.contains("# Rules"),
        "{text:?}"
    );

    // Someone wrote first: the edit stays, nothing saves until the user chooses.
    rt.update(move |s: &mut State, _| {
        s.apply(Update::Failed {
            request: save,
            command: None,
            error: ftll_protocol::RpcError::new(ftll_protocol::ErrorCode::Conflict, "at revision 3"),
        })
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.find("memory-conflict").is_some() && rt.find("memory-save").is_none());
    assert!(rt.state.hub.memory.draft.text.contains("Work in a worktree."));
    let theirs = id_of(
        &recorder,
        |c| matches!(c, wire::Command::Read { path, .. } if path == wire::RULES),
    );
    reply(
        &mut rt,
        theirs,
        file(wire::RULES, 3, "# Rules\n\n- Ship on Fridays.\n"),
    );
    assert!(rt.find("memory-mine").is_some());
    assert!(rt.find("memory-theirs").is_some());
    let both = super::sheets::changed_lines("π\nmine\nend", "π\ntheirs\nend");
    assert_eq!(both, ("mine\n", "theirs\n"));
    let (mut preview, _) = runtime();
    preview.update(|s: &mut State, _| super::scenes::edit(s));
    preview.frame(1. / 60.);
    press(&mut preview, "memory-compare-full");
    assert!(preview.state.hub.memory.editing.as_ref().unwrap().full);
    press(&mut rt, "memory-keep-mine");
    let (kept, command) = sent(&recorder).last().cloned().unwrap();
    assert!(
        matches!(&command, wire::Command::Write { expected_revision: 3, text, .. } if text.contains("Work in a worktree.")),
        "{command:?}"
    );
    reply(
        &mut rt,
        kept,
        wire::Reply::Written {
            project: "p-ftll".into(),
            path: wire::RULES.into(),
            revision: 4,
        },
    );
    assert!(rt.find("memory-editor").is_none() && rt.state.hub.memory.editing.is_none());
}

#[test]
fn a_new_habit_and_a_kept_habit_use_different_saves_and_keep_stale_edits_for_review() {
    let (mut rt, recorder) = runtime();
    press(&mut rt, "panel-tab-swarm-memory");
    press(&mut rt, "memory-habits");
    press(&mut rt, "memory-habit-new");
    press(&mut rt, "memory-habit-draft");
    rt.key(rune::KeyEvent {
        key: rune::Key::Text("Check the narrow layout.".into()),
        mods: rune::Mods::default(),
    });
    rt.frame(1. / 60.);
    press(&mut rt, "memory-habit-save");
    let save = id_of(
        &recorder,
        |c| matches!(c, wire::Command::HabitAdd { text, .. } if text == "Check the narrow layout."),
    );
    let mut listed = listing();
    if let wire::Reply::Listing { habits, .. } = &mut listed {
        habits[0].state = wire::HabitState::Kept;
    }
    reply(&mut rt, save, listed);
    press(&mut rt, "memory-habit-2-edit");
    press(&mut rt, "memory-habit-draft");
    rt.key(rune::KeyEvent {
        key: rune::Key::Text("Always ".into()),
        mods: rune::Mods::default(),
    });
    rt.frame(1. / 60.);
    press(&mut rt, "memory-habit-save");
    let request = id_of(&recorder, |c| {
        matches!(c, wire::Command::HabitEdit { habit: 2, expected_text, text, .. }
        if expected_text == "Ask before deleting a worktree." && text.contains("Always"))
    });
    rt.update(move |s, _| {
        s.apply(Update::Failed {
            request,
            command: None,
            error: ftll_protocol::RpcError::new(
                ftll_protocol::ErrorCode::Conflict,
                "Changed on another device.",
            ),
        })
    });
    rt.frame(1. / 60.);
    assert!(rt.find("memory-habit-draft").is_some());
    press(&mut rt, "memory-sheet-cancel");
    assert!(rt.state.hub.memory.habit.is_none());
}
