use ftll_chart::{Axis, Kind, Series, Spec};
use ftll_design::theme::{brand, text};
use ftll_protocol::canvas::{Node, Value};
use rune::{El, canvas, el};

use super::word;
use crate::view::{Ctx, layout::Geom};

fn data(cx: &Ctx<'_>, node: &Node) -> Option<Spec> {
    if let Some(value) = node.props.get("spec") {
        let raw = match value {
            Value::Text(s) => std::borrow::Cow::Borrowed(s.as_str()),
            Value::Live(b) => std::borrow::Cow::Owned(cx.live.text(b)?),
            _ => return None,
        };
        if raw.len() > ftll_protocol::canvas::MAX_LINE {
            return None;
        }
        return serde_json::from_str(&raw).ok();
    }
    let bound;
    let data = match node.props.get("series")? {
        Value::List(data) => data,
        Value::Live(binding) => {
            let values = cx
                .live
                .series(binding)
                .or_else(|| cx.live.number(binding).map(|v| vec![v]))?;
            let start = values.len().saturating_sub(ftll_chart::spec::MAX_CATEGORIES);
            bound = values.into_iter().skip(start).map(Value::Num).collect();
            &bound
        }
        _ => return None,
    };
    let kind = match word(node, "kind") {
        Some("scatter") => Kind::Scatter,
        Some("area") => Kind::Area,
        Some("bar") => Kind::Bar,
        _ => Kind::Line,
    };
    let mut x = Axis::default();
    let mut series = Series {
        name: String::new(),
        values: Vec::new(),
        points: Vec::new(),
    };
    for (i, v) in data.iter().enumerate() {
        let key = (i + 1).to_string();
        let (name, value) = match v {
            Value::Text(s) => {
                let (label, v) = s.rsplit_once(':').unwrap_or((&key, s.as_str()));
                (label, v.parse::<f64>().ok()?)
            }
            _ => (key.as_str(), f64::from(cx.number(Some(v))?)),
        };
        if kind == Kind::Scatter {
            series.points.push([name.parse().ok()?, value]);
        } else {
            x.categories.push(name.to_owned());
            series.values.push(Some(value));
        }
    }
    Some(Spec {
        kind,
        x,
        y: Axis::default(),
        series: vec![series],
        height: None,
        stacked: false,
    })
}

// The layout clamps the baseline to the axis. A one-sided limit can put the entire
// data set outside it, even when the spec's explicit limits are in order.
fn drawable(spec: &Spec) -> bool {
    if spec.check().is_err() {
        return false;
    }
    let mut low = f64::INFINITY;
    for value in spec.series.iter().flat_map(|s| {
        s.values
            .iter()
            .flatten()
            .copied()
            .chain(s.points.iter().map(|p| p[1]))
    }) {
        if value.abs() > f64::from(f32::MAX) {
            return false;
        }
        low = low.min(value);
    }
    if matches!(spec.kind, Kind::Area | Kind::Bar) {
        low = low.min(0.);
    }
    spec.y.max.is_none_or(|max| max > spec.y.min.unwrap_or(low))
        && [&spec.x, &spec.y].iter().all(|axis| {
            [axis.min, axis.max]
                .into_iter()
                .flatten()
                .all(|v| v.abs() <= f64::from(f32::MAX))
        })
        && spec
            .series
            .iter()
            .flat_map(|s| &s.points)
            .all(|p| p[0].abs() <= f64::from(f32::MAX))
}

pub(super) fn chart(cx: &Ctx<'_>, node: &Node, g: &Geom) -> El {
    let th = cx.theme;
    let [_, _, w, h] = g.rect;
    let Some(mut spec) = data(cx, node).filter(drawable) else {
        let message = if node.props.contains_key("series") || node.props.contains_key("spec") {
            "Chart data unavailable"
        } else {
            "No chart data"
        };
        let p = brand::palette(th);
        return el()
            .center()
            .border(1., p.border)
            .radius(brand::RADIUS_CARD)
            .child(text::line(th, message, text::CAPTION).color(p.muted_foreground));
    };
    let (min, max) = ftll_chart::spec::HEIGHT;
    if spec.height.is_none() {
        spec.height = Some((h - 64.).clamp(min, max));
    }
    // Lay out a thumbnail at the chart's minimum height and scale it as
    // a whole. Clipping its baseline would change what its bars mean.
    let scale = (h / (spec.height.unwrap_or(min) + 64.)).clamp(0.01, 1.);
    let plot = ftll_chart::layout(&spec, w.max(1.) / scale);
    // At high density the tick labels alone can take a frame. Keep the
    // complete plot and its scale, with marks and grid in one Rune canvas.
    let drawings = cx.index.len().saturating_sub(cx.holes.len());
    if scale < 1. || drawings > 48 || drawings * plot.marks.len() > 4000 {
        return el().clip_rounded(0.).child(
            canvas(crate::view::chart::marks(th, &plot, Some(spec.kind)))
                .absolute(0., (h - plot.height * scale) * 0.5)
                .size(plot.width, plot.height)
                .origin(0., 0.)
                .scale(scale),
        );
    }
    el().clip_rounded(0.)
        .center_y()
        .child(crate::view::chart::view(th, node.id.as_str(), &plot))
}
