use std::collections::VecDeque;

use ftll_design::theme::brand;
use ftll_protocol::canvas::{Binding, MAX_LIST, Node, Value};
use rune::{El, Shape, canvas};

use super::{tone, word};
use crate::view::{Ctx, layout::Geom};

pub(crate) struct History {
    source: Binding,
    values: VecDeque<f32>,
}

fn values(cx: &Ctx<'_>, node: &Node, n: usize) -> Vec<f32> {
    let mut saved = cx.canvas.histories.borrow_mut();
    let items = match node.props.get("values") {
        Some(v @ Value::Live(_)) => std::slice::from_ref(v),
        Some(Value::List(items)) => items.as_slice(),
        _ => &[],
    };
    if let [Value::Live(b)] = items {
        if let Some(series) = cx.live.series(b) {
            saved.remove(&node.id);
            return series
                .iter()
                .skip(series.len().saturating_sub(n))
                .copied()
                .filter(|v| v.is_finite())
                .collect();
        }
        if let Some(v) = cx.live.number(b).filter(|v| v.is_finite()) {
            let history = saved.entry(node.id.clone()).or_insert_with(|| History {
                source: b.clone(),
                values: VecDeque::new(),
            });
            if history.source != *b {
                history.source = b.clone();
                history.values.clear();
            }
            let values = &mut history.values;
            if values.back() != Some(&v) {
                values.push_back(v);
            }
            values.drain(..values.len().saturating_sub(n));
            return values.iter().copied().collect();
        }
        saved.remove(&node.id);
        return Vec::new();
    }
    saved.remove(&node.id);
    items
        .iter()
        .skip(items.len().saturating_sub(n))
        .filter_map(|v| match v {
            Value::Text(s) => s.parse().ok(),
            _ => cx.number(Some(v)),
        })
        .filter(|v| v.is_finite())
        .collect()
}

pub(super) fn spark(cx: &Ctx<'_>, node: &Node, g: &Geom) -> El {
    let p = brand::palette(cx.theme);
    let ink = tone(cx.theme, p, word(node, "tone"), p.sage);
    let [_, _, w, h] = g.rect;
    let n = cx
        .number(node.props.get("n"))
        .unwrap_or(64.)
        .clamp(1., MAX_LIST as f32) as usize;
    let values = values(cx, node, n);
    let mut shape = Shape::new();
    if values.is_empty() {
        return canvas(shape.rect([0., h * 0.5, w, 1.], p.border));
    }
    let low = values.iter().copied().fold(f32::INFINITY, f32::min);
    let high = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let point = |i: usize, v: f32| {
        let share = if values.len() > 1 {
            i as f32 / (values.len() - 1) as f32
        } else {
            1.
        };
        let height = if high > low {
            ((f64::from(high) - f64::from(v)) / (f64::from(high) - f64::from(low))) as f32
        } else {
            0.5
        };
        [4. + share * (w - 8.), 4. + height * (h - 8.)]
    };
    let line: Vec<_> = values.iter().enumerate().map(|(i, &v)| point(i, v)).collect();
    let [x, y] = line[line.len() - 1];
    if line.len() > 1 {
        let mut area = line.clone();
        area.extend([[x, h], [4., h]]);
        shape = shape.fill(area, ink.alpha(0.10)).stroke(line, 1.75, ink);
    }
    canvas(shape.rounded_rect([x - 3., y - 3., 6., 6.], 3., ink))
}
