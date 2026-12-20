//! The organize dialogs over the window: Snooze until a time the user types.

use crate::i18n::Translate;
use crate::theme::font;
use rune::{El, Key, KeyEvent, Tx, col, row, text_input};

use crate::app::State;
use crate::theme::parts::{self, Tone};
use crate::theme::{Theme, glass, motion, space, text};
use crate::widgets;
use ftll_design::theme::brand::palette;

/// Examples the field suggests, each a press that fills it in.
const EXAMPLES: [&str; 4] = ["2h", "tomorrow 9am", "friday 17:00", "dec 24"];

fn custom_snooze(s: &State, th: &Theme, window: (f32, f32)) -> Option<El> {
    let dialog = s.organize.snooze.as_ref()?;
    let typed = !dialog.field.text.trim().is_empty();
    let field = text_input(&dialog.field, th.text(font::TEXT))
        .key("snooze-custom-field")
        .placeholder(th.tr("2h, tomorrow 9am, friday 17:00"), th.ink3)
        .on_edit(|s: &mut State| match &mut s.organize.snooze {
            Some(dialog) => &mut dialog.field,
            None => &mut s.git.scratch,
        })
        .on_submit(|s: &mut State, _| s.submit_custom_snooze());
    let mut body = col().w_full().gap(21.).child(super::threads::labelled(
        th,
        localized!(th, "Remind me", "Recordarme"),
        field,
    ));
    let reading = s.custom_snooze_reading()?;
    let invalid = typed && reading.is_err();
    if typed {
        let (key, lamp, message, detail) = match reading {
            Ok((_, wakes)) => {
                let zone = s
                    .organize
                    .zone
                    .as_ref()?
                    .iana_name()
                    .and_then(|n| n.rsplit('/').next())
                    .map(|name| name.replace('_', " "));
                let detail = match zone {
                    Some(zone) => localized!(th, "{zone} time", "Hora de {zone}"),
                    None => localized!(th, "Local time", "Hora local"),
                };
                ("snooze-custom-wakes", parts::Lamp::Live, wakes, detail)
            }
            Err(why) => (
                "snooze-custom-error",
                parts::Lamp::Signal,
                why,
                localized!(
                    th,
                    "Try “Friday at 2 PM” or “in 30 minutes”.",
                    "Prueba «viernes a las 14:00» o «en 30 minutos»."
                ),
            ),
        };
        body = body.child(motion::screen(
            row()
                .key(key)
                .w_full()
                .center_y()
                .gap(14.)
                .py(18.)
                .border_sides([1., 0., 1., 0.], palette(th).border)
                .child(parts::lamp(th, lamp, 7.))
                .child(
                    col()
                        .grow(1.)
                        .shrink()
                        .gap(3.)
                        .child(text::para(th, message, text::SCRIPT_TITLE).color(th.ink))
                        .child(text::para(th, detail, text::ACTIVITY).color(th.ink2)),
                ),
        ));
    }
    if !typed || dialog.retry.as_ref() == Some(&dialog.field.text) {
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
                                dialog.retry = None;
                                dialog.field = rune::TextEdit::new(&text);
                                dialog.field.focused = true;
                            }
                        }),
                )
            },
        );
        body = body.child(examples);
    }
    let (title, action) = if invalid {
        (
            localized!(th, "Choose a future time", "Elige una hora futura"),
            th.tr("Try again"),
        )
    } else {
        (localized!(th, "Snooze thread", "Posponer hilo"), th.tr("Snooze"))
    };
    Some(
        widgets::FormSheet {
            key: "snooze-custom",
            title,
            body,
            confirm: widgets::FormSheet::primary(th, "snooze-custom-go", action.into(), typed, |s, tx| {
                s.submit_custom_snooze();
                if s.organize.snooze.is_some() {
                    tx.focus("snooze-custom-field", false);
                }
            }),
            cancel: "snooze-custom-cancel",
        }
        .build(th, window, "snooze-dismiss", State::close_organize),
    )
}

/// All project dialogs share one glass layer, including the exit.
pub fn overlay(s: &State, th: &Theme, window: (f32, f32)) -> El {
    let th = &glass::admitted(th, s.organize.admission);
    let form = super::threads::dialog(s, th, window)
        .or_else(|| custom_snooze(s, th, window))
        .or_else(|| super::identity::details(s, th, window))
        .or_else(|| super::identity::dialog(s, th, window));
    let surface = if form.is_some() {
        glass::dialog
    } else {
        glass::sheet
    };
    let content = form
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
    if key.key == Key::Enter && s.organize.details.is_some() {
        s.edit_project_details();
        return true;
    }
    if key.key == Key::Enter && s.organize.action.is_some() {
        s.submit_thread_action();
        return true;
    }
    false
}
