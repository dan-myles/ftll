//! A chart spec drawn natively: `ftll-chart`'s layout as one Rune canvas for the marks, with its
//! labels as text over it. Pixel-exact in both themes and redrawn for nothing when the theme
//! flips, since the colours come from the theme at draw time.

use ftll_chart::layout::{Align, DOT, Mark, Plot, RING, Seg, Tone};
use ftll_chart::svg::legend_positions;
use rune::{El, LineCap, Path, Shape, canvas, col, el, row};

use crate::theme::{Theme, radius, text};

/// The widest a label's box gets; labels are laid in boxes so they can end or centre on a point.
const LABEL_BOX: f32 = 200.0;
/// A circle as a polygon this many sides.
const CIRCLE: usize = 20;

fn colour(th: &Theme, tone: Tone) -> rune::Color {
    match tone {
        Tone::Series(i) => crate::theme::visual::series_colour(th, i),
        Tone::Line => th.line,
        Tone::LineStrong => th.line_strong,
        Tone::Ink2 => th.ink2,
        Tone::Ink3 => th.ink3,
        // The card's ground.
        Tone::Ground => th.raised,
    }
}

fn path(segs: &[Seg]) -> Path {
    segs.iter().fold(Path::new(), |p, seg| match *seg {
        Seg::Move(a) => p.move_to(a),
        Seg::Line(a) => p.line_to(a),
        Seg::Quad(c, a) => p.quad_to(c, a),
        Seg::Close => p.close(),
    })
}

fn circle(at: [f32; 2], r: f32) -> Vec<[f32; 2]> {
    (0..CIRCLE)
        .map(|i| {
            let a = i as f32 * std::f32::consts::TAU / CIRCLE as f32;
            [at[0] + a.cos() * r, at[1] + a.sin() * r]
        })
        .collect()
}

/// The marks as one shape.
pub fn shape(th: &Theme, plot: &Plot) -> Shape {
    let mut shape = Shape::new();
    for mark in &plot.marks {
        shape = match mark {
            Mark::Fill {
                path: segs,
                tone,
                alpha,
            } => shape.fill_path(&path(segs), colour(th, *tone).alpha(colour(th, *tone).a * alpha)),
            Mark::Stroke { points, tone } => {
                let p = points.iter().enumerate().fold(Path::new(), |p, (i, pt)| {
                    if i == 0 { p.move_to(*pt) } else { p.line_to(*pt) }
                });
                shape.stroke_path(&p, ftll_chart::layout::STROKE, LineCap::Round, colour(th, *tone))
            }
            Mark::Rule { a, b, tone } => {
                // On the half point, so a 1 pt hairline lands on whole device pixels at 2x.
                let (a, b) = ([a[0], a[1].round() + 0.5], [b[0], b[1].round() + 0.5]);
                shape.line(a, b, 1.0, LineCap::Butt, colour(th, *tone))
            }
            Mark::Dot { at, tone } => shape
                .fill(circle(*at, DOT + RING), colour(th, Tone::Ground))
                .fill(circle(*at, DOT), colour(th, *tone)),
        };
    }
    shape
}

fn label(th: &Theme, x: f32, y: f32, words: &str, align: Align, tone: Tone) -> El {
    let line = text::line(th, words, text::FIGURE).color(colour(th, tone));
    let (left, r) = match align {
        Align::Start => (x, row().justify_start()),
        Align::Middle => (x - LABEL_BOX / 2.0, row().justify_center()),
        Align::End => (x - LABEL_BOX, row().justify_end()),
    };
    r.absolute(left, y - text::FIGURE.line_height / 2.0)
        .w(LABEL_BOX)
        .h(text::FIGURE.line_height)
        .center_y()
        .child(line)
}

/// `plot`, `plot.width` by `plot.height` points.
pub fn view(th: &Theme, key: &str, plot: &Plot) -> El {
    let mut chart = el()
        .key(format!("chart-{key}"))
        .size(plot.width, plot.height)
        .child(
            canvas(shape(th, plot))
                .absolute(0.0, 0.0)
                .size(plot.width, plot.height),
        );
    for l in &plot.labels {
        chart = chart.child(label(th, l.x, l.y, &l.text, l.align, l.tone));
    }
    for (entry, x) in plot.legend.iter().zip(legend_positions(&plot.legend, plot.width)) {
        let key_mark = el()
            .size(10.0, 10.0)
            .radius(radius::PIXEL)
            .fill(colour(th, entry.tone));
        chart = chart.child(
            row()
                .absolute(x, plot.legend_y - text::FIGURE.line_height / 2.0)
                .h(text::FIGURE.line_height)
                .center_y()
                .gap(6.0)
                .child(key_mark)
                .child(text::line(th, entry.name.clone(), text::FIGURE).color(th.ink2)),
        );
    }
    col().child(chart)
}

/// A pair of stacked counts can share the baseline and totals. Keep the full
/// axes and legend for measurements, missing values and explicit scale bounds.
pub(super) fn counts(th: &Theme, key: &str, spec: &ftll_chart::Spec, width: f32) -> Option<El> {
    use crate::theme::glass;
    use ftll_design::theme::brand::palette;

    let [lower, upper] = spec.series.as_slice() else {
        return None;
    };
    let categories = &spec.x.categories;
    let total_label = spec.y.label.as_deref()?;
    if spec.kind != ftll_chart::Kind::Bar
        || !spec.stacked
        || spec.y.unit.is_some()
        || spec.y.max.is_some()
        || spec.y.min.unwrap_or_default() != 0.
        || spec.height.is_some()
        || categories.len() < 3
        || width / (categories.len() as f32) < 18.
        || lower
            .values
            .iter()
            .chain(&upper.values)
            .any(|v| v.is_none_or(|n| n.fract() != 0.))
    {
        return None;
    }
    let pairs = lower
        .values
        .iter()
        .zip(&upper.values)
        .map(|(a, b)| (a.unwrap_or_default(), b.unwrap_or_default()));
    let peak = pairs.clone().map(|(a, b)| a + b).fold(0., f64::max);
    let a: f64 = lower.values.iter().flatten().sum();
    let b: f64 = upper.values.iter().flatten().sum();
    if peak == 0. || a + b > 2_f64.powi(f64::MANTISSA_DIGITS as i32) {
        return None;
    }
    let p = palette(th);
    let mut bars = row()
        .w_full()
        .h(139.)
        .gap(10.)
        .border_sides(glass::BOTTOM, p.border);
    for (label, (low, high)) in categories.iter().zip(pairs) {
        let help = format!("{label} · {} {low} · {} {high}", lower.name, upper.name);
        let height = |v: f64| (v / peak * 136.) as f32;
        bars = bars.child(
            col()
                .w(0.)
                .grow(1.)
                .h_full()
                .justify_end()
                .gap(3.)
                .label(help.clone())
                .help(help)
                .children((high > 0.).then(|| {
                    el().w_full()
                        .h(height(high))
                        .fill(p.chart_3)
                        .radius(radius::CHART)
                }))
                .children(
                    (low > 0.).then(|| el().w_full().h(height(low)).fill(p.live).radius(radius::CHART)),
                ),
        );
    }
    let mut labels = row().w_full().gap(12.);
    let mut totals = row()
        .key(format!("visual-totals-{key}"))
        .w_full()
        .gap(12.)
        .py(20.)
        .border_sides(glass::HORIZONTAL, p.border);
    for (i, (name, value)) in [(total_label, a + b), (&lower.name, a), (&upper.name, b)]
        .into_iter()
        .enumerate()
    {
        if i > 0 {
            labels = labels.child(el().grow(1.));
        }
        labels = labels.child(
            text::clipped(th, &categories[i * (categories.len() - 1) / 2], text::TURN_META)
                .color(p.muted_foreground)
                .shrink(),
        );
        let number = ftll_chart::layout::format(value, 1., None);
        totals = totals.child(
            col()
                .w(0.)
                .grow(1.)
                .gap(3.)
                .child(
                    text::clipped(th, name, text::TURN_DETAIL)
                        .color(p.muted_foreground)
                        .help(name.to_owned()),
                )
                .child(
                    text::clipped(th, &number, text::RESULT_VALUE)
                        .color(p.foreground)
                        .help(number),
                ),
        );
    }
    Some(
        col()
            .key(format!("chart-{key}"))
            .w_full()
            .gap(24.)
            .child(col().w_full().gap(14.).child(bars).child(labels))
            .child(totals),
    )
}
