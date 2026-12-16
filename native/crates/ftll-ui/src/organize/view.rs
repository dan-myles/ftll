//! Thread and project sheets share the same modal layer.

use crate::i18n::Translate;
use rune::{El, Key, KeyEvent, Tx, col, row};

use super::sheet::{actions, field, labelled, sheet};
use crate::app::State;
use crate::theme::parts::{self, Keys, Look, Tone};
use crate::theme::{self, Theme, glass, motion, space, text};
use crate::widgets;
use ftll_design::theme::brand;

/// Examples the field suggests, each a press that fills it in.
const EXAMPLES: [&str; 4] = ["2h", "tomorrow 9am", "friday 17:00", "dec 24"];

pub(super) fn cancel(th: &Theme, key: &'static str) -> El {
    theme::button(th, key, th.tr("Cancel"), Tone::Quiet).on_press(State::close_organize)
}

fn rename(s: &State, th: &Theme) -> Option<El> {
    s.organize.renaming.as_ref()?;
    let label = localized!(th, "Thread name", "Nombre del hilo");
    let edit = &s.organize.rename;
    let input = field(th, edit, "rename", &label, "", false)
        .on_edit(|s: &mut State| &mut s.organize.rename)
        .on_submit(|s: &mut State, _| s.commit_rename());
    let go = parts::Button::new(th.tr("Rename"))
        .tone(Tone::Primary)
        .keys(Keys::Return)
        .look(if edit.text.trim().is_empty() {
            Look::Disabled
        } else {
            Look::Rest
        })
        .build(th)
        .key("rename-go")
        .on_press(State::commit_rename);
    Some(
        sheet(th, "rename-thread", th.tr("Rename thread"))
            .child(labelled(th, &label, input))
            .child(actions(th).child(cancel(th, "rename-cancel")).child(go)),
    )
}

fn custom_snooze(s: &State, th: &Theme) -> Option<El> {
    let dialog = s.organize.snooze.as_ref()?;
    let p = brand::palette(th);
    let label = localized!(th, "Remind me", "Recordarme");
    let input = field(
        th,
        &dialog.field,
        "snooze-custom-field",
        &label,
        th.tr("2h, tomorrow 9am, friday 17:00"),
        false,
    )
    .on_edit(|s: &mut State| match &mut s.organize.snooze {
        Some(dialog) => &mut dialog.field,
        None => &mut s.git.scratch,
    })
    .on_submit(State::confirm_snooze);
    let typed = !dialog.field.text.trim().is_empty();
    let reading = s.custom_snooze_reading();
    let invalid = typed && matches!(reading, Some(Err(_)));
    let title = if invalid {
        localized!(th, "Choose a future time", "Elige una hora futura")
    } else {
        localized!(th, "Snooze thread", "Posponer hilo")
    };
    let feedback = reading.filter(|_| typed).map(|when| {
        let (key, message, detail, color) = match when {
            Ok((_, wakes)) => {
                let city = s
                    .organize
                    .zone
                    .as_ref()
                    .and_then(|z| z.iana_name())
                    .and_then(|name| name.rsplit('/').next())
                    .map(|name| name.replace('_', " "));
                let zone = city.map_or_else(
                    || localized!(th, "Local time", "Hora local"),
                    |city| localized!(th, "{city} time", "Hora de {city}"),
                );
                ("snooze-custom-wakes", wakes, zone, p.live)
            }
            Err(why) => (
                "snooze-custom-error",
                why,
                localized!(
                    th,
                    "Try “Friday at 2 PM” or “in 30 minutes”.",
                    "Prueba «viernes a las 14:00» o «en 30 minutos»."
                ),
                p.signal,
            ),
        };
        row()
            .key(key)
            .role("status")
            .w_full()
            .gap(14.)
            .center_y()
            .py(18.)
            .border_sides(glass::HORIZONTAL, p.border)
            .child(rune::el().size(7., 7.).radius(3.5).fill(color))
            .child(
                col()
                    .grow(1.)
                    .shrink()
                    .gap(3.)
                    .child(text::para(th, message, brand::geist(15., 510., 23.)).color(p.foreground))
                    .child(text::para(th, detail, brand::geist(14., 400., 21.)).color(p.muted_foreground)),
            )
    });
    let examples = (!typed).then(|| {
        EXAMPLES.iter().fold(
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
        )
    });
    let go = parts::Button::new(if invalid {
        th.tr("Try again")
    } else {
        th.tr("Snooze")
    })
    .tone(Tone::Primary)
    .keys(Keys::Return)
    .look(if typed { Look::Rest } else { Look::Disabled })
    .build(th)
    .key("snooze-custom-go")
    .on_press_tx(State::confirm_snooze);
    Some(
        sheet(th, "snooze-custom", &title)
            .child(labelled(th, &label, input))
            .children(examples)
            .children(feedback)
            .child(actions(th).child(cancel(th, "snooze-custom-cancel")).child(go)),
    )
}

impl State {
    fn confirm_snooze(&mut self, tx: &mut Tx) {
        if self.custom_snooze_reading().is_some_and(|r| r.is_err()) {
            if let Some(dialog) = &mut self.organize.snooze {
                dialog.field.set_selection(0, dialog.field.text.len());
                tx.focus("snooze-custom-field", true);
            }
        } else {
            self.submit_custom_snooze();
        }
    }
}

fn group_dialog(s: &State, th: &Theme) -> Option<El> {
    use super::GroupFor;
    let dialog = s.organize.group.as_ref()?;
    let p = brand::palette(th);
    let mut list = col()
        .key("group-picks")
        .w_full()
        .max_h(240.)
        .scroll(Default::default());
    let mut count = 0;
    let (title, action) = match &dialog.purpose {
        GroupFor::Join(id) => {
            let current = s.store.shell.thread(id).and_then(|t| t.group.as_deref());
            for (name, n) in s.groups_with_counts() {
                if current.is_some_and(|c| c.eq_ignore_ascii_case(name)) {
                    continue;
                }
                let (thread, pick) = (id.clone(), name.to_owned());
                let units = if n == 1 {
                    localized!(th, "1 thread", "1 hilo")
                } else {
                    localized!(th, "{n} threads", "{n} hilos")
                };
                let entry = row()
                    .key(format!("group-pick-{}", name.to_lowercase().replace(' ', "-")))
                    .role("button")
                    .label(localized!(th, "Join {name}", "Unirse a {name}"))
                    .w_full()
                    .px(12.)
                    .py(10.)
                    .center_y()
                    .gap(12.)
                    .radius(brand::RADIUS_CARD)
                    .focusable(true)
                    .hit()
                    .child(
                        text::clipped(th, name, brand::geist(15., 480., 23.))
                            .color(p.foreground)
                            .grow(1.)
                            .shrink()
                            .min_w(0.),
                    )
                    .child(text::line(th, units, brand::geist(14., 400., 21.)).color(p.muted_foreground))
                    .on_press(move |s: &mut State| s.join_group(thread.clone(), pick.clone()));
                list = list.child(motion::hover(entry, p.input));
                count += 1;
            }
            (
                if current.is_some() {
                    th.tr("Move to group")
                } else {
                    th.tr("Add to group")
                },
                localized!(th, "Add thread", "Añadir hilo"),
            )
        }
        GroupFor::Rename(_) => (th.tr("Rename group"), th.tr("Rename").to_owned()),
    };
    let label = if count > 0 {
        localized!(th, "Or create a group", "O crea un grupo")
    } else {
        th.tr("Group name").to_owned()
    };
    let input = field(
        th,
        &dialog.field,
        "group-field",
        &label,
        th.tr("Group name"),
        false,
    )
    .on_edit(|s: &mut State| match &mut s.organize.group {
        Some(dialog) => &mut dialog.field,
        None => &mut s.git.scratch,
    })
    .on_submit(|s: &mut State, _| s.submit_group());
    let typed = !dialog.field.text.trim().is_empty();
    let go = parts::Button::new(action)
        .tone(Tone::Primary)
        .keys(Keys::Return)
        .look(if typed { Look::Rest } else { Look::Disabled })
        .build(th)
        .key("group-go")
        .on_press(State::submit_group);
    Some(
        sheet(th, "group-dialog", title)
            .children((count > 0).then_some(list))
            .child(labelled(th, &label, input))
            .children(dialog.error.as_ref().map(|e| {
                text::para(th, e, text::UI)
                    .key("group-error")
                    .color(p.destructive)
            }))
            .child(actions(th).child(cancel(th, "group-cancel")).child(go)),
    )
}

/// All project dialogs share one glass layer, including the exit.
pub fn overlay(s: &State, th: &Theme) -> El {
    widgets::text_sheet(
        &glass::admitted(th, s.organize.admission),
        "organize-dialog",
        super::GLASS,
        |th| {
            super::archive::dialog(s, th)
                .or_else(|| rename(s, th))
                .or_else(|| custom_snooze(s, th))
                .or_else(|| group_dialog(s, th))
                .or_else(|| super::identity::dialog(s, th))
                .or_else(|| super::relocate::dialog(s, th))
                .or_else(|| super::import::dialog(s, th))
        },
        State::close_organize,
        State::admit_organize,
    )
}

/// Escape closes the open dialog.
pub fn on_key(s: &mut State, key: &KeyEvent, _: &mut Tx) -> bool {
    if key.key == Key::Enter && s.organize.archive.is_some() {
        s.confirm_archive();
        return true;
    }
    if key.key == Key::Escape && s.organize.dialog() {
        s.close_organize();
        return true;
    }
    false
}
