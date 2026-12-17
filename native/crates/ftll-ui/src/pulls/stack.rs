//! Navigate GitHub's stack even when a layer isn't in the current search.
use super::Pulls;
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{Theme, motion, radius, space, text};
use rune::{El, col, row};

pub(super) fn layers(p: &Pulls, th: &Theme) -> Option<El> {
    let page = p.page.as_ref()?;
    let stack = page.stack.as_ref()?;
    let current = stack.layers.iter().position(|l| l.number == page.row.number)?;
    let title = localized!(
        th,
        "Stack #{} · {} of {} · onto {}",
        "Serie #{} · {} de {} · sobre {}",
        stack.number,
        current + 1,
        stack.layers.len(),
        stack.base
    );
    let mut panel = col().w_full().gap(space::X1).child(super::view::action(
        th,
        "pulls-stack",
        &title,
        crate::theme::parts::Tone::Secondary,
        false,
        |s| s.pulls.stack_open = !s.pulls.stack_open,
    ));
    if p.stack_open {
        let list = col()
            .key("pulls-layers")
            .w_full()
            .max_h(space::X8 * 5.0)
            .scroll(rune::ScrollSpec { stick_bottom: false });
        let layers = stack.layers.iter().rev().map(|layer| {
            let number = layer.number;
            let active = page.row.number == number;
            let item = row()
                .key(format!("pulls-layer-{number}"))
                .role("button")
                .label(format!("#{number} {}", layer.head))
                .hit()
                .focusable(true)
                .w_full()
                .gap(space::X2)
                .center_y()
                .px(space::X2)
                .py(space::X1)
                .radius(radius::CONTROL)
                .child(text::line(th, format!("#{number}"), text::CODE).color(th.ink2))
                .child(
                    text::clipped(th, layer.head.clone(), text::UI_STRONG)
                        .color(th.ink)
                        .grow(1.0)
                        .shrink(),
                )
                .child(text::line(th, super::view::state_word(layer.state), text::UI).color(th.ink2))
                .on_press(move |s: &mut State| {
                    s.pulls.stack_open = false;
                    s.pulls_select(number)
                });
            if active {
                item.fill(th.select)
            } else {
                motion::hover(item, th.hover)
            }
        });
        panel = panel.child(motion::unfold(list.children(layers)));
    }
    Some(panel)
}

pub(super) fn view(th: &Theme, page: &ftll_protocol::pulls::View) -> El {
    use crate::theme::parts::Lamp;
    use ftll_design::theme::brand::{self, palette};
    let p = palette(th);
    let Some(stack) = page.stack.as_ref() else {
        return text::para(
            th,
            localized!(
                th,
                "No stack reported for this pull request.",
                "No hay serie para esta solicitud."
            ),
            text::REPLY,
        )
        .color(p.muted_foreground);
    };
    let heading = row()
        .w_full()
        .center_y()
        .gap(12.)
        .child(
            text::line(
                th,
                localized!(th, "Stack #{}", "Serie #{}", stack.number),
                brand::SECTION,
            )
            .color(p.foreground),
        )
        .child(rune::el().grow(1.))
        .child(
            text::clipped(th, format!("{} {}", th.tr("Base"), stack.base), text::TURN_META)
                .shrink()
                .color(p.muted_foreground),
        );
    let layers = stack.layers.iter().rev().map(|layer| {
        let number = layer.number;
        let active = page.row.number == number;
        let name = format!("#{number} {}", layer.title.as_ref().unwrap_or(&layer.head));
        let branch = layer
            .base
            .as_ref()
            .map_or_else(|| layer.head.clone(), |base| format!("{} → {base}", layer.head));
        let (lamp, state) = if active {
            (Lamp::Signal, th.tr("Current"))
        } else {
            (
                if layer.state == ftll_protocol::git::PrState::Open {
                    Lamp::Live
                } else {
                    Lamp::Offline
                },
                th.tr(super::view::state_word(layer.state)),
            )
        };
        let item = summary(th, &name, branch, lamp, state, p.muted_foreground)
            .key(format!("pulls-layer-{number}"))
            .min_h(77.);
        if active {
            item
        } else {
            motion::hover(
                item.role("button")
                    .label(name)
                    .focusable(true)
                    .hit()
                    .on_press(move |s: &mut State| s.open_pull(number)),
                p.accent,
            )
        }
    });
    col()
        .w_full()
        .gap(13.)
        .child(heading)
        .child(col().w_full().children(layers))
}

pub(super) fn summary(
    th: &Theme,
    name: &str,
    branch: String,
    lamp: crate::theme::parts::Lamp,
    state: &str,
    ink: rune::Color,
) -> El {
    use crate::theme::{glass, parts};
    let p = ftll_design::theme::brand::palette(th);
    row()
        .w_full()
        .gap(13.)
        .center_y()
        .border_sides(glass::TOP, p.border)
        .child(parts::lamp(th, lamp, 7.))
        .child(
            col()
                .grow(1.)
                .shrink()
                .min_w(0.)
                .gap(3.)
                .child(text::clipped(th, name, text::HOME_ROW).color(p.foreground))
                .child(text::clipped(th, branch, text::TURN_DETAIL).color(p.muted_foreground)),
        )
        .child(
            row()
                .px(8.)
                .py(3.)
                .radius(radius::EXCERPT)
                .border(1., p.border)
                .child(text::line(th, state, text::TURN_META).color(ink)),
        )
}
