//! Sidebar shortcuts, after T3 Code's defaults. They reach here only when the focused control
//! didn't use the key, so typing in a field never triggers them.

use rune::{Chord, KeyEvent, Tx};

use crate::app::State;

type Action = fn(&mut State, &mut Tx);

/// `(chord, what it does)`. Jump-to-N is handled beside these.
const SHORTCUTS: &[(&str, Action)] = &[
    ("mod+z", |s, _| {
        s.undo();
    }),
    ("mod+shift+]", |s, _| s.step_thread(1)),
    ("mod+shift+[", |s, _| s.step_thread(-1)),
    ("mod+shift+p", |s, _| on_selected(s, State::toggle_pin)),
    ("mod+shift+s", |s, _| on_selected(s, State::toggle_settle)),
    ("mod+shift+f", |_, tx| tx.focus("sidebar-search", true)),
    ("mod+shift+c", |s, tx| {
        if let Some(id) = &s.selected {
            tx.copy(id.to_string());
        }
    }),
    ("f2", |s, _| on_selected(s, State::start_rename)),
];

fn on_selected(s: &mut State, action: fn(&mut State, ftll_protocol::ThreadId)) {
    if let Some(id) = s.selected.clone() {
        action(s, id);
    }
}

fn matches(chord: &str, key: &KeyEvent) -> bool {
    Chord::parse(chord).is_ok_and(|chord| chord.matches(key))
}

pub fn on_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    if let Some((_, action)) = SHORTCUTS.iter().find(|(chord, _)| matches(chord, key)) {
        action(s, tx);
        return true;
    }
    for n in 1..=9 {
        if matches(&format!("mod+{n}"), key) {
            s.jump_to(n);
            return true;
        }
    }
    false
}
