//! The app menu bar: FTLL, File, Edit, View, Window and Help, every item an action from the
//! registry with the keys it has now. Rune's standard menus give Edit its text commands and
//! Window its Minimize and Zoom; macOS gives the FTLL menu About, Hide and Quit. An item is
//! enabled while its action applies, and set again whenever that or its keys change.

use crate::i18n::Translate;
use rune::{MenuItem, Shortcut, Tx};

use super::{find, registry, when};
use crate::app::State;

/// `(menu, action ids)`, `None` for a separator. The FTLL menu is the app menu.
pub const MENUS: &[(&str, &[Option<&str>])] = &[
    (
        "FTLL",
        &[Some("settings.open"), Some(super::actions::KEYBINDINGS)],
    ),
    (
        "File",
        &[
            Some("thread.new"),
            Some("thread.newScratch"),
            Some("project.add"),
            None,
            Some("thread.rename"),
            Some("thread.pin"),
            Some("thread.settle"),
            Some("thread.markUnread"),
            Some("thread.copyId"),
            // Organize (N1)
            Some("thread.copyLink"),
            Some("thread.archive"),
            None,
            Some("thread.close"),
        ],
    ),
    ("Edit", &[Some("thread.find")]),
    (
        "View",
        &[
            Some(super::actions::PALETTE),
            None,
            Some("sidebar.toggle"),
            Some("terminal.toggle"),
            Some("diff.toggle"),
            None,
            Some("view.inbox"),
            Some("view.threads"),
            Some("view.search"),
            Some("machines.show"),
            None,
            Some("theme.system"),
            Some("theme.dark"),
            Some("theme.light"),
        ],
    ),
    (
        "Window",
        &[
            Some("thread.next"),
            Some("thread.previous"),
            Some("navigation.back"),
            Some("navigation.forward"),
        ],
    ),
    (
        "Help",
        &[Some(super::actions::KEYBINDINGS), Some(super::actions::PALETTE)],
    ),
];

/// One item as the bar shows it: its menu, title, keys, and whether it applies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    pub menu: &'static str,
    pub action: Option<usize>,
    pub title: &'static str,
    pub keys: Option<String>,
    pub enabled: bool,
}

/// The bar as it is now.
pub fn shown(s: &State) -> Vec<Shown> {
    let context = when::Context::of(s);
    let mut out = Vec::new();
    for (menu, items) in MENUS {
        for item in *items {
            out.push(match item.and_then(find) {
                Some(index) => {
                    let a = registry()[index];
                    Shown {
                        menu,
                        action: Some(index),
                        title: s.tr(a.title),
                        keys: s.keys.keymap.chords(index).next().map(ToString::to_string),
                        enabled: a
                            .when
                            .is_none_or(|w| when::When::parse(w).is_ok_and(|w| w.holds(context))),
                    }
                }
                None => Shown {
                    menu,
                    action: None,
                    title: "",
                    keys: None,
                    enabled: true,
                },
            });
        }
    }
    out
}

fn item(shown: &Shown) -> MenuItem<State> {
    let Some(index) = shown.action else {
        return MenuItem::separator().menu(shown.menu);
    };
    let a = registry()[index];
    let mut item = MenuItem::with_action(shown.title, move |s: &mut State, tx: &mut Tx| {
        s.run_action(index, tx);
    })
    .id(format!("{}:{}", shown.menu, a.id))
    .enabled(shown.enabled)
    // The window's keys come first: a field keeps ⌘F's text, and a press runs the action once,
    // through the keymap, whose `when` it obeys.
    .keys_first();
    if shown.menu != "FTLL" {
        item = item.menu(shown.menu);
    }
    if let Some(shortcut) = shown.keys.as_deref().and_then(|k| k.parse::<Shortcut>().ok()) {
        item = item.key_equivalent(shortcut);
    }
    item
}

/// Sets the bar again if what it shows changed: the keys, or which actions apply.
pub fn sync(s: &mut State) {
    let Some(app) = s.keys.app.clone() else { return };
    let key = (s.keys.keymap.generation, when::Context::of(s), s.language());
    if s.keys.menu_shown == Some(key) {
        return;
    }
    if s.keys
        .menu_shown
        .is_none_or(|(_, _, language)| language != s.language())
    {
        crate::i18n::native::install(s.language());
    }
    s.keys.menu_shown = Some(key);
    // Where the platform has no menu bar (Linux) the keys still work; nothing to say.
    let _ = app.set_menu(shown(s).iter().map(item));
}
