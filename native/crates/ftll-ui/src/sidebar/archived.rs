//! Archived threads and projects. Filtering the archive never searches active conversations.

use ftll_design::theme::brand;
use ftll_protocol::Shelf;
use rune::{El, Key, col, row, text_input};

use super::projects::icon_button;
use super::{Pane, Sidebar, View};
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{Language, Theme, icon, motion, parts, size, space, text};

impl Sidebar {
    pub(crate) fn archived_open(&self) -> bool {
        !self.closed && self.view == View::Threads && self.pane == Pane::Archived
    }
}

fn clear(s: &mut State) {
    s.sidebar.archive_query = rune::TextEdit::default();
}

pub(super) fn heading(s: &State, th: &Theme) -> El {
    let p = brand::palette(th);
    let query = &s.sidebar.archive_query;
    let label = localized!(th, "Find archived threads", "Buscar hilos archivados");
    let back = icon_button(
        th,
        "archived-back".into(),
        th.tr("Back to threads"),
        icon::small(&icon::CHEVRON_LEFT, p.muted_foreground),
    )
    .on_press(|s: &mut State| s.show_pane(Pane::Threads));
    let field = text_input(query, th.text(brand::geist(15., 400., 23.)))
        .key("archive-query")
        .label(label.clone())
        .placeholder(label, p.muted_foreground)
        .color(p.foreground)
        .single_line()
        .grow(1.)
        .shrink()
        .min_w(0.)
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
    col()
        .w_full()
        .gap(6.)
        .child(
            row()
                .center_y()
                .gap(space::X1)
                .child(back)
                .child(text::line(th, th.tr("Archived"), text::GROUP).color(p.muted_foreground)),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .h(46.)
                .px(14.)
                .gap(12.)
                .radius(7.)
                .fill(p.well)
                .border(1., p.input)
                .child(icon::icon(&icon::SEARCH, p.muted_foreground))
                .child(field)
                .children(crate::search::clear_button(th, "archive-query", query, clear))
                .children(
                    s.keys
                        .label("thread.find")
                        .filter(|_| query.text.is_empty())
                        .map(|keys| {
                            text::line(th, keys, brand::mono(12., 400., 18.)).color(p.muted_foreground)
                        }),
                ),
        )
}

fn date(s: &State, th: &Theme, at: i64) -> Option<String> {
    let zone = s.organize.zone.clone()?;
    let at = jiff::Timestamp::from_millisecond(at).ok()?.to_zoned(zone);
    Some(if th.language == Language::Spanish {
        let month = [
            "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sep", "oct", "nov", "dic",
        ][at.month() as usize - 1];
        format!("{} {month}", at.day())
    } else {
        at.strftime("%b %-d").to_string()
    })
}

pub fn view(s: &State, th: &Theme) -> El {
    let p = brand::palette(th);
    let query = s.sidebar.archive_query.text.trim().to_lowercase();
    let matches = |label: &str| query.is_empty() || label.to_lowercase().contains(&query);
    let mut list = col().key("archived").w_full().gap(3.);
    let mut empty = true;
    let entry = |key: String| {
        row()
            .key(key)
            .w_full()
            .center_y()
            .px(size::LIST_INSET)
            .py(10.)
            .gap(9.)
            .radius(6.)
    };
    let restore = |key| {
        icon_button(
            th,
            key,
            th.tr("Restore"),
            icon::small(&icon::UNDO_2, p.muted_foreground),
        )
    };
    for project in &s.store.shell.projects {
        if !project.sidebar.archived || !matches(&project.name) {
            continue;
        }
        empty = false;
        let id = project.id.clone();
        list = list.child(
            entry(format!("archived-project-{id}"))
                .child(icon::small(&icon::FOLDER, p.muted_foreground))
                .child(
                    text::clipped(th, project.name.clone(), text::LIST_STRONG)
                        .color(p.foreground)
                        .grow(1.)
                        .shrink()
                        .min_w(0.),
                )
                .child(
                    restore(format!("unarchive-project-{id}"))
                        .on_press(move |s: &mut State| s.archive_project(id.clone(), false)),
                ),
        );
    }
    let mut threads: Vec<_> = s
        .store
        .shell
        .threads
        .iter()
        .filter(|t| t.sidebar.shelf == Shelf::Archived)
        .collect();
    threads.sort_by_key(|t| std::cmp::Reverse(t.sidebar.placed_at));
    for thread in threads {
        let mut project = super::project_label(s, &thread.project).unwrap_or_default();
        if !matches(&thread.title) && !matches(&project) {
            continue;
        }
        empty = false;
        if let Some(date) = thread.sidebar.placed_at.and_then(|at| date(s, th, at)) {
            if !project.is_empty() {
                project.push_str(" · ");
            }
            project.push_str(&date);
        }
        let id = thread.id.clone();
        let (open, delete) = (id.clone(), id.clone());
        let selected = s.selected.as_ref() == Some(&id);
        let line = entry(format!("archived-{id}"));
        let line = if selected {
            parts::selected_row(th, line)
        } else {
            motion::hover(line, p.input)
        };
        let title = if selected {
            text::LIST_STRONG
        } else {
            text::LIST_TITLE
        };
        list = list.child(
            line.child(
                col()
                    .key(format!("archived-open-{id}"))
                    .role("button")
                    .label(thread.title.clone())
                    .focusable(true)
                    .hit()
                    .grow(1.)
                    .shrink()
                    .min_w(0.)
                    .gap(3.)
                    .child(text::clipped(th, thread.title.clone(), title).color(p.foreground))
                    .child(text::clipped(th, project, text::LIST_META).color(p.muted_foreground))
                    .on_press(move |s: &mut State| s.open_thread(open.clone())),
            )
            .child(
                restore(format!("unarchive-{id}")).on_press(move |s: &mut State| s.ask_restore(id.clone())),
            )
            .child(
                icon_button(
                    th,
                    format!("archived-delete-{delete}"),
                    th.tr("Delete"),
                    icon::small(&icon::TRASH_2, p.muted_foreground),
                )
                .on_press(move |s: &mut State| s.ask_delete(delete.clone())),
            ),
        );
    }
    if empty {
        let message = if query.is_empty() {
            th.tr("Nothing is archived.").to_owned()
        } else {
            localized!(th, "No matches in Archived.", "No hay resultados en Archivados.")
        };
        list = list.child(
            text::line(th, message, text::UI)
                .key("archived-empty")
                .color(p.muted_foreground)
                .padding(space::X2),
        );
    }
    list
}
