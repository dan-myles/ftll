use ftll_design::theme::brand;
use ftll_protocol::canvas::Node;
use rune::{El, el};

use super::{tone, word};
use crate::view::{Ctx, layout::Geom};

pub(super) fn circle(cx: &Ctx<'_>, node: &Node, g: &Geom) -> El {
    let th = cx.theme;
    let p = brand::palette(th);
    let [_, _, w, h] = g.rect;
    let d = w.min(h).max(0.);
    let mut disc = el()
        .absolute((w - d) / 2., (h - d) / 2.)
        .size(d, d)
        .radius(d / 2.);
    let fill = word(node, "fill");
    if fill.is_some() {
        disc = disc.fill(tone(th, p, fill, p.silver));
    }
    let stroke = word(node, "line").or_else(|| word(node, "tone"));
    if stroke.is_some() || fill.is_none() {
        let width = cx
            .number(node.props.get("weight"))
            .unwrap_or(1.5)
            .clamp(0., 32.)
            .min(d / 2.);
        disc = disc.border(width, tone(th, p, stroke, p.silver));
    }
    el().child(disc)
}
