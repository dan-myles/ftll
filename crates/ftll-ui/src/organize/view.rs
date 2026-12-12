//! The organize dialogs over the window: Snooze until a time the user types.

use rune::{El, Key, KeyEvent, Tx, col, row, text_input};

use crate::app::State;
use crate::theme::parts::{self, Keys, Look, Tone};
use crate::theme::{self, Theme, glass, radius, size, space, text};
use crate::widgets;

/// Examples the field suggests, each a press that fills it in.
const EXAMPLES: [&str; 4] = ["2h", "tomorrow 9am", "friday 17:00", "dec 24"];

fn custom_snooze(s: &State, th: &Theme) -> Option<El> {
    let dialog = s.organize.snooze.as_ref()?;
    let title = s
        .store
        .shell
        .thread(&dialog.thread)
        .map_or_else(|| "this thread".to_owned(), |t| format!("“{}”", t.title));
    let field = text_input(&dialog.field, th.text(text::UI))
        .key("snooze-custom-field")
        .label("Wake time")
        .placeholder("2h, tomorrow 9am, friday 17:00", th.ink3)
        .color(th.ink)
        .w_full()
        .px(space::X3)
        .py(space::X2)
        .radius(radius::CONTROL)
        .fill(th.well)
        .border(1.0, th.line_strong)
        .single_line()
        .on_edit(|s: &mut State| match &mut s.organize.snooze {
            Some(dialog) => &mut dialog.field,
            None => &mut s.git.scratch,
        })
        .on_submit(|s: &mut State, _| s.submit_custom_snooze());
    let reading = s.custom_snooze_reading();
    let typed = !dialog.field.text.trim().is_empty();
    // What the text reads as, said as it's typed: the wake time, or once there is something to
    // read, why it isn't one.
    let line = match &reading {
        Some(Ok((_, wakes))) => Some(
            row()
                .key("snooze-custom-wakes")
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(theme::icon::small(&theme::icon::CLOCK, th.ink2))
                .child(
                    text::para(th, format!("Wakes {wakes}"), text::UI)
                        .color(th.ink)
                        .grow(1.0)
                        .shrink(),
                ),
        ),
        Some(Err(why)) if typed => Some(
            row()
                .key("snooze-custom-error")
                .w_full()
                .gap(space::X2)
                .center_y()
                // A hint while typing, not a failure: no failure mark.
                .child(
                    text::para(th, why.clone(), text::UI)
                        .color(th.ink2)
                        .grow(1.0)
                        .shrink(),
                ),
        ),
        _ => None,
    };
    let examples = EXAMPLES.iter().fold(
        row().key("snooze-custom-examples").gap(space::X2).wrap(),
        |row, example| {
            let text = (*example).to_owned();
            row.child(
                parts::Button::new(*example)
                    .tone(Tone::Quiet)
                    .build(th)
                    .key(format!("snooze-example-{}", example.replace(' ', "-")))
                    .on_press(move |s: &mut State| {
                        if let Some(dialog) = &mut s.organize.snooze {
                            dialog.field = rune::TextEdit::new(&text);
                            dialog.field.focused = true;
                        }
                    }),
            )
        },
    );
    let ready = matches!(reading, Some(Ok(_)));
    let snooze = parts::Button::new("Snooze")
        .tone(Tone::Secondary)
        .keys(Keys::Return)
        .look(if ready { Look::Rest } else { Look::Disabled })
        .build(th)
        .key("snooze-custom-go")
        .on_press(State::submit_custom_snooze);
    Some(
        col()
            .key("snooze-custom")
            .role("dialog")
            .label("Snooze until")
            .w(size::DIALOG)
            .gap(space::X3)
            .child(text::para(th, "Snooze until…", text::TITLE).color(th.ink))
            .child(
                text::para(
                    th,
                    format!("{title} leaves the list until then. A question, an approval or a failure wakes it sooner."),
                    text::READ,
                )
                .color(th.ink2),
            )
            .child(field)
            .child(examples)
            .children(line)
            .child(
                parts::sheet_actions(th)
                    .child(
                        theme::button_keys(th, "snooze-custom-cancel", "Cancel", Tone::Quiet, Keys::Text("esc"))
                            .on_press(State::close_organize),
                    )
                    .child(snooze),
            ),
    )
}

// Thread groups (N1)
/// Put a thread in a group (a press on one there is, or a new name), or rename a group.
fn group_dialog(s: &State, th: &Theme) -> Option<El> {
    use super::GroupFor;
    let dialog = s.organize.group.as_ref()?;
    let (title, about, current) = match &dialog.purpose {
        GroupFor::Join(thread) => {
            let t = s.store.shell.thread(thread);
            let current = t.and_then(|t| t.group.clone());
            let title = if current.is_some() {
                "Move to group"
            } else {
                "Add to group"
            };
            let name = t.map_or_else(|| "This thread".to_owned(), |t| format!("“{}”", t.title));
            (
                title,
                format!("{name} lists under its group, with threads from any project or machine."),
                current,
            )
        }
        GroupFor::Rename(old) => (
            "Rename group",
            format!("Every thread in {old} moves to the new name."),
            None,
        ),
    };
    let joining = match &dialog.purpose {
        GroupFor::Join(thread) => Some(thread.clone()),
        GroupFor::Rename(_) => None,
    };
    // Groups there are, to pick with one press (not the one it's in).
    let picks = joining.as_ref().map(|thread| {
        let names: Vec<String> = s
            .group_names()
            .into_iter()
            .filter(|n| current.as_deref() != Some(n.as_str()))
            .take(8)
            .collect();
        names
            .into_iter()
            .fold(row().key("group-picks").gap(space::X2).wrap(), |row, name| {
                let (thread, pick) = (thread.clone(), name.clone());
                // The app's chip, washing under the pointer: a choice, pressed to join.
                row.child(
                    crate::theme::motion::hover(
                        parts::chip(th, &name, false, Look::Rest)
                            .key(format!("group-pick-{}", name.to_lowercase().replace(' ', "-")))
                            .role("button")
                            .label(format!("Join {name}"))
                            .focusable(true)
                            .hit(),
                        th.hover,
                    )
                    .on_press(move |s: &mut State| s.join_group(thread.clone(), pick.clone())),
                )
            })
    });
    let field = text_input(&dialog.field, th.text(text::UI))
        .key("group-field")
        .label("Group name")
        .placeholder(
            if joining.is_some() {
                "New group"
            } else {
                "Group name"
            },
            th.ink3,
        )
        .color(th.ink)
        .w_full()
        .px(space::X3)
        .py(space::X2)
        .radius(radius::CONTROL)
        .fill(th.well)
        .border(1.0, th.line_strong)
        .single_line()
        .on_edit(|s: &mut State| match &mut s.organize.group {
            Some(dialog) => &mut dialog.field,
            None => &mut s.git.scratch,
        })
        .on_submit(|s: &mut State, _| s.submit_group());
    let typed = ftll_protocol::sidebar::group_name(&dialog.field.text)
        .ok()
        .flatten()
        .is_some();
    let go = parts::Button::new(if joining.is_some() { "Add" } else { "Rename" })
        .tone(Tone::Secondary)
        .keys(Keys::Return)
        .look(if typed { Look::Rest } else { Look::Disabled })
        .build(th)
        .key("group-go")
        .on_press(State::submit_group);
    let error = dialog.error.as_ref().map(|error| {
        text::para(th, error.clone(), text::UI)
            .key("group-error")
            .color(th.ink2)
    });
    Some(
        col()
            .key("group-dialog")
            .role("dialog")
            .label(title)
            .w(size::DIALOG)
            .gap(space::X3)
            .child(text::para(th, title, text::TITLE).color(th.ink))
            .child(text::para(th, about, text::READ).color(th.ink2))
            .children(picks)
            .child(field)
            .children(error)
            .child(
                parts::sheet_actions(th)
                    .child(
                        theme::button_keys(th, "group-cancel", "Cancel", Tone::Quiet, Keys::Text("esc"))
                            .on_press(State::close_organize),
                    )
                    .child(go),
            ),
    )
}

/// The dialogs, over the window, while one is open or its glass is leaving.
pub fn overlays(s: &State, th: &Theme) -> Vec<El> {
    let leaving = s.appearance.blur.holder() == Some(super::GLASS);
    if s.organize.relocate.picker.is_some()
        || s.organize.import.preview.is_some()
        || (!s.organize.dialog() && !leaving)
    {
        return vec![widgets::solid_sheet(
            th,
            "organize-dialog",
            "organize-panel",
            |th| super::relocate::dialog(s, th).or_else(|| super::import::dialog(s, th)),
            State::close_organize,
        )];
    }
    let th = glass::admitted(th, s.organize.admission);
    let content = custom_snooze(s, &th)
        .or_else(|| group_dialog(s, &th))
        .or_else(|| super::identity::dialog(s, &th));
    vec![widgets::sheet(
        &th,
        "organize-dialog",
        super::GLASS,
        content,
        State::close_organize,
        State::admit_organize,
    )]
}

/// Escape closes the open dialog.
pub fn on_key(s: &mut State, key: &KeyEvent, _: &mut Tx) -> bool {
    if key.key == Key::Escape && s.organize.dialog() {
        s.close_organize();
        return true;
    }
    false
}
