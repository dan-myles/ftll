//! The registry and the keys, driven like a user: rebinding in Settings, a conflict, a clause,
//! quit-hold.

use std::sync::{Arc, Mutex};

use ftll_client::Outbox;
use ftll_protocol::{Command, RequestId, ThreadId};
use rune::{Env, Key, KeyEvent, Mods, QuitReason, QuitResponse, Runtime};

use super::keymap::{Keymap, Rule};
use super::when::{Context, Flag};
use super::{Files, find, registry};
use crate::app::{self, State};
use crate::{scenes, view};

#[derive(Default)]
struct Sent(Mutex<Vec<Command>>);

impl Outbox for Sent {
    fn send(&self, command: Command) -> RequestId {
        let mut sent = self.0.lock().unwrap();
        sent.push(command);
        RequestId(format!("r{}", sent.len()))
    }
    fn watch(&self, _: ThreadId) {}
    fn unwatch(&self, _: ThreadId) {}
}

#[derive(Default)]
struct Saved(Mutex<Vec<(&'static str, String)>>);

impl Files for Saved {
    fn save(&self, name: &'static str, contents: String) {
        self.0.lock().unwrap().push((name, contents));
    }
    fn save_now(&self, name: &'static str, contents: String) {
        self.save(name, contents);
    }
}

impl Saved {
    fn last(&self, name: &str) -> Option<String> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .rev()
            .find(|(n, _)| *n == name)
            .map(|(_, c)| c.clone())
    }
}

fn runtime(scene: fn(&mut State)) -> (Runtime<State>, Arc<Sent>, Arc<Saved>) {
    let sent = Arc::new(Sent::default());
    let saved = Arc::new(Saved::default());
    let mut state = State::default();
    scene(&mut state);
    state.outbox = Some(sent.clone());
    state.keys.files = Some(saved.clone());
    let env = Env {
        system_dark: true,
        scale: 2.0,
    };
    let mut rt = Runtime::new(state, view, (1180.0, 1400.0), env);
    rt.on_key = Some(app::on_key);
    rt.poll = Some(app::poll);
    rt.frame(0.0);
    (rt, sent, saved)
}

fn press(rt: &mut Runtime<State>, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    rt.frame(1.0 / 60.0);
}

const CMD: Mods = Mods {
    cmd: true,
    shift: false,
    alt: false,
    ctrl: false,
    logo: false,
};

#[test]
fn every_default_binding_parses_and_none_collide() {
    let keymap = Keymap::defaults();
    assert!(keymap.problems.is_empty(), "{:?}", keymap.problems);
    let conflicts: Vec<_> = keymap
        .conflicts
        .iter()
        .map(|c| {
            (
                c.chord.clone(),
                registry()[c.actions.0].id,
                registry()[c.actions.1].id,
            )
        })
        .collect();
    assert!(conflicts.is_empty(), "{conflicts:?}");
    // Every id is unique: the keybindings file names actions by it.
    for (i, a) in registry().iter().enumerate() {
        assert_eq!(find(a.id), Some(i), "{} is listed twice", a.id);
    }
}

#[test]
fn a_rebind_in_settings_persists_and_a_conflict_is_flagged() {
    let (mut rt, sent, saved) = runtime(scenes::sidebar_statuses);
    rt.update(|s: &mut State, _| {
        s.open_thread("t-idle".into());
        s.open_settings(true);
    });
    rt.frame(1.0 / 60.0);
    rt.click("keys-thread.rename");
    rt.frame(1.0 / 60.0);
    rt.click("keys-filter");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.keys.recording.is_none());
    rt.paste("missing command");
    rt.frame(1.0 / 60.0);
    assert!(rt.find("keys-empty").is_some());
    rt.click("keys-filter-clear");
    press(&mut rt, Key::Command('f'), CMD);
    rt.paste("pin thread");
    rt.frame(1.0 / 60.0);
    assert!(rt.find("keys-palette.toggle").is_none());
    // Pin goes to ⌘K, which the palette has.
    rt.click("keys-thread.pin");
    rt.frame(1.0 / 60.0);
    assert!(rt.find("keys-recording").is_some(), "the row waits for keys");
    press(&mut rt, Key::Command('k'), CMD);
    assert!(rt.state.keys.recording.is_none());
    assert!(rt.find("keys-clash-reset").is_some());
    press(&mut rt, Key::Escape, Mods::default());
    assert!(rt.state.sidebar.settings && rt.state.keys.filter.text.is_empty());
    assert!(rt.find("keys-conflict-thread.pin").is_some());
    assert!(
        rt.find("keys-conflict-palette.toggle").is_some(),
        "both rows say so"
    );
    let file = saved
        .last(ftll_client::userdata::KEYBINDINGS)
        .expect("the file is saved");
    // What was saved reads back as the same keys.
    let reread = Keymap::from_file(&file);
    let pin = find("thread.pin").unwrap();
    assert_eq!(
        reread.chords(pin).map(ToString::to_string).collect::<Vec<_>>(),
        ["mod+k"]
    );
    assert_eq!(reread.conflicts.len(), 1);
    // The user's binding comes first: ⌘K now pins, and ⌘⇧P no longer does.
    rt.update(|s: &mut State, _| s.close_settings());
    rt.frame(1.0 / 60.0);
    press(&mut rt, Key::Command('k'), CMD);
    assert!(!rt.state.palette.open);
    let pins = |sent: &Sent| {
        sent.0
            .lock()
            .unwrap()
            .iter()
            .filter(|c| matches!(c, Command::ThreadShelve { .. }))
            .count()
    };
    assert_eq!(pins(&sent), 1);
    press(&mut rt, Key::Command('p'), Mods { shift: true, ..CMD });
    assert_eq!(pins(&sent), 1);
    // "Unbind the other" on Pin's row takes ⌘K off the palette, in one press.
    rt.update(|s: &mut State, _| s.open_settings(true));
    rt.frame(1.0 / 60.0);
    rt.click("keys-unbind-other-thread.pin");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.keys.keymap.conflicts.is_empty());
    let palette = find("palette.toggle").unwrap();
    assert_eq!(rt.state.keys.keymap.chords(palette).count(), 0);
    // Reset takes both back to their defaults.
    rt.click("keys-reset-palette.toggle");
    rt.frame(1.0 / 60.0);
    rt.click("keys-reset-thread.pin");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.keys.keymap.conflicts.is_empty());
    assert_eq!(
        Keymap::from_file(&saved.last(ftll_client::userdata::KEYBINDINGS).unwrap())
            .chords(pin)
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        ["mod+shift+p"]
    );

    rt.click("keys-thread.rename");
    press(&mut rt, Key::Function(7), Mods::default());
    rt.click("keys-thread.pin");
    press(&mut rt, Key::Command('k'), CMD);
    rt.click("keys-clash-reset");
    rt.frame(1.0 / 60.0);
    assert!(rt.state.keys.keymap.conflicts.is_empty());
    let rename = find("thread.rename").unwrap();
    let saved_map = || Keymap::from_file(&saved.last(ftll_client::userdata::KEYBINDINGS).unwrap());
    assert_eq!(saved_map().chords(rename).next().unwrap().to_string(), "f7");
    rt.click("keys-defaults");
    rt.frame(1.0 / 60.0);
    rt.click("keys-cancel");
    rt.frame(1.0 / 60.0);
    assert!(rt.find("keys-reset-thread.rename").is_some());
    rt.click("keys-defaults");
    rt.frame(1.0 / 60.0);
    rt.click("keys-restore");
    rt.frame(1.0 / 60.0);
    assert!(saved_map().rules.is_empty());
    assert_eq!(
        rt.state.keys.keymap.chords(rename).next().unwrap().to_string(),
        "f2"
    );
}

#[test]
fn a_when_clause_decides_what_a_key_does_and_a_bad_file_says_why() {
    let keymap = Keymap::with_rules(
        vec![Rule {
            key: Some("mod+t".into()),
            command: "thread.new".into(),
            when: Some("!threadOpen".into()),
        }],
        Vec::new(),
    );
    let t = KeyEvent {
        key: Key::Command('t'),
        mods: CMD,
    };
    let new = find("thread.new");
    assert_eq!(keymap.resolve(&t, Context::default()), new);
    assert_eq!(
        keymap.resolve(&t, Context::default().with(Flag::ThreadOpen, true)),
        None
    );
    // An action's own clause holds for every key it has: Pin needs an open thread.
    let p = KeyEvent {
        key: Key::Command('p'),
        mods: Mods { shift: true, ..CMD },
    };
    assert_eq!(keymap.resolve(&p, Context::default()), None);
    let bad = Keymap::from_file(
        r#"[{"key": "mod+?+", "command": "thread.pin"}, {"key": "mod+y", "command": "nope"}]"#,
    );
    assert_eq!(bad.problems.len(), 2, "{:?}", bad.problems);
    assert!(
        Keymap::from_file("{").problems[0]
            .message(crate::theme::Language::English)
            .contains("isn't JSON")
    );
}

#[test]
fn quit_needs_a_second_press_or_a_held_key_and_the_dock_quits_at_once() {
    let (mut rt, _, _) = runtime(scenes::empty);
    let ask = |rt: &mut Runtime<State>, cmd: bool| {
        let answer = Arc::new(Mutex::new(None));
        let out = answer.clone();
        rt.update(move |s: &mut State, tx| {
            s.keys.quit.cmd_held = cmd;
            *out.lock().unwrap() = Some(super::quit::on_quit_request(s, QuitReason::User, tx));
        });
        rt.frame(1.0 / 60.0);
        answer.lock().unwrap().take().unwrap()
    };
    assert_eq!(
        ask(&mut rt, false),
        QuitResponse::Quit,
        "the Dock or a click quits"
    );
    assert_eq!(ask(&mut rt, true), QuitResponse::Defer, "⌘Q once waits");
    assert!(rt.find("quit-hint").is_some());
    assert_eq!(
        ask(&mut rt, true),
        QuitResponse::Quit,
        "a second ⌘Q, or its repeat, quits"
    );
    // Too late for a second press: the hint goes and the next press waits again.
    assert_eq!(ask(&mut rt, true), QuitResponse::Defer);
    rt.frame(super::quit::AGAIN + 0.1);
    rt.frame(1.0 / 60.0);
    assert!(rt.find("quit-hint").is_none());
    assert_eq!(ask(&mut rt, true), QuitResponse::Defer);
}

// MCP for everything
/// Every action the app offers is something an agent can do with FTLL's tools, or is named in
/// `ftll_mcp::coverage::APP_ACTIONS` as the app's own (its view, its look, its keys) with why.
#[test]
fn every_action_is_an_agents_tool_or_left_out_with_a_reason() {
    let missing: Vec<&str> = registry()
        .iter()
        .map(|action| action.id)
        .filter(|id| ftll_mcp::coverage::app_action(id).is_none())
        .collect();
    assert!(
        missing.is_empty(),
        "add these to ftll_mcp::coverage::APP_ACTIONS, with the tool action that does them or why agents \
         don't: {missing:?}"
    );
    let gone: Vec<&str> = ftll_mcp::coverage::APP_ACTIONS
        .iter()
        .map(|(id, _)| *id)
        .filter(|id| find(id).is_none())
        .collect();
    assert!(
        gone.is_empty(),
        "APP_ACTIONS lists actions the app no longer has: {gone:?}"
    );
}
