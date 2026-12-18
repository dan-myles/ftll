use ftll_design::theme::brand;
use ftll_protocol::canvas::Node;
use rune::{El, Shape, canvas};

use super::{dial, tone, word};
use crate::view::{Ctx, layout::Geom};

pub(super) fn timeline(cx: &Ctx<'_>, node: &Node, g: &Geom) -> El {
    let now = cx.number(node.props.get("now")).unwrap_or_default().clamp(0., 1.);
    if node.props.contains_key("from") || node.props.contains_key("to") {
        return dial::rim(cx, node, g, now);
    }
    let th = cx.theme;
    let p = brand::palette(th);
    let accent = tone(th, p, word(node, "tone"), p.copper);
    let [_, _, w, h] = g.rect;
    let y = h / 2.;
    let x = w * now;
    let ticks = cx.number(node.props.get("ticks")).unwrap_or(60.).clamp(1., 180.) as usize;
    let ticks = ticks.min((w / 3.).max(1.) as usize);
    let mut shape = Shape::with_capacity(ticks + 5)
        .rect([0., y - 0.5, w, 1.], p.silver.alpha(0.44))
        .rect([0., y - 1., x, 2.], accent);
    for i in 0..=ticks {
        let u = i as f32 / ticks as f32;
        let tick = if i % 5 == 0 || i == ticks { 12. } else { 5. };
        let ink = if u <= now { accent } else { p.silver };
        shape = shape.rect([u * w - 0.5, y - 4. - tick, 1., tick], ink.alpha(0.65));
    }
    let mut labels = Vec::new();
    for (u, label) in dial::marks(node, None) {
        let at = w * u;
        let ink = if u <= now { accent } else { p.silver };
        shape = shape.rounded_rect([at - 3., y - 3., 6., 6.], 3., ink);
        labels.push(([at, y + 20.], label, p.foreground));
    }
    shape =
        shape
            .rect([x - 1., y - 20., 2., 26.], accent)
            .rounded_rect([x - 4., y - 24., 8., 8.], 4., accent);
    dial::captions(cx, canvas(shape), [w, h], labels)
}
