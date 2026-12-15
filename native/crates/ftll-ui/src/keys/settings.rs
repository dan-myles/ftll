//! Settings' keybindings page: every action by group with its keys, which are rebound by
//! pressing the row and then the new keys. Keys two actions share where both can fire are
//! flagged on both rows; a changed row can go back to its default. What it writes is the
//! user's `keybindings.json`, which can also be edited by hand.

use crate::i18n::Translate;
use rune::{Chord, El, Key, KeyEvent, Tx, col, el, row};

use super::{Group, registry};
use crate::app::State;
use crate::theme::{self, Theme, parts, size, space, text};

/// The chord a press names, for recording: `None` for a press that can't be a binding (a
/// modifier alone, or a bare key that types).
pub fn chord_of(key: &KeyEvent) -> Option<Chord> {
    let name = match &key.key {
        Key::Command(c) => c.to_string(),
        Key::Text(t) if t.chars().count() == 1 => {
            let c = t.chars().next()?;
            if c == ' ' {
                "space".into()
            } else {
                c.to_lowercase().to_string()
            }
        }
        Key::Function(n) => format!("f{n}"),
        Key::Enter => "enter".into(),
        Key::Tab => "tab".into(),
        Key::Backspace => "backspace".into(),
        Key::Delete => "delete".into(),
        Key::Left => "left".into(),
        Key::Right => "right".into(),
        Key::Up => "up".into(),
        Key::Down => "down".into(),
        Key::Home => "home".into(),
        Key::End => "end".into(),
        Key::PageUp => "pageup".into(),
        Key::PageDown => "pagedown".into(),
        _ => return None,
    };
    let m = key.mods;
    let chorded = m.cmd || m.ctrl || m.alt;
    // A bare key that types, or Shift with one, would take that character from every field.
    if !chorded && !matches!(key.key, Key::Function(_)) {
        return None;
    }
    let name = match name.as_str() {
        "+" => "plus".to_owned(),
        "," => "comma".to_owned(),
        _ => name,
    };
    let mut spec = String::new();
    if m.cmd {
        spec.push_str("mod+");
    }
    // Off macOS Ctrl is the primary modifier, which `mod` already says.
    if m.ctrl && cfg!(target_os = "macos") {
        spec.push_str("ctrl+");
    }
    if m.alt {
        spec.push_str("alt+");
    }
    if m.shift {
        spec.push_str("shift+");
    }
    spec.push_str(&name);
    Chord::parse(&spec).ok()
}

/// While a row records, its keys come here before anything else takes them.
pub fn on_key_preview(s: &mut State, key: &KeyEvent, _: &mut Tx) -> bool {
    let Some(action) = s.keys.recording else {
        return false;
    };
    match key.key {
        Key::Escape => s.keys.recording = None,
        Key::Modifier { .. } => return false,
        Key::Backspace | Key::Delete if !(key.mods.cmd || key.mods.ctrl || key.mods.alt) => {
            let id = registry()[action].id;
            let mut rules = s.keys.keymap.reset(id);
            rules.push(super::keymap::Rule::unbind(id));
            s.keys.recording = None;
            s.set_keybindings(rules);
        }
        _ => {
            let Some(chord) = chord_of(key) else {
                return true;
            };
            let rules = s.keys.keymap.rebound(registry()[action].id, &chord);
            s.keys.recording = None;
            s.set_keybindings(rules);
        }
    }
    true
}

fn caps(s: &State, th: &Theme, action: usize) -> El {
    if s.keys.recording == Some(action) {
        return row()
            .key("keys-recording")
            .gap(space::X1)
            .center_y()
            .child(text::line(th, th.tr("Press keys"), text::UI).color(th.ink))
            .child(parts::cursor(th, 14.0 * th.text_scale));
    }
    let chords: Vec<String> = s.keys.keymap.chords(action).map(Chord::label).collect();
    if chords.is_empty() {
        return text::line(th, th.tr("Not bound"), text::UI).color(th.ink3);
    }
    row()
        .gap(space::X1)
        .center_y()
        .children(chords.iter().map(|c| parts::key_cap_label(th, c)))
}

fn action_row(s: &State, th: &Theme, index: usize) -> El {
    let a = registry()[index];
    let others: Vec<usize> = s.keys.keymap.conflicts_of(index).collect();
    let conflicts: Vec<&str> = others
        .iter()
        .map(|&other| th.tr(registry()[other].title))
        .collect();
    let changed = s.keys.keymap.rules.iter().any(|r| r.target() == a.id);
    let recording = s.keys.recording == Some(index);
    let mut info = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .child(text::clipped(th, th.tr(a.title), text::UI).color(th.ink));
    // A shared key isn't a failure (the first binding wins), so it is said plainly, with the
    // one fix beside it.
    if !conflicts.is_empty() {
        let id = a.id;
        info = info.child(
            row()
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(
                    text::para(
                        th,
                        localized!(
                            th,
                            "Same keys as {}",
                            "Mismas teclas que {}",
                            conflicts.join(", ")
                        ),
                        text::UI,
                    )
                    .key(format!("keys-conflict-{id}"))
                    .color(th.ink2)
                    .shrink(),
                )
                .child(
                    parts::Button::new(th.tr("Unbind the other"))
                        .tone(parts::Tone::Quiet)
                        .build(th)
                        .key(format!("keys-unbind-other-{id}"))
                        .on_press(move |s: &mut State| s.unbind_others(index)),
                ),
        );
    }
    let id = a.id;
    let line = row()
        .key(format!("keys-{id}"))
        .role("button")
        .label(localized!(
            th,
            "Change keys for {}",
            "Cambiar atajo de {}",
            th.tr(a.title)
        ))
        .focusable(true)
        .hit()
        .w_full()
        .min_h(size::ROW)
        // Under its group's label: the same inset.
        .px(space::X3)
        .py(space::X1)
        .gap(space::X3)
        .center_y()
        .radius(theme::radius::CONTROL);
    let line = if recording {
        theme::glass::lit(th, line)
    } else {
        theme::motion::hover(line, th.hover)
    };
    line.on_press(move |s: &mut State| s.keys.recording = Some(index))
        .child(info)
        .children(changed.then(|| {
            parts::Button::new(th.tr("Reset"))
                .tone(parts::Tone::Quiet)
                .build(th)
                .key(format!("keys-reset-{id}"))
                .on_press(move |s: &mut State| {
                    let rules = s.keys.keymap.reset(id);
                    s.set_keybindings(rules);
                })
        }))
        .child(caps(s, th, index))
}

impl State {
    /// Takes `action`'s keys off every other action that shares them where both can fire.
    pub fn unbind_others(&mut self, action: usize) {
        let keymap = &self.keys.keymap;
        let mut rules = keymap.rules.clone();
        for conflict in keymap
            .conflicts
            .iter()
            .filter(|c| c.actions.0 == action || c.actions.1 == action)
        {
            let other = if conflict.actions.0 == action {
                conflict.actions.1
            } else {
                conflict.actions.0
            };
            let Ok(chord) = Chord::parse(&conflict.chord) else {
                continue;
            };
            let with = super::Keymap {
                rules,
                ..super::Keymap::default()
            };
            rules = with.without(registry()[other].id, &chord);
        }
        self.set_keybindings(rules);
    }
}

/// The page: a line on how it works, what the file had wrong, then every action by group.
pub fn page(s: &State, th: &Theme) -> El {
    let mut list = col().key("keys-list").w_full();
    let mut group: Option<Group> = None;
    for (index, a) in registry().iter().enumerate() {
        if group != Some(a.group) {
            group = Some(a.group);
            list = list.child(parts::list_group(th, th.tr(a.group.title())));
        }
        list = list.child(action_row(s, th, index));
    }
    let problems = s.keys.keymap.problems.iter().map(|p| {
        text::para(
            th,
            format!("keybindings.json: {}", p.message(th.language)),
            text::UI,
        )
        .color(th.fail)
        .w_full()
    });
    col()
        .key("keys-page")
        .w_full()
        .gap(space::X2)
        .on_key_preview(on_key_preview)
        .child(
            text::para(
                th,
                th.tr(
                    "Press an action, then its new keys. Backspace leaves it unbound, esc keeps what it had. \
                 The same list is in keybindings.json in FTLL's data folder.",
                ),
                text::UI,
            )
            .color(th.ink3),
        )
        .children(problems)
        .child(
            col()
                .w_full()
                .max_h(420.0)
                .shrink()
                .min_h(0.0)
                .scroll(rune::ScrollSpec { stick_bottom: false })
                .child(list),
        )
        .child(el().h(0.0))
}
