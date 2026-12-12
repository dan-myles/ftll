//! The archived list: threads and projects out of the sidebar, to restore or delete.

use crate::i18n::Translate;
use ftll_protocol::Shelf;
use rune::{El, col, row};

use super::Pane;
use super::projects::icon_button;
use crate::app::State;
use crate::theme::parts::{self, Tone};
use crate::theme::{self, Theme, glass, icon, size, space, text};

pub fn view(s: &State, th: &Theme) -> El {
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
    let mut list = col().key("archived").w_full().child(
        row()
            .w_full()
            .h(size::ROW)
            .pl(space::X1)
            .gap(space::X1)
            .center_y()
            .child(
                icon_button(
                    th,
                    "archived-back".into(),
                    th.tr("Back to threads"),
                    icon::small(&icon::CHEVRON_LEFT, th.ink3),
                )
                .on_press(|s: &mut State| s.show_pane(Pane::Threads)),
            )
            .child(parts::label(th, th.tr("Archived"), th.ink3)),
    );
    if threads.is_empty() && projects.is_empty() {
        list = list.child(
            text::line(th, th.tr("Nothing is archived."), text::UI)
                .key("archived-empty")
                .color(th.ink2)
                .px(space::X2)
                .py(space::X2),
        );
    }
    let row_of = |key: String| {
        row()
            .key(key)
            .w_full()
            .min_h(size::ROW + space::X3)
            .px(space::X2)
            .py(space::X1)
            .gap(space::X2)
            .center_y()
            .border_sides(glass::BOTTOM, th.line)
    };
    for project in projects {
        let id = project.id.clone();
        list = list.child(
            row_of(format!("archived-project-{}", project.id))
                .child(
                    text::clipped(th, project.name.clone(), text::UI_STRONG)
                        .color(th.ink)
                        .grow(1.0)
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
            col()
                .key(format!("archived-{}", thread.id))
                .w_full()
                .px(space::X2)
                .py(space::X2)
                .gap(space::X1)
                .border_sides(glass::BOTTOM, th.line)
                .child(text::clipped(th, thread.title.clone(), text::UI_STRONG).color(th.ink))
                .child(text::clipped(th, project, text::UI).color(th.ink3))
                .child(
                    row()
                        .pt(space::X1)
                        .gap(space::X1)
                        .child(
                            theme::button(
                                th,
                                &format!("unarchive-{}", thread.id),
                                th.tr("Restore"),
                                Tone::Secondary,
                            )
                            .on_press(move |s: &mut State| s.shelve(restore.clone(), Shelf::Active)),
                        )
                        .child(
                            theme::button(
                                th,
                                &format!("archived-delete-{}", thread.id),
                                th.tr("Delete"),
                                Tone::Quiet,
                            )
                            .on_press(move |s: &mut State| s.ask_delete(delete.clone())),
                        ),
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
