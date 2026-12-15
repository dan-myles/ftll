//! The Files panel's actions in the one registry (`crate::keys::actions`): Go to file, Search in
//! files, the Files tab, and the right panel as a whole: show or hide it on its last tab, and
//! step through its tabs.

use rune::Tx;

use crate::app::State;
use crate::git::Tab;
use crate::keys::actions::{Action, Group};

/// Its actions' ids, stable for the keybindings file.
pub const GOTO: &str = "filePicker.toggle";
pub const SEARCH: &str = "projectSearch.toggle";
pub const FILES: &str = "files.toggle";
pub const PANEL: &str = "rightPanel.toggle";
pub const NEXT: &str = "rightPanel.nextTab";
pub const PREVIOUS: &str = "rightPanel.previousTab";
pub const OPEN_FAVORITE: &str = "editor.openFavorite";

const fn action(
    id: &'static str,
    title: &'static str,
    keys: &'static [&'static str],
    when: Option<&'static str>,
    run: fn(&mut State, &mut Tx),
) -> Action {
    Action {
        id,
        title,
        group: Group::View,
        keys,
        when,
        palette: true,
        run,
    }
}

/// The Files panel's slice of [`crate::keys::actions::AREAS`].
pub const ACTIONS: &[Action] = &[
    action(GOTO, "Go to file", &["mod+p"], Some("threadOpen"), |s, tx| {
        s.toggle_goto(tx)
    }),
    action(
        SEARCH,
        "Search in files",
        &["mod+shift+f"],
        Some("threadOpen"),
        |s, tx| s.files_show_search(tx),
    ),
    action(
        FILES,
        "Show or hide the files",
        &["mod+alt+f"],
        Some("threadOpen"),
        |s, _| s.toggle_panel(Tab::Files),
    ),
    action(
        PANEL,
        "Show or hide the right panel",
        &["mod+alt+b"],
        Some("threadOpen"),
        |s, _| s.panel_toggle(),
    ),
    action(
        NEXT,
        "Next panel tab",
        &["mod+alt+]"],
        Some("threadOpen"),
        |s, _| s.panel_step(1),
    ),
    action(
        PREVIOUS,
        "Previous panel tab",
        &["mod+alt+["],
        Some("threadOpen"),
        |s, _| s.panel_step(-1),
    ),
    action(
        OPEN_FAVORITE,
        "Open the file in the favourite editor",
        &["mod+o"],
        Some("threadOpen"),
        |s, _| {
            if let Some(editor) = s.files_favorite().map(|e| e.id.clone()) {
                s.files_open_in(editor);
            }
        },
    ),
];
