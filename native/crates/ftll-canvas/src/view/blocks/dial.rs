use ftll_design::theme::{brand, text};
use ftll_protocol::canvas::{Node, Value};
use rune::{Color, El, LineCap, Shape, canvas, el};

use super::{tone, word};
use crate::expr::hash;
use crate::view::{Ctx, layout::Geom};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Rim {
    center: [f32; 2],
    radius: f32,
    start: f32,
    sweep: f32,
}

impl Rim {
    pub(crate) fn new(node: &Node, [x, y, w, h]: [f32; 4]) -> Self {
        let degrees = |key: &str, default| match node.props.get(key) {
            Some(Value::Deg(d)) => *d,
            _ => default,
        };
        let start = degrees("from", -225.0);
        Self {
            center: [x + w * 0.5, y + h * 0.5],
            radius: w.min(h).max(0.0) * 0.39,
            start: (start % 360.0).to_radians(),
            sweep: (degrees("to", 45.0) - start).clamp(-360.0, 360.0).to_radians(),
        }
    }

    pub(crate) fn point(self, share: f32, radius: f32) -> [f32; 2] {
        let (s, c) = (self.start + self.sweep * share).sin_cos();
        [
            self.center[0] + self.radius * radius * c,
            self.center[1] + self.radius * radius * s,
        ]
    }

    fn share(self, degrees: f32) -> f32 {
        let delta = (degrees.to_radians() - self.start) * self.sweep.signum();
        delta.rem_euclid(std::f32::consts::TAU) / self.sweep.abs()
    }
}

pub(super) fn dial(cx: &Ctx<'_>, node: &Node, g: &Geom) -> El {
    let value = cx.number(node.props.get("value")).map(|n| n.clamp(0.0, 1.0));
    let [left, top, w, h] = g.rect;
    let th = cx.theme;
    let p = brand::palette(th);
    let mut face = rim(cx, node, g, value.unwrap_or_default());
    // A metric or label pinned to the hub replaces the default percentage.
    if let Some(value) = value
        && word(node, "readout") != Some("off")
        && w.min(h) >= 80.0
        && !super::covered(&cx.holes, [left + w * 0.5, top + h * 0.5])
    {
        let font = if w.min(h) < 160.0 {
            text::UI
        } else {
            brand::pixel(36., 400., 44.)
        };
        face = face.child(
            el().absolute(0., 0.)
                .w(w)
                .h(h)
                .center()
                .child(text::line(th, format!("{:.0}%", value * 100.0), font).color(p.foreground)),
        );
    }
    face
}

pub(super) fn rim(cx: &Ctx<'_>, node: &Node, g: &Geom, now: f32) -> El {
    let th = cx.theme;
    let p = brand::palette(th);
    let accent = tone(th, p, word(node, "tone"), p.copper);
    let [_, _, w, h] = g.rect;
    let rim = Rim::new(node, [0., 0., w, h]);
    let budget = 6000 / cx.index.len().max(1);
    let ticks = cx.number(node.props.get("ticks")).unwrap_or(60.).clamp(1., 180.) as usize;
    let ticks = ticks.min(budget);
    let count = (rim.radius * rim.sweep.abs() * 4.) as usize;
    let count = count.min(4000).min(budget);
    let mut shape = Shape::with_capacity(count + ticks + 8);
    let arc = |from: f32, to: f32| {
        let segments = budget.clamp(12, 96);
        (0..=segments)
            .map(|i| rim.point(from + (to - from) * i as f32 / segments as f32, 1.))
            .collect::<Vec<_>>()
    };
    let width = rim.radius * 0.16;
    shape = shape.stroke_with(arc(0., 1.), false, width, LineCap::Butt, p.silver.alpha(0.09));
    if now > 0. {
        shape = shape.stroke_with(arc(0., now), false, width, LineCap::Butt, accent.alpha(0.12));
    }
    for i in 0..count {
        let u = (i as f32 + hash(i as f32, 0., 0.)) / count as f32;
        let r = hash(i as f32, 1., 0.);
        let [x, y] = rim.point(u, 0.92 + r * 0.16);
        let ink = if u < now { accent } else { p.silver };
        let side = (width * 0.06).clamp(0.6, 1.6);
        shape = shape.rect(
            [x - side / 2., y - side / 2., side, side],
            ink.alpha(0.12 + 0.66 * r),
        );
    }
    for i in 0..=ticks {
        let u = i as f32 / ticks as f32;
        let big = i % 5 == 0 || i == ticks;
        let ink = if u <= now { accent } else { p.silver };
        shape = shape.line(
            rim.point(u, 1.115),
            rim.point(u, if big { 1.18 } else { 1.14 }),
            1.,
            LineCap::Butt,
            ink.alpha(if big { 0.8 } else { 0.42 }),
        );
    }
    let mut labels = Vec::new();
    let degrees = (node.kind == "dial").then_some(rim);
    for (u, label) in marks(node, degrees) {
        shape = shape.line(
            rim.point(u, 0.87),
            rim.point(u, 1.09),
            1.5,
            LineCap::Round,
            p.foreground,
        );
        labels.push((rim.point(u, 1.235), label, p.foreground));
    }
    let [x, y] = rim.point(now, 1.12);
    shape = shape
        .line(rim.point(now, 0.82), [x, y], 2., LineCap::Round, accent)
        .rounded_rect([x - 4., y - 4., 8., 8.], 4., accent);
    captions(cx, canvas(shape), [w, h], labels)
}

pub(super) fn captions<'a>(
    cx: &Ctx<'_>,
    mut face: El,
    [w, h]: [f32; 2],
    labels: impl IntoIterator<Item = ([f32; 2], &'a str, Color)>,
) -> El {
    let mut placed: Vec<(f32, f32, f32)> = Vec::new();
    // A crowded graph still needs every anchor and edge. Share the more
    // expensive text layout across the canvas, in the author's label order.
    let budget = 600 / cx.index.len().max(1);
    for ([x, y], label, color) in labels {
        if placed.len() >= budget || w < 50. || h < 20. {
            break;
        }
        let width = (label.chars().take(22).count() as f32 * 7.5 + 8.).min(w);
        let x = (x - width / 2.).clamp(0., w - width);
        let y = (y - 9.).clamp(0., h - 18.);
        if placed
            .iter()
            .any(|&(l, r, t)| (t - y).abs() < 20. && x < r && x + width > l)
        {
            continue;
        }
        placed.push((x, x + width, y));
        face = face.child(
            el().absolute(x, y)
                .w(width)
                .center()
                .child(text::clipped(cx.theme, label, text::CAPTION).color(color)),
        );
    }
    face
}

pub(super) fn marks(node: &Node, degrees: Option<Rim>) -> impl Iterator<Item = (f32, &str)> {
    let key = if degrees.is_some() { "marks" } else { "events" };
    let items = match node.props.get(key) {
        Some(Value::List(items)) => items.as_slice(),
        _ => &[],
    };
    items.iter().take(24).filter_map(move |item| {
        let Value::Text(mark) = item else { return None };
        let (at, label) = mark.split_once(':')?;
        let u = if let Some(rim) = degrees {
            rim.share(at.trim_end_matches("deg").parse().ok()?)
        } else if let Some(pct) = at.strip_suffix('%') {
            pct.parse::<f32>().ok()? / 100.
        } else {
            at.parse().ok()?
        };
        (0.0..=1.00001).contains(&u).then_some((u.min(1.), label))
    })
}
