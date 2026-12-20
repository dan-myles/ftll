//! Archived threads stay readable even after their worktree has been cleaned up.

use crate::theme::font;
use std::borrow::Cow;
use std::rc::Rc;

use ftll_design::theme::brand::{self, geist, palette};
use ftll_protocol::{Shelf, Thread};
use rune::{El, GrowthSpec, Key, TextEdit, col, row, text_input};

use super::Pane;
use super::projects::icon_button;
use crate::app::State;
use crate::i18n::Translate;
use crate::search;
use crate::theme::parts::Tone;
use crate::theme::{self, Language, Theme, icon, motion, space, text};

fn clear(s: &mut State) {
    s.sidebar.archive_query = TextEdit::default();
}

pub(super) fn head(s: &State, th: &Theme) -> El {
    let edit = &s.sidebar.archive_query;
    let label = localized!(th, "Find archived threads", "Buscar hilos archivados");
    let input = text_input(edit, th.text(geist(15., 400., 23.)))
        .key("archive-search")
        .label(label.clone())
        .placeholder(label, th.ink2)
        .color(th.ink)
        .single_line()
        .on_edit(|s: &mut State| &mut s.sidebar.archive_query)
        .on_input_key(|s: &mut State, key, _| {
            if key.key != Key::Escape {
                return false;
            }
            if s.sidebar.archive_query.text.is_empty() {
                s.show_pane(Pane::Threads);
            } else {
                clear(s);
            }
            true
        });
    let hint = s.keys.label("thread.find").filter(|_| edit.text.is_empty());
    col()
        .w_full()
        .gap(3.)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(space::X1)
                .child(
                    icon_button(
                        th,
                        "archived-back".into(),
                        th.tr("Back to threads"),
                        icon::small(&icon::CHEVRON_LEFT, th.ink3),
                    )
                    .on_press(|s: &mut State| s.show_pane(Pane::Threads)),
                )
                .child(text::line(th, th.tr("Archived"), font::UI_STRONG).color(th.ink2)),
        )
        .child(search::view::field(
            th,
            input,
            search::clear_button(th, "archive-search", edit, clear),
            hint.as_deref(),
        ))
}

pub(crate) fn archive_date(s: &State, at: i64) -> String {
    let Ok(at) = jiff::Timestamp::from_millisecond(at) else {
        return String::new();
    };
    let at = at.to_zoned(s.organize.zone.clone().unwrap_or(jiff::tz::TimeZone::UTC));
    if s.language() == Language::Spanish {
        let month = [
            "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic",
        ][at.month() as usize - 1];
        return format!("{} {month}", at.day());
    }
    at.strftime("%b %-d").to_string()
}

pub(super) fn view(s: &State, th: &Theme) -> El {
    let query = s.sidebar.archive_query.text.trim().to_lowercase();
    let matches = |name: &str| query.is_empty() || name.to_lowercase().contains(&query);
    let shell = &s.store.shell;
    let projects: Vec<_> = shell
        .projects
        .iter()
        .filter(|p| p.sidebar.archived && matches(&p.name))
        .collect();
    let mut threads: Vec<_> = shell
        .threads
        .iter()
        .filter(|t| t.sidebar.shelf == Shelf::Archived && matches(&t.title))
        .collect();
    threads.sort_by_key(|t| std::cmp::Reverse(t.sidebar.placed_at.unwrap_or(t.updated_at)));
    let mut list = col().key("archived").w_full().gap(3.);
    if threads.is_empty() && projects.is_empty() {
        let message = if query.is_empty() {
            th.tr("Nothing is archived.").to_owned()
        } else {
            localized!(
                th,
                "No matching threads or projects.",
                "No hay hilos ni proyectos que coincidan."
            )
        };
        return list.child(
            text::para(th, message, text::UI)
                .key("archived-empty")
                .color(th.ink2)
                .padding(space::X2),
        );
    }
    for project in projects {
        let id = project.id.clone();
        list = list.child(
            row()
                .key(format!("archived-project-{}", project.id))
                .w_full()
                .center_y()
                .padding(space::X2)
                .gap(space::X2)
                .child(
                    text::clipped(th, project.name.clone(), text::UI_STRONG)
                        .color(th.ink)
                        .grow(1.)
                        .shrink(),
                )
                .child(
                    theme::button(
                        th,
                        &format!("unarchive-project-{}", project.id),
                        th.tr("Restore"),
                        Tone::Secondary,
                    )
                    .on_press(move |s: &mut State| s.archive_project(id.clone(), false)),
                ),
        );
    }
    let ids: Rc<[_]> = threads.into_iter().map(|t| t.id.clone()).collect();
    let keys = ids.clone();
    let theme = *th;
    list.child(
        col()
            .key("archived-threads")
            .w_full()
            .gap(3.)
            .growth(GrowthSpec::default())
            .virtual_rows_version((shell.seq, &query, &s.selected))
            .virtual_rows(
                ids.len(),
                62.,
                move |_: &State, i| Cow::Owned(format!("archived-{}", keys[i])),
                move |s: &State, i| {
                    s.sidebar_thread(&ids[i])
                        .map_or_else(rune::el, |t| thread_row(s, &theme, t))
                },
            ),
    )
}

fn thread_row(s: &State, th: &Theme, thread: &Thread) -> El {
    let project = super::project_label(s, &thread.project).unwrap_or_default();
    let detail = [
        project,
        archive_date(s, thread.sidebar.placed_at.unwrap_or(thread.updated_at)),
    ]
    .into_iter()
    .filter(|v| !v.is_empty())
    .collect::<Vec<_>>()
    .join(" · ");
    let selected = s.selected.as_ref() == Some(&thread.id);
    let id = thread.id.clone();
    let delete = id.clone();
    let restore = id.clone();
    let content = row()
        .w_full()
        .h(62.)
        .px(11.)
        .gap(9.)
        .center_y()
        .radius(brand::RADIUS_CARD)
        .child(
            col()
                .key(format!("archive-open-{id}"))
                .role("button")
                .label(format!("{}, {detail}", thread.title))
                .hit()
                .focusable(true)
                .grow(1.)
                .shrink()
                .min_w(0.)
                .gap(3.)
                .child(
                    text::clipped(
                        th,
                        thread.title.clone(),
                        geist(14., if selected { 540. } else { 410. }, 21.),
                    )
                    .color(th.ink),
                )
                .child(text::clipped(th, detail, font::CAPTION).color(th.ink2))
                .on_press(move |s: &mut State| {
                    s.show_thread_pane();
                    s.open_thread(id.clone());
                }),
        )
        .child(
            icon_button(
                th,
                format!("unarchive-{restore}"),
                th.tr("Restore"),
                icon::small(&icon::UNDO_2, th.ink2),
            )
            .on_press(move |s: &mut State| s.ask_restore(restore.clone())),
        )
        .child(
            icon_button(
                th,
                format!("archived-delete-{delete}"),
                th.tr("Delete"),
                icon::small(&icon::TRASH_2, th.ink2),
            )
            .on_press(move |s: &mut State| s.ask_delete(delete.clone())),
        );
    if selected {
        content.fill(palette(th).input)
    } else {
        motion::hover(content, th.hover)
    }
}
