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
