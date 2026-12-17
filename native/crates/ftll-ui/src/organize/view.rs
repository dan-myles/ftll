//! The organize dialogs over the window: Snooze until a time the user types.

use crate::i18n::Translate;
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
        .map_or_else(|| th.tr("this thread").to_owned(), |t| format!("“{}”", t.title));
    let field = text_input(&dialog.field, th.text(text::UI))
        .key("snooze-custom-field")
        .label(th.tr("Wake time"))
        .placeholder(th.tr("2h, tomorrow 9am, friday 17:00"), th.ink3)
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
                    text::para(
                        th,
                        localized!(th, "Wakes {wakes}", "Se reactivará {wakes}"),
                        text::UI,
                    )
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
            let text = th.tr(example).to_owned();
            row.child(
                parts::Button::new(th.tr(example))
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
    let snooze = parts::Button::new(th.tr("Snooze"))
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
            .label(th.tr("Snooze until"))
            .w(size::DIALOG)
            .gap(space::X3)
            .child(text::para(th, th.tr("Snooze until…"), text::TITLE).color(th.ink))
            .child(
                text::para(
                    th,
                    localized!(th, "{title} leaves the list until then. A question, an approval or a failure wakes it sooner.", "{title} dejará de aparecer en la lista hasta entonces. Se reactivará antes si hay una pregunta, una solicitud de aprobación o un error."),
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
                        theme::button_keys(th, "snooze-custom-cancel", th.tr("Cancel"), Tone::Quiet, Keys::Text("esc"))
                            .on_press(State::close_organize),
                    )
                    .child(snooze),
            ),
    )
}

/// All project dialogs share one glass layer, including the exit.
pub fn overlay(s: &State, th: &Theme, window: (f32, f32)) -> El {
    let th = &glass::admitted(th, s.organize.admission);
    let thread = super::threads::dialog(s, th, window);
    let surface = if thread.is_some() {
        glass::dialog
    } else {
        glass::sheet
    };
    let content = thread
        .or_else(|| custom_snooze(s, th))
        .or_else(|| super::identity::dialog(s, th))
        .or_else(|| super::relocate::dialog(s, th))
        .or_else(|| super::import::dialog(s, th));
    widgets::text_sheet_with(
        th,
        "organize-dialog",
        super::GLASS,
        content,
        State::close_organize,
        State::admit_organize,
        surface,
    )
}

pub fn on_key(s: &mut State, key: &KeyEvent, _: &mut Tx) -> bool {
    if key.key == Key::Escape && s.organize.dialog() {
        s.close_organize();
        return true;
    }
    if key.key == Key::Enter && s.organize.action.is_some() {
        s.submit_thread_action();
        return true;
    }
    false
}
