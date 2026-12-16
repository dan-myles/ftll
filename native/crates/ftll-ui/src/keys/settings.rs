//! Settings' keybindings page: every action by group with its keys, which are rebound by
//! pressing the row and then the new keys. Keys two actions share where both can fire are
//! flagged on both rows; a changed row can go back to its default. What it writes is the
//! user's `keybindings.json`, which can also be edited by hand.

use crate::i18n::Translate;
use crate::settings::view::notice;
use ftll_design::theme::brand;
use rune::{Chord, El, Key, KeyEvent, Tx, col, row, text_input};

use super::{Group, registry};
use crate::app::State;
use crate::theme::{self, Theme, glass, icon, motion, parts, parts::Tone, space, text};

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
            .px(12.)
            .py(6.)
            .border(1., brand::palette(th).input)
            .radius(brand::RADIUS_FIELD)
            .child(
                text::line(
                    th,
                    localized!(th, "Press keys…", "Pulsa las teclas…"),
                    brand::geist(14., 500., 21.),
                )
                .color(th.ink),
            )
            .child(parts::cursor(th, 14.0 * th.text_scale));
    }
    let map = &s.keys.keymap;
    let mut chords = map.chords(action).peekable();
    if chords.peek().is_none() {
        return text::line(th, th.tr("Not bound"), text::UI).color(th.ink3);
    }
    row()
        .gap(space::X1)
        .center_y()
        .flex_wrap()
        .children(chords.map(|chord| {
            let conflict = map.conflicts.iter().any(|c| {
                (c.actions.0 == action || c.actions.1 == action)
                    && Chord::parse(&c.chord)
                        .is_ok_and(|other| chord.same_keys(&other, rune::KeyPlatform::current()))
            });
            row()
                .px(8.)
                .py(3.)
                .border(1., th.line)
                .radius(theme::radius::EXCERPT)
                .child(
                    text::line(th, chord.label(), brand::mono(12., 400., 18.)).color(if conflict {
                        brand::palette(th).signal
                    } else {
                        th.ink2
                    }),
                )
        }))
}

fn action_row(s: &State, th: &Theme, index: usize) -> El {
    let a = registry()[index];
    let conflicts: Vec<&str> = s
        .keys
        .keymap
        .conflicts_of(index)
        .map(|other| th.tr(registry()[other].title))
        .collect();
    let changed = s.keys.keymap.rules.iter().any(|r| r.target() == a.id);
    let recording = s.keys.recording == Some(index);
    let mut info = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .child(text::clipped(th, th.tr(a.title), brand::geist(15., 500., 23.)).color(th.ink));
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
        .min_h(58.)
        .border_sides(glass::TOP, th.line)
        .py(space::X1)
        .gap(13.)
        .center_y()
        .help(th.tr("Press an action, then its new keys. Backspace leaves it unbound, esc keeps what it had. The same list is in keybindings.json in FTLL's data folder."));
    let line = if recording {
        theme::glass::lit(th, line)
    } else {
        theme::motion::hover(line, th.hover)
    };
    line.on_press(move |s: &mut State| {
        s.settings.preference = None;
        s.keys.recording = Some(index);
    })
    .child(info)
    .children(changed.then(|| {
        parts::Button::new(th.tr("Reset"))
            .tone(parts::Tone::Quiet)
            .build(th)
            .key(format!("keys-reset-{id}"))
            .on_press(move |s: &mut State| {
                let rules = s.keys.keymap.reset(id);
                s.keys.recording = None;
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
        self.keys.recording = None;
        self.set_keybindings(rules);
    }
}

fn heading(s: &State, th: &Theme) -> El {
    let about = if cfg!(target_os = "macos") {
        localized!(th, "Shortcuts on this Mac.", "Atajos en este Mac.")
    } else {
        localized!(th, "Shortcuts on this device.", "Atajos en este dispositivo.")
    };
    let changed = !s.keys.keymap.rules.is_empty() || !s.keys.keymap.problems.is_empty();
    row()
        .w_full()
        .center_y()
        .gap(12.)
        .flex_wrap()
        .child(
            col()
                .grow(1.)
                .gap(6.)
                .child(text::line(th, th.tr("Keybindings"), brand::PAGE_TITLE).color(th.ink))
                .child(text::para(th, about, brand::geist(15., 400., 23.)).color(th.ink2)),
        )
        .child(
            parts::Button::new(localized!(
                th,
                "Restore defaults",
                "Restaurar valores predeterminados"
            ))
            .tone(Tone::Secondary)
            .look(if changed {
                parts::Look::Rest
            } else {
                parts::Look::Disabled
            })
            .build(th)
            .key("keys-defaults")
            .on_press(move |s: &mut State| {
                if changed {
                    s.keys.recording = None;
                    s.settings.toggle_preference("keys-defaults");
                }
            }),
        )
}

fn filter(s: &State, th: &Theme) -> El {
    let edit = &s.keys.filter;
    let hint = localized!(th, "Find a command", "Buscar un comando");
    glass::well(th, row(), brand::RADIUS_FIELD)
        .w_full()
        .h(46.)
        .px(14.)
        .gap(12.)
        .center_y()
        .child(rune::icon(&icon::SEARCH, icon::QUERY).color(th.ink2))
        .child(
            text_input(edit, th.text(brand::geist(15., 400., 23.)))
                .key("keys-filter")
                .label(&hint)
                .placeholder(hint, th.ink2)
                .color(th.ink)
                .grow(1.)
                .min_w(0.)
                .single_line()
                .on_focus_change(|s: &mut State, focused, _| {
                    if focused {
                        s.keys.recording = None;
                    }
                })
                .on_edit(|s: &mut State| &mut s.keys.filter),
        )
        .children(crate::search::clear_button(th, "keys-filter", edit, |s| {
            s.keys.recording = None;
            s.keys.filter = Default::default();
        }))
        .child(
            text::line(
                th,
                if cfg!(target_os = "macos") {
                    "⌘ F"
                } else {
                    "Ctrl F"
                },
                brand::mono(12., 400., 18.),
            )
            .color(th.ink2),
        )
}

fn conflict(s: &State, th: &Theme) -> Option<El> {
    // User bindings precede defaults, most recent first. Reset only the winning command.
    let clash = s.keys.keymap.conflicts.first()?;
    let chord = Chord::parse(&clash.chord).ok()?.label();
    let (first, second) = clash.actions;
    let id = registry()[first].id;
    let a = th.tr(registry()[first].title);
    let b = th.tr(registry()[second].title);
    let reset = theme::button(th, "keys-clash-reset", th.tr("Reset"), Tone::Secondary)
        .label(localized!(th, "Reset {a}", "Restablecer {a}"))
        .on_press(move |s: &mut State| {
            s.keys.recording = None;
            s.set_keybindings(s.keys.keymap.reset(id));
        });
    Some(motion::unfold(
        notice(
            th,
            parts::Lamp::Signal,
            &localized!(th, "{chord} is already in use", "{chord} ya está en uso"),
            &localized!(
                th,
                "{a} and {b} share this shortcut.",
                "{a} y {b} comparten este atajo."
            ),
            reset,
        )
        .key("keys-clash"),
    ))
}

fn confirm_restore(th: &Theme) -> El {
    let actions = row()
        .gap(8.)
        .child(
            theme::button(th, "keys-cancel", th.tr("Cancel"), Tone::Quiet)
                .on_press(|s: &mut State| s.settings.preference = None),
        )
        .child(
            theme::button(th, "keys-restore", th.tr("Reset"), Tone::Secondary).on_press(|s: &mut State| {
                s.settings.preference = None;
                s.keys.recording = None;
                s.set_keybindings(Vec::new());
            }),
        );
    motion::unfold(notice(
        th,
        parts::Lamp::Signal,
        &localized!(th, "Reset all shortcuts?", "¿Restablecer todos los atajos?"),
        &localized!(
            th,
            "This removes all custom rules from keybindings.json.",
            "Se eliminarán todas las reglas personalizadas de keybindings.json."
        ),
        actions,
    ))
}

pub fn page(s: &State, th: &Theme) -> El {
    let query = s
        .keys
        .filter
        .text
        .trim()
        .chars()
        .take(ftll_protocol::settings::MAX_QUERY)
        .collect::<String>()
        .to_lowercase();
    let mut groups = std::collections::BTreeMap::new();
    const FIRST: [&str; 6] = [
        "thread.new",
        "thread.pin",
        "thread.rename",
        "thread.archive",
        super::actions::PALETTE,
        "thread.find",
    ];
    for (index, a) in registry().iter().enumerate() {
        if !query.is_empty()
            && !query
                .split_whitespace()
                .all(|word| th.tr(a.title).to_lowercase().contains(word))
            && !a.id.to_lowercase().contains(&query)
            && !s
                .keys
                .keymap
                .chords(index)
                .any(|c| c.label().to_lowercase().contains(&query) || c.to_string().contains(&query))
        {
            continue;
        }
        let rank = FIRST.iter().position(|&id| id == a.id);
        let group = if rank.is_some() { Group::Threads } else { a.group };
        groups
            .entry((group != Group::Threads, group))
            .or_insert_with(Vec::new)
            .push((rank.unwrap_or(FIRST.len()), index));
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
        .gap(23.)
        .on_key_preview(on_key_preview)
        .child(heading(s, th))
        .child(filter(s, th))
        .children(problems)
        .children(if s.settings.preference == Some("keys-defaults") {
            Some(confirm_restore(th))
        } else {
            conflict(s, th)
        })
        .children(groups.is_empty().then(|| {
            text::para(
                th,
                localized!(th, "No matching commands", "Ningún comando coincide"),
                text::UI,
            )
            .key("keys-empty")
            .color(th.ink2)
        }))
        .child(
            col()
                .key("keys-list")
                .w_full()
                .gap(23.)
                .children(groups.into_iter().map(|((_, group), mut entries)| {
                    entries.sort_unstable();
                    col()
                        .gap(13.)
                        .w_full()
                        .child(text::line(th, th.tr(group.title()), brand::SECTION).color(th.ink))
                        .child(
                            col()
                                .w_full()
                                .children(entries.into_iter().map(|(_, i)| action_row(s, th, i))),
                        )
                })),
        )
}
