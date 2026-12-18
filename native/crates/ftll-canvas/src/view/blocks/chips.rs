//! The chips: `say`, `decide` and `open`. Their words and what a press does come from `act`.

use ftll_design::theme::brand::{self, Palette};
use ftll_design::theme::{mix, radius, space, text};
use ftll_protocol::canvas::Node;
use rune::{El, row};

use crate::view::Ctx;

pub(super) fn chip(cx: &Ctx<'_>, node: &Node, p: &Palette) -> Option<El> {
    let th = cx.theme;
    let shown = crate::act::chip(node, cx.queue)?;
    let (fill, ink) = if node.kind == "decide" {
        (p.signal_fill, p.signal_foreground)
    } else {
        (p.copper, p.background)
    };
    let base = row()
        .role("button")
        .label(shown.words.clone())
        .focusable(true)
        .hit()
        .h(36.0)
        .px(space::X5)
        .center_y()
        .radius(radius::pill(36.0));
    let base = if shown.primary && cx.primary == Some(&node.id) {
        base.fill(fill)
            .child(text::line(th, shown.words, brand::geist(14., 560., 20.)).color(ink))
    } else {
        base.border(1.0, mix(p.border, p.foreground, 0.25))
            .child(text::line(th, shown.words, brand::geist(14., 520., 20.)).color(p.foreground))
    };
    Some(ftll_design::theme::motion::press(base))
}
