//! Thread menu sheets keep their original target even if the selection changes.

use std::borrow::Cow;

use ftll_design::theme::{
    brand::{self, geist, palette},
    onboarding,
};
use ftll_protocol::{Shelf, ThreadId};
use rune::{El, GrowthSpec, ScrollSpec, col, row, text_input};

use super::{GroupDialog, GroupFor, ThreadAction};
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{Theme, icon, motion, space, text};
use crate::widgets::FormSheet;

impl State {
    pub(crate) fn ask_rename(&mut self, thread: ThreadId) {
        if let Some(t) = self.sidebar_thread(&thread) {
            self.organize.action = Some(ThreadAction::Rename(
                thread,
                Box::new(super::selected_title(&t.title)),
            ));
        }
    }

    pub(crate) fn ask_archive(&mut self, thread: ThreadId) {
        if self
            .sidebar_thread(&thread)
            .is_some_and(|t| t.sidebar.shelf != Shelf::Archived)
        {
            self.organize.action = Some(ThreadAction::Archive(thread));
        }
    }

    pub(super) fn submit_thread_action(&mut self) {
        match self.organize.action.take() {
            Some(ThreadAction::Rename(id, field)) if !field.text.trim().is_empty() => {
                self.rename_thread(id, &field.text);
            }
            Some(ThreadAction::Archive(id)) => self.shelve(id, Shelf::Archived),
            other => self.organize.action = other,
        }
    }
}

pub(super) fn dialog(s: &State, th: &Theme, window: (f32, f32)) -> Option<El> {
    let sheet = match &s.organize.action {
        Some(ThreadAction::Rename(_, edit)) => {
            let field = text_input(edit, th.text(geist(14., 400., 22.)))
                .key("thread-name")
                .on_edit(|s: &mut State| match &mut s.organize.action {
                    Some(ThreadAction::Rename(_, field)) => field,
                    _ => &mut s.git.scratch,
                })
                .on_submit(|s: &mut State, _| s.submit_thread_action());
            FormSheet {
                key: "rename-thread",
                title: th.tr("Rename thread").into(),
                body: labelled(th, localized!(th, "Thread name", "Nombre del hilo"), field),
                confirm: onboarding::primary(th, th.tr("Rename").into(), !edit.text.trim().is_empty(), true)
                    .key("rename-go")
                    .on_press(State::submit_thread_action),
                cancel: "rename-cancel",
            }
        }
        Some(ThreadAction::Archive(id)) => {
            let title = &s.sidebar_thread(id)?.title;
            let message = localized!(
                th,
                "{title} will move to Archived. You can restore it from the sidebar.",
                "{title} pasará a Archivados. Puedes restaurarlo desde la barra lateral."
            );
            FormSheet {
                key: "archive-thread",
                title: localized!(th, "Archive this thread?", "¿Archivar este hilo?"),
                body: text::para(th, message, text::REPLY)
                    .key("archive-detail")
                    .wrap_anywhere()
                    .color(th.ink),
                confirm: onboarding::primary(th, th.tr("Archive").into(), true, true)
                    .key("archive-go")
                    .on_press(State::submit_thread_action),
                cancel: "archive-cancel",
            }
        }
        None => group(s, th, s.organize.group.as_ref()?),
    };
    Some(sheet.build(th, window, "organize-dismiss", State::close_organize))
}

pub(super) fn labelled(th: &Theme, label: String, input: El) -> El {
    col()
        .w_full()
        .gap(space::X2)
        .child(text::line(th, label.clone(), geist(14., 500., 21.)).color(th.ink))
        .child(
            input
                .label(label)
                .single_line()
                .w_full()
                .min_h(44.)
                .px(14.)
                .py(11.)
                .radius(brand::RADIUS_FIELD)
                .color(th.ink)
                .fill(th.well)
                .border(1., palette(th).input),
        )
}

fn group(s: &State, th: &Theme, dialog: &GroupDialog) -> FormSheet {
    let mut body = col().w_full().gap(21.);
    let (title, label, confirm) = match &dialog.purpose {
        GroupFor::Join(id) => {
            let moving = s.sidebar_thread(id).is_some_and(|t| t.group.is_some());
            if !dialog.choices.is_empty() {
                body = body.child(choices(th, id.clone(), dialog, s.store.shell.seq));
            }
            let label = if dialog.choices.is_empty() {
                th.tr("Group name").to_owned()
            } else {
                localized!(th, "Or create a group", "O crea un grupo")
            };
            let title = if moving {
                th.tr("Move to group")
            } else {
                th.tr("Add to group")
            };
            (title, label, localized!(th, "Add thread", "Añadir hilo"))
        }
        GroupFor::Rename(old) => {
            body = body.child(
                text::para(
                    th,
                    localized!(
                        th,
                        "Every thread in {old} moves to the new name.",
                        "Todos los hilos de {old} pasarán al nuevo nombre."
                    ),
                    text::REPLY,
                )
                .color(th.ink2),
            );
            (
                th.tr("Rename group"),
                th.tr("Group name").into(),
                th.tr("Rename").into(),
            )
        }
    };
    let field = text_input(&dialog.field, th.text(geist(14., 400., 22.)))
        .key("group-field")
        .placeholder(th.tr("Group name"), th.ink3)
        .on_edit(|s: &mut State| match &mut s.organize.group {
            Some(d) => {
                d.error = None;
                &mut d.field
            }
            None => &mut s.git.scratch,
        })
        .on_submit(|s: &mut State, _| s.submit_group());
    let ready = matches!(
        ftll_protocol::sidebar::group_name(&dialog.field.text),
        Ok(Some(_))
    );
    FormSheet {
        key: "group-dialog",
        title: title.into(),
        body: body
            .child(labelled(th, label, field))
            .children(dialog.error.as_ref().map(|err| {
                text::para(th, err.clone(), text::ACTIVITY)
                    .key("group-error")
                    .color(th.ink2)
            })),
        confirm: onboarding::primary(th, confirm, ready, true)
            .key("group-go")
            .on_press(State::submit_group),
        cancel: "group-cancel",
    }
}

// A name may contain both hyphens and spaces. Keep their row keys distinct.
fn choice_key(name: &str) -> String {
    let slug = name
        .to_ascii_lowercase()
        .replace('%', "%25")
        .replace('-', "%2d")
        .replace('/', "%2f")
        .replace(' ', "-");
    format!("group-pick-{slug}")
}

fn choices(th: &Theme, thread: ThreadId, dialog: &GroupDialog, revision: Option<ftll_protocol::Seq>) -> El {
    const HEIGHT: f32 = 64.;
    const GAP: f32 = 21.;
    let th = *th;
    let rows = dialog.choices.clone();
    let keys = rows.clone();
    let list = col()
        .key("group-picks")
        .w_full()
        .gap(GAP)
        .growth(GrowthSpec::default())
        .virtual_rows_version((&thread, revision))
        .virtual_rows(
            rows.len(),
            HEIGHT,
            move |_: &State, i| Cow::Owned(choice_key(&keys[i].0)),
            move |_: &State, i| {
                let (name, count) = &rows[i];
                choice(&th, thread.clone(), name, *count)
            },
        );
    col()
        .key("group-scroll")
        .w_full()
        .h(dialog.choices.len().min(4) as f32 * (HEIGHT + GAP) - GAP)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(list)
}

fn choice(th: &Theme, thread: ThreadId, name: &str, count: usize) -> El {
    let pick = name.to_owned();
    let detail = if count == 1 {
        localized!(th, "1 thread", "1 hilo")
    } else {
        localized!(th, "{count} threads", "{count} hilos")
    };
    let choice = row()
        .role("button")
        .label(localized!(th, "Join {name}", "Unirse a {name}"))
        .hit()
        .focusable(true)
        .w_full()
        .center_y()
        .gap(space::X3)
        .px(space::X3)
        .py(10.)
        .radius(brand::RADIUS_CARD)
        .child(rune::icon(&icon::FOLDER, 17.).color(th.ink2))
        .child(
            col()
                .grow(1.)
                .shrink()
                .gap(1.)
                .child(text::clipped(th, name.to_owned(), geist(15., 480., 23.)).color(th.ink))
                .child(text::line(th, detail, text::TURN_DETAIL).color(th.ink2)),
        )
        .on_press(move |s: &mut State| s.join_group(thread.clone(), pick.clone()));
    motion::hover(choice, palette(th).input)
}
