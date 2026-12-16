//! Palette and keybindings scenes: the palette before typing, with a query, on a thread and on
//! an action; Settings' keybindings page, at rest and with a conflict while a row records.

use rune::TextEdit;

use crate::app::State;
use crate::keys::find;

fn open(s: &mut State, query: &str) {
    if query.starts_with('>') {
        crate::search::scenes::background(s);
    } else {
        crate::scenes::sidebar_statuses(s);
        s.deselect();
    }
    s.palette.recents = vec!["thread:t-idle".into(), "action:view.search".into()];
    s.palette.open = true;
    s.palette.query = TextEdit::new(query);
    s.palette_refresh();
}

/// Nothing typed: recents, what waits on you, commands and the newest threads.
pub fn empty(s: &mut State) {
    open(s, "");
}

/// A query matching threads, a project and commands.
pub fn query(s: &mut State) {
    open(s, "mig");
}

/// A thread on top, the second row highlighted.
pub fn thread(s: &mut State) {
    open(s, "event log");
}

/// Actions only, one with keys, the cursor on it.
pub fn action(s: &mut State) {
    open(s, ">hide");
    s.palette_move(1);
}

pub fn no_command(s: &mut State) {
    open(s, ">hide all panes");
}

/// Settings on its keybindings page.
pub fn keybindings(s: &mut State) {
    crate::scenes::sidebar_statuses(s);
    s.open_settings(true);
}

/// The page with Pin moved onto ⌘K, which the palette has, and Rename waiting for its keys.
pub fn keybindings_conflict(s: &mut State) {
    keybindings(s);
    let chord = rune::Chord::parse("mod+k").expect("a chord");
    let rules = s.keys.keymap.rebound("thread.pin", &chord);
    s.set_keybindings(rules);
    s.keys.recording = find("thread.rename");
}
