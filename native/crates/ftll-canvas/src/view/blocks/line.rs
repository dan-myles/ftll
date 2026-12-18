use ftll_design::theme::brand;
use ftll_protocol::canvas::Node;
use rune::{El, LineCap, Shape, canvas};

use super::{tone, word};
use crate::view::{Ctx, layout::Geom};

pub(super) fn line(cx: &Ctx<'_>, node: &Node, g: &Geom) -> El {
    let p = brand::palette(cx.theme);
    let ink = tone(cx.theme, p, word(node, "tone"), p.silver);
    let weight = cx
        .number(node.props.get("weight"))
        .unwrap_or(1.5)
        .clamp(0.25, 32.);
    let dash = cx.number(node.props.get("dash")).unwrap_or_default();
    let [x, y, w, h] = g.rect;
    let [a, b] = g.ends.unwrap_or([[x, y + h / 2.], [x + w, y + h / 2.]]);
    let start = [a[0] - x, a[1] - y];
    let end = [b[0] - x, b[1] - y];
    let mut shape = Shape::new();
    if dash > 0. {
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let length = dx.hypot(dy);
        // Make the dashes longer on a crowded canvas instead of dropping the tail.
        let count = (8000 / cx.index.len().max(1)).min(256);
        let step = dash.max(0.5).max(length / (2. * count as f32));
        let at = |d: f32| [start[0] + dx * (d / length), start[1] + dy * (d / length)];
        for i in 0..count {
            let d = i as f32 * step * 2.;
            if d >= length {
                break;
            }
            shape = shape.line(at(d), at((d + step).min(length)), weight, LineCap::Butt, ink);
        }
    } else {
        shape = shape.line(start, end, weight, LineCap::Round, ink);
    }
    canvas(shape)
}
