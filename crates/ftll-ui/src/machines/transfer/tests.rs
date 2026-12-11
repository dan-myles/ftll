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
    assert_eq!(label(&rt, "move-line").as_deref(), Some("Moving to studio"));
    assert!(rt.state.live(), "its progress steps with the pacer");

    showing(&mut rt, Step::Done, |m| m.carried = Some(Carried::Session));
    assert_eq!(
        label(&rt, "move-line").as_deref(),
        Some("Moved here from this-mac")
    );
    assert!(!rt.state.live());
    press(&mut rt, "move-dismiss");
    assert!(rt.find("move-line").is_none(), "dismissed");

    showing(&mut rt, Step::Failed, |m| {
        m.id = "mv_2".into();
        m.error = Some("The checkout there lacks commits the thread builds on.".into());
    });
    assert_eq!(
        label(&rt, "move-line").as_deref(),
        Some("Couldn't move to studio")
    );
    press(&mut rt, "move-retry");
    assert_eq!(recorder.0.lock().unwrap().as_slice(), [moved_to("studio", false)]);
}
