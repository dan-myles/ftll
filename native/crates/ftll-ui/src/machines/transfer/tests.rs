//! Moving a thread, driven as a person would: the thread's menu and the palette ask where to, an
//! offline machine can't be picked, Return moves it; the transcript's line follows the move the
//! commander reports, and a failed one can be tried again or dismissed.

use std::sync::{Arc, Mutex};

use ftll_client::Outbox;
use ftll_protocol::transfer::{self, Carried, Move, Step};
use ftll_protocol::{Command, Delivery, RequestId, ThreadId};
use rune::{Env, Key, KeyEvent, Mods, Runtime};

use super::scenes;
use crate::app::{self, State};
use crate::machines::scenes::{fleet, with_fleet};
use crate::view;

#[derive(Default)]
struct Recorder(Mutex<Vec<Command>>);

impl Outbox for Recorder {
    fn send(&self, command: Command) -> RequestId {
        let mut sent = self.0.lock().unwrap();
        sent.push(command);
        RequestId(format!("r{}", sent.len()))
    }

    fn resend(&self, _: RequestId, command: Command, _: Delivery) {
        self.0.lock().unwrap().push(command);
    }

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

fn key(rt: &mut Runtime<State>, key: Key) {
    rt.key(KeyEvent {
        key,
        mods: Mods::default(),
    });
    rt.frame(1.0 / 60.0);
}

fn label(rt: &Runtime<State>, key: &str) -> Option<String> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key) && !e.exiting)
        .and_then(|e| e.label)
}

fn moved_to(to: &str, interrupt: bool) -> Command {
    Command::Transfer(transfer::Command::Move {
        thread: "t-sqlite".into(),
        to: to.into(),
        interrupt,
    })
}

fn showing(rt: &mut Runtime<State>, step: Step, change: impl FnOnce(&mut Move) + Send + 'static) {
    rt.update(move |s: &mut State, _| {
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
    });
    rt.frame(1.0 / 60.0);
}

#[test]
fn the_menu_and_the_palette_ask_where_and_return_moves_it() {
    let (mut rt, recorder) = runtime(scenes::base);
    // The thread's menu offers it, and the dialog lists the other machines with the project.
    press(&mut rt, "thread-menu-t-sqlite");
    press(&mut rt, "menu-move");
    assert!(rt.find("move-dialog").is_some());
    assert!(rt.find("move-to-this-mac").is_none(), "not where it is");
    assert!(rt.find("move-to-studio").is_some());
    assert_eq!(label(&rt, "move-go").as_deref(), Some("Move to studio"));
    assert!(rt.find("move-radio-pi").is_none());
    assert_eq!(
        label(&rt, "move-to-pi").as_deref(),
        Some("pi · Offline. Moves need both machines online.")
    );
    // The pi is offline: picking it moves nothing, and the dialog stays.
    press(&mut rt, "move-to-pi");
    assert!(recorder.0.lock().unwrap().is_empty());
    assert!(rt.find("move-dialog").is_some());
    key(&mut rt, Key::Escape);
    assert!(rt.find("move-dialog").is_none());

    // The palette's action asks the same; ↓↑ and Return move it to studio.
    rt.update(|s: &mut State, tx| {
        let at = crate::keys::registry()
            .iter()
            .position(|a| a.id == "thread.move")
            .expect("thread.move is registered");
        assert!(s.run_action(at, tx), "it applies with a thread open");
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.find("move-dialog").is_some());
    key(&mut rt, Key::Down);
    key(&mut rt, Key::Up);
    key(&mut rt, Key::Enter);
    assert_eq!(recorder.0.lock().unwrap().as_slice(), [moved_to("studio", false)]);
    assert!(rt.find("move-dialog").is_none());
}

#[test]
fn the_transcript_follows_the_move_and_a_failed_one_can_go_again() {
    let (mut rt, recorder) = runtime(scenes::base);
    assert!(rt.find("move-line").is_none());
    showing(&mut rt, Step::Carrying, |_| {});
    assert_eq!(
        label(&rt, "move-line").as_deref(),
        Some("Moving the session to studio…")
    );
    assert_eq!(
        label(&rt, "move-progress").as_deref(),
        Some("Copying to studio · 3 of 6")
    );
    assert!(!rt.state.live(), "the strip rests between fleet reports");
    showing(&mut rt, Step::Importing, |_| {});
    assert_eq!(
        label(&rt, "move-progress").as_deref(),
        Some("Unpacking on studio · 4 of 6")
    );

    showing(&mut rt, Step::Done, |m| m.carried = Some(Carried::Session));
    assert_eq!(label(&rt, "move-line").as_deref(), Some("Moved to studio"));
    assert!(!rt.state.live());
    press(&mut rt, "move-dismiss");
    assert!(rt.find("move-line").is_none(), "dismissed");

    showing(&mut rt, Step::Failed, |m| {
        m.id = "mv_2".into();
        m.error = Some("The checkout there lacks commits the thread builds on.".into());
    });
    assert_eq!(
        label(&rt, "move-line").as_deref(),
        Some("This thread stayed on this-mac")
    );
    press(&mut rt, "move-retry");
    assert_eq!(recorder.0.lock().unwrap().as_slice(), [moved_to("studio", false)]);
}

#[test]
fn selecting_a_destination_survives_checkout_reordering_but_not_removal() {
    let (mut rt, recorder) = runtime(scenes::dialog);
    rt.update(|s: &mut State, _| {
        let mut f = fleet();
        f.machines[2].machine.status = ftll_protocol::machine::MachineStatus::Online;
        with_fleet(s, f);
    });
    rt.frame(1. / 60.);
    press(&mut rt, "move-to-pi");
    assert!(recorder.0.lock().unwrap().is_empty());
    assert_eq!(label(&rt, "move-go").as_deref(), Some("Move to pi"));
    rt.update(|s: &mut State, _| {
        let project = s
            .store
            .shell
            .projects
            .iter_mut()
            .find(|p| p.id.as_str() == "p-ftll")
            .unwrap();
        project.checkouts.swap(1, 2);
    });
    rt.frame(1. / 60.);
    press(&mut rt, "move-go");
    assert_eq!(recorder.0.lock().unwrap().as_slice(), [moved_to("pi", false)]);

    rt.update(|s: &mut State, _| {
        s.ask_move("t-sqlite".into());
        let project = s
            .store
            .shell
            .projects
            .iter_mut()
            .find(|p| p.id.as_str() == "p-ftll")
            .unwrap();
        project.checkouts.retain(|c| c.machine.as_str() != "pi");
    });
    rt.frame(1. / 60.);
    key(&mut rt, Key::Enter);
    assert!(rt.find("move-dialog").is_some());
    assert_eq!(
        recorder.0.lock().unwrap().len(),
        1,
        "a vanished choice never selects a different machine"
    );
    press(&mut rt, "move-to-studio");
    rt.update(|s: &mut State, _| {
        let mut f = fleet();
        f.machines[0].machine.status = ftll_protocol::machine::MachineStatus::Offline;
        with_fleet(s, f);
    });
    rt.frame(1. / 60.);
    key(&mut rt, Key::Enter);
    assert_eq!(
        recorder.0.lock().unwrap().len(),
        1,
        "the source must export first"
    );
    press(&mut rt, "move-close");
    assert!(rt.find("move-dialog").is_none());
}
