//! A side conversation owns its draft and one subscription. The left pane is
//! the fork's copy of the conversation, frozen at the point it branched.
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{Theme, glass, icon, motion, space, text};
use ftll_design::theme::brand;
use rune::{El, ScrollSpec, col, row};

pub(super) fn split(s: &State, window: (f32, f32)) -> bool {
    s.transcript.timeline.inherited_rows > 0
        && s.thread()
            .is_some_and(|v| v.thread.forked_from.as_ref().is_some_and(|o| o.side_chat))
        && window.0 - s.side_width() - s.git_panel_width(window) >= 960.
}

pub(super) fn history(s: &State, th: &Theme, count: usize) -> El {
    let theme = *th;
    let timeline = &s.transcript.timeline;
    col()
        .key("side-history")
        .w(0.)
        .grow(566.)
        .border_sides(glass::RIGHT, th.line)
        .child(
            col()
                .key("side-history-scroll")
                .grow(1.)
                .shrink()
                .w_full()
                .px(space::X6)
                .pt(28.)
                .pb(21.)
                .scroll(ScrollSpec { stick_bottom: true })
                .scroll_anchor()
                .on_selection_change(super::quote::on_selection)
                .child(
                    col()
                        .key("side-history-items")
                        .w_full()
                        .growth(rune::GrowthSpec::default())
                        .virtual_rows(
                            count,
                            super::ESTIMATED_ROW,
                            |s: &State, i| s.transcript.timeline.keys[i].as_str().into(),
                            move |s: &State, i| super::row_view(s, &theme, i),
                        )
                        .virtual_overscan(0.75, 0.25)
                        .virtual_rows_version(timeline.version),
                ),
        )
        .child(
            text::clipped(
                th,
                localized!(th, "At the time of the fork", "Al crear la bifurcación"),
                text::TURN_DETAIL,
            )
            .color(th.ink3)
            .px(space::X6)
            .pb(space::X5),
        )
}

pub(super) fn heading(s: &State, th: &Theme) -> El {
    let Some(origin) = s.current_thread().and_then(|t| t.forked_from.as_deref()).cloned() else {
        return col();
    };
    let mut names = Vec::new();
    let mut link = &origin;
    // Stop at a missing parent or a cycle in the shell.
    let mut visited = std::collections::HashSet::new();
    while visited.insert(&link.thread) {
        let parent = s.store.shell.thread(&link.thread);
        names.push(parent.map_or(link.title.as_str(), |t| &t.title));
        let Some(next) = parent
            .and_then(|t| t.forked_from.as_deref())
            .filter(|o| o.side_chat)
        else {
            break;
        };
        link = next;
    }
    names.reverse();
    let depth = names.len();
    let path = names.join(" / ");
    let label = if depth == 1 {
        localized!(th, "From {path}", "De {path}")
    } else {
        path
    };
    col()
        .w_full()
        .child(
            row()
                .h(52.)
                .w_full()
                .px(space::X5)
                .center_y()
                .border_sides(glass::BOTTOM, th.line)
                .child(
                    text::line(
                        th,
                        localized!(th, "Side conversation", "Conversación aparte"),
                        brand::geist(15., 520., 23.),
                    )
                    .color(th.ink),
                ),
        )
        .child(
            motion::hover(
                row()
                    .key("side-parent")
                    .press_fill(th.select)
                    .role("link")
                    .label(label.clone())
                    .focusable(true)
                    .hit()
                    .w_full()
                    .px(space::X6)
                    .pt(space::X5)
                    .center_y()
                    .gap(space::X3)
                    .child(icon::small(&icon::GIT_FORK, th.ink3))
                    .child(
                        col()
                            .grow(1.)
                            .shrink()
                            .gap(3.)
                            .child(
                                text::clipped(
                                    th,
                                    label,
                                    if depth > 1 {
                                        text::TURN_TITLE
                                    } else {
                                        text::ACTIVITY
                                    },
                                )
                                .color(if depth > 1 {
                                    th.ink
                                } else {
                                    th.ink3
                                }),
                            )
                            .children((depth > 1).then(|| {
                                text::line(
                                    th,
                                    localized!(th, "{depth} levels deep", "{depth} niveles"),
                                    text::TURN_DETAIL,
                                )
                                .color(th.ink3)
                            })),
                    ),
                th.hover,
            )
            .on_press(move |s: &mut State| s.open_fork_origin(&origin)),
        )
}
