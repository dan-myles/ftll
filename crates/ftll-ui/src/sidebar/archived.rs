//! The archived list: threads and projects out of the sidebar, to restore or delete.

use ftll_protocol::Shelf;
use rune::tok::{radius, type_};
use rune::{El, col, icon, row, text};
use rune_kit::glyphs;

use super::Pane;
use crate::app::State;
use crate::theme::{self, Palette, Tone};

pub fn view(s: &State, p: &Palette) -> El {
    let threads: Vec<_> = s
        .store
        .shell
        .threads
        .iter()
        .filter(|t| t.sidebar.shelf == Shelf::Archived)
        .collect();
    let projects: Vec<_> = s
        .store
        .shell
        .projects
        .iter()
        .filter(|p| p.sidebar.archived)
        .collect();
    let mut list = col().key("archived").w_full().gap(4.0).child(
        row()
            .w_full()
            .gap(6.0)
            .center_y()
            .child(
                row()
                    .key("archived-back")
                    .role("button")
                    .label("Back to threads")
                    .focusable(true)
                    .size(22.0, 22.0)
                    .center()
                    .radius(radius::SM)
                    .hover_fill(p.hover)
                    .on_press(|s: &mut State| s.show_pane(Pane::Threads))
                    .child(icon(&glyphs::CHEVRON_LEFT, 12.0).color(p.muted)),
            )
            .child(text("Archived").font(type_::TITLE).color(p.text)),
    );
    if threads.is_empty() && projects.is_empty() {
        list = list.child(
            text("Nothing is archived.")
                .key("archived-empty")
                .font(type_::BODY)
                .color(p.muted),
        );
    }
    for project in projects {
        let id = project.id.clone();
        list = list.child(
            row()
                .key(format!("archived-project-{}", project.id))
                .w_full()
                .gap(6.0)
                .center_y()
                .child(
                    text(project.name.clone())
                        .font(type_::BODY)
                        .color(p.text)
                        .grow(1.0)
                        .truncate(),
                )
                .child(
                    theme::button(
                        p,
                        &format!("unarchive-project-{}", project.id),
                        "Restore",
                        Tone::Plain,
                    )
                    .on_press(move |s: &mut State| s.archive_project(id.clone(), false)),
                ),
        );
    }
    for thread in threads {
        let project = s
            .store
            .shell
            .projects
            .iter()
            .find(|p| p.id == thread.project)
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let (restore, delete) = (thread.id.clone(), thread.id.clone());
        list = list.child(
            row()
                .key(format!("archived-{}", thread.id))
                .w_full()
                .py(4.0)
                .gap(6.0)
                .center_y()
                .child(
                    col()
                        .grow(1.0)
                        .shrink()
                        .child(
                            text(thread.title.clone())
                                .font(type_::BODY)
                                .color(p.text)
                                .truncate(),
                        )
                        .child(text(project).font(type_::LABEL).color(p.muted).truncate()),
                )
                .child(
                    theme::button(p, &format!("unarchive-{}", thread.id), "Restore", Tone::Plain)
                        .on_press(move |s: &mut State| s.shelve(restore.clone(), Shelf::Active)),
                )
                .child(
                    theme::button(
                        p,
                        &format!("archived-delete-{}", thread.id),
                        "Delete",
                        Tone::Plain,
                    )
                    .on_press(move |s: &mut State| s.ask_delete(delete.clone())),
                ),
        );
    }
    list
}

/// How many things the archived list holds, for its button.
pub fn count(s: &State) -> usize {
    s.store
        .shell
        .threads
        .iter()
        .filter(|t| t.sidebar.shelf == Shelf::Archived)
        .count()
        + s.store
            .shell
            .projects
            .iter()
            .filter(|p| p.sidebar.archived)
            .count()
}
