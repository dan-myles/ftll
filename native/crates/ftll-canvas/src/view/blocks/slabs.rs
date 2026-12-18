use ftll_design::theme::brand;
use ftll_protocol::canvas::{MAX_BLOCK_GRAINS, MAX_GRAINS, Node, Value};
use rune::{Color, El, LineCap, Shape, canvas};

use super::{dial::captions, tone, word};
use crate::expr::hash;
use crate::view::{Ctx, layout::Geom};

fn face(mut shape: Shape, [a, b, c, d]: [[f32; 2]; 4], ink: Color, count: usize, seed: f32) -> Shape {
    shape = shape.fill([a, b, c, d], ink.alpha(0.16)).stroke_with(
        [a, b, c, d],
        true,
        0.75,
        LineCap::Butt,
        ink.alpha(0.58),
    );
    for i in 0..count {
        let u = hash(i as f32, seed, 0.);
        let v = hash(i as f32, seed, 1.);
        let x = a[0] + u * (b[0] - a[0]) + v * (d[0] - a[0]);
        let y = a[1] + u * (b[1] - a[1]) + v * (d[1] - a[1]);
        shape = shape.rect([x, y, 1.6, 1.6], ink.alpha(0.1 + 0.72 * hash(i as f32, seed, 2.)));
    }
    shape
}

pub(super) fn slabs(cx: &Ctx<'_>, node: &Node, g: &Geom) -> El {
    let p = brand::palette(cx.theme);
    let accent = tone(cx.theme, p, word(node, "tone"), p.sage);
    let [_, _, w, h] = g.rect;
    let num = |key: &str, d| cx.number(node.props.get(key)).unwrap_or(d);
    let n = num("n", 6.).clamp(1., 24.) as usize;
    let lift = num("lift", n.div_ceil(2) as f32) as usize;
    let depth = h * num("depth", 0.16).clamp(0.04, 0.4);
    let dy = (h - depth) / n as f32;
    let gap = (dy * 0.12).min(6.);
    let height = dy - gap;
    let offset = w * 0.23;
    let width = w * 0.52;
    let rise = depth * 0.65;
    let budget = (MAX_GRAINS as usize / cx.index.len().div_ceil(4).max(1)).min(MAX_BLOCK_GRAINS as usize);
    let mut shape = Shape::with_capacity(budget + n * 10);
    let mut labels = Vec::new();
    for i in (1..=n).rev() {
        let lifted = i == lift;
        let x = if lifted { 0. } else { offset };
        let y = (i - 1) as f32 * dy + rise + if lifted { gap } else { 0. };
        let ink = if lifted { accent } else { p.silver };
        let a = [x, y];
        let b = [x + width, y + depth - rise];
        let c = [x + w - offset, y + depth - 2. * rise];
        let d = [x + w - offset - width, y - rise];
        let down = |[x, y]: [f32; 2]| [x, y + height];
        if lifted {
            shape = shape.stroke(
                [b, [b[0] + offset, b[1]], [c[0] + offset, c[1]], c],
                1.,
                accent.alpha(0.65),
            );
        }
        let top = [a, b, c, d];
        let left = [a, b, down(b), down(a)];
        let right = [b, c, down(c), down(b)];
        for corners in [top, left, right] {
            shape = shape.fill(corners, p.background);
        }
        let grains = budget / (n + 1 + usize::from(lift > 1 && lift <= n));
        shape = face(
            shape,
            top,
            ink,
            if i == 1 || lifted { grains } else { 0 },
            i as f32,
        );
        shape = face(shape, left, ink, grains * 2 / 3, i as f32 + 32.);
        shape = face(shape, right, ink, grains / 3, i as f32 + 64.);
        shape = shape.fill(right, p.background.alpha(0.32));
        if let Some(Value::List(items)) = node.props.get("labels")
            && let Some(Value::Text(label)) = items.get(i - 1)
            && height >= 20.
        {
            labels.push((
                [(a[0] + b[0]) / 2., (a[1] + b[1] + height) / 2.],
                label.as_str(),
                p.foreground,
            ));
        }
    }
    captions(cx, canvas(shape), [w, h], labels)
}
