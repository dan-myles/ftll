//! Chart marks and labels shared by the conversation and the canvas.

use ftll_chart::Kind;
use ftll_chart::layout::{Align, DOT, Mark, Plot, RING, Seg, Tone};
use ftll_chart::svg::legend_positions;
use rune::{El, LineCap, Path, Shape, canvas, col, el, row};

use ftll_design::theme::{Theme, radius, text};

/// The widest a label's box gets; labels are laid in boxes so they can end or centre on a point.
const LABEL_BOX: f32 = 200.0;
/// A circle as a polygon this many sides.
const CIRCLE: usize = 20;

fn colour(th: &Theme, tone: Tone) -> rune::Color {
    match tone {
        Tone::Series(i) => ftll_design::theme::visual::series_colour(th, i),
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
    marks(th, plot, None)
}

/// The same data and scales, without tessellating every bar corner or dot.
pub(super) fn marks(th: &Theme, plot: &Plot, compact: Option<Kind>) -> Shape {
    let mut shape = Shape::new();
    for mark in &plot.marks {
        shape = match mark {
            Mark::Fill { path, tone, .. } if compact == Some(Kind::Bar) => {
                let mut left = f32::INFINITY;
                let mut top = f32::INFINITY;
                let mut right = f32::NEG_INFINITY;
                let mut bottom = f32::NEG_INFINITY;
                for seg in path {
                    let [x, y] = match *seg {
                        Seg::Move(p) | Seg::Line(p) | Seg::Quad(_, p) => p,
                        Seg::Close => continue,
                    };
                    left = left.min(x);
                    top = top.min(y);
                    right = right.max(x);
                    bottom = bottom.max(y);
                }
                shape.rect([left, top, right - left, bottom - top], colour(th, *tone))
            }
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
            Mark::Dot { at: [x, y], tone } if compact.is_some() => {
                let rect = |r: f32| [x - r, y - r, r * 2., r * 2.];
                shape
                    .rounded_rect(rect(DOT + RING), DOT + RING, colour(th, Tone::Ground))
                    .rounded_rect(rect(DOT), DOT, colour(th, *tone))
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
