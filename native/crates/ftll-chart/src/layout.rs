//! A checked [`Spec`] laid out at a width: marks, rules and labels in points, with colours as
//! roles. The app draws a [`Plot`] with Rune and the commander writes it as SVG
//! ([`crate::svg`]), so both show the same chart.
//!
//! The marks follow the dataviz rules: 2 pt lines, bars with 4 pt rounded ends on the baseline's
//! far side, a 2 pt ground gap between stacked segments and between bars in a group, 8 pt dots
//! ringed in the ground, recessive hairline grid, one way to tell series apart (names at the
//! line ends of a line or area chart, a legend otherwise, never both), and value labels on a
//! lone series of up to twelve bars.

use crate::spec::{Kind, Spec};

/// Every label's type: 12 pt figures. An average advance for laying labels out, generous so
/// nothing collides when the real face is a little wider.
pub const FONT: f32 = 12.0;
const ADVANCE: f32 = 0.6 * FONT;
/// A label row's height.
pub const ROW: f32 = 16.0;
/// The plot's height when the spec gives none.
pub const DEFAULT_HEIGHT: f32 = 220.0;
/// The gap between stacked segments and between bars of one group, in the ground's colour.
pub const GAP: f32 = 2.0;
/// A bar's rounded end, and the widest a bar gets.
pub const BAR_RADIUS: f32 = 4.0;
const BAR_MAX: f32 = 40.0;
/// Line width, dot radius, and the ground ring around a dot.
pub const STROKE: f32 = 2.0;
pub const DOT: f32 = 4.0;
pub const RING: f32 = 2.0;
/// How much of its series' colour an area fills with.
pub const AREA_ALPHA: f32 = 0.16;

/// A colour, by role; the drawer maps roles to its theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Series `i` (0-based) of the palette.
    Series(usize),
    /// Grid lines.
    Line,
    /// The baseline.
    LineStrong,
    Ink2,
    Ink3,
    /// The chart's ground: gaps and rings.
    Ground,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Start,
    Middle,
    End,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Label {
    /// The anchor: `align` says which end of the text sits at `x`.
    pub x: f32,
    /// The text's vertical centre.
    pub y: f32,
    pub text: String,
    pub align: Align,
    pub tone: Tone,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Seg {
    Move([f32; 2]),
    Line([f32; 2]),
    Quad([f32; 2], [f32; 2]),
    Close,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Mark {
    /// A filled outline (bars, areas): `alpha` of its tone.
    Fill { path: Vec<Seg>, tone: Tone, alpha: f32 },
    /// An open polyline, [`STROKE`] wide.
    Stroke { points: Vec<[f32; 2]>, tone: Tone },
    /// A hairline from `a` to `b`.
    Rule { a: [f32; 2], b: [f32; 2], tone: Tone },
    /// A dot of radius [`DOT`], ringed by [`RING`] of ground.
    Dot { at: [f32; 2], tone: Tone },
}

#[derive(Debug, Clone, PartialEq)]
pub struct LegendEntry {
    pub name: String,
    pub tone: Tone,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plot {
    pub width: f32,
    pub height: f32,
    /// In draw order: grid, then marks, then the baseline.
    pub marks: Vec<Mark>,
    pub labels: Vec<Label>,
    /// The legend, drawn in a row across the top (`legend_y` is its centre). Empty for one series.
    pub legend: Vec<LegendEntry>,
    pub legend_y: f32,
}

/// The axis's ticks: round steps of 1, 2 or 5 × 10ⁿ covering `lo..hi`, about `count` of them.
pub fn ticks(lo: f64, hi: f64, count: usize) -> (f64, f64, f64) {
    let span = (hi - lo).abs().max(f64::EPSILON);
    let raw = span / count.max(1) as f64;
    let mag = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0]
        .into_iter()
        .map(|m| m * mag)
        .find(|s| span / s <= count as f64)
        .unwrap_or(10.0 * mag);
    ((lo / step).floor() * step, (hi / step).ceil() * step, step)
}

/// `v` as a tick shows it: grouped thousands, `k` and `M` for large steps, the unit after.
pub fn format(v: f64, step: f64, unit: Option<&str>) -> String {
    let (scaled, suffix, step) = if step >= 1e6 {
        (v / 1e6, "M", step / 1e6)
    } else if step >= 1e3 && v.abs() >= 1e4 {
        (v / 1e3, "k", step / 1e3)
    } else {
        (v, "", step)
    };
    let decimals = if step >= 1.0 {
        0
    } else {
        (-step.log10().floor()) as usize
    };
    let mut s = format!("{:.*}", decimals.min(4), scaled);
    if s == "-0" {
        s = "0".into();
    }
    if decimals == 0 && suffix.is_empty() {
        s = group(&s);
    }
    s.push_str(suffix);
    match unit {
        Some("%") => s + "%",
        Some(u) if !u.is_empty() => format!("{s} {u}"),
        _ => s,
    }
}

fn group(digits: &str) -> String {
    let (sign, digits) = digits.strip_prefix('-').map_or(("", digits), |d| ("-", d));
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    format!("{sign}{out}")
}

/// How wide `text` lays out at [`FONT`], about.
pub fn text_width(text: &str) -> f32 {
    text.chars().count() as f32 * ADVANCE
}

struct Scale {
    d0: f64,
    d1: f64,
    r0: f32,
    r1: f32,
}

impl Scale {
    fn at(&self, v: f64) -> f32 {
        let t = if self.d1 == self.d0 {
            0.5
        } else {
            (v - self.d0) / (self.d1 - self.d0)
        };
        self.r0 + (self.r1 - self.r0) * t as f32
    }
}

/// `spec` (already checked) laid out `width` points wide.
pub fn layout(spec: &Spec, width: f32) -> Plot {
    let multi = spec.series.len() > 1;
    let categorical = spec.categorical();
    let n_cat = spec.x.categories.len();

    // The y extent: stacked sums for stacks, zero kept for bars and areas.
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let mut see = |v: f64| {
        lo = lo.min(v);
        hi = hi.max(v);
    };
    if spec.stacked {
        for c in 0..n_cat {
            see(spec.series.iter().filter_map(|s| s.values[c]).sum());
        }
    } else {
        for s in &spec.series {
            s.values.iter().flatten().for_each(|v| see(*v));
            s.points.iter().for_each(|p| see(p[1]));
        }
    }
    if matches!(spec.kind, Kind::Bar | Kind::Area) {
        see(0.0);
    }
    if !lo.is_finite() {
        (lo, hi) = (0.0, 1.0);
    }
    let lo = spec.y.min.unwrap_or(lo);
    let hi = spec.y.max.unwrap_or(hi);
    let plot_h = spec.height.unwrap_or(DEFAULT_HEIGHT);
    let tick_count = ((plot_h / 48.0).round() as usize).clamp(3, 8);
    let (y_lo, y_hi, y_step) = ticks(lo, hi.max(lo + f64::EPSILON), tick_count);
    let y_lo = spec.y.min.unwrap_or(y_lo);
    let y_hi = spec.y.max.unwrap_or(y_hi);
    let y_unit = spec.y.unit.as_deref();
    let mut y_ticks = Vec::new();
    let mut t = (y_lo / y_step).ceil() * y_step;
    while t <= y_hi + y_step * 1e-9 && y_ticks.len() < 16 {
        y_ticks.push(t);
        t += y_step;
    }

    // Gutters: tick labels on the left; direct labels on the right of a line chart.
    let tick_labels: Vec<String> = y_ticks.iter().map(|v| format(*v, y_step, y_unit)).collect();
    let gutter = tick_labels.iter().map(|s| text_width(s)).fold(0.0, f32::max) + 8.0;
    // Every line is named at its end, so the chart needs no legend; bars and dots get one.
    let direct = multi && matches!(spec.kind, Kind::Line | Kind::Area);
    let legend = multi && !direct;
    let right = if direct {
        (spec
            .series
            .iter()
            .map(|s| text_width(&s.name))
            .fold(0.0, f32::max)
            + 12.0)
            .min(140.0)
    } else {
        4.0
    };
    let has_title_row = legend || spec.y.label.is_some();
    let top = if has_title_row { ROW + 12.0 } else { ROW / 2.0 };
    let x0 = gutter;
    let x1 = (width - right).max(x0 + 40.0);
    let y0 = top;
    let y1 = top + plot_h;
    let ys = Scale {
        d0: y_lo,
        d1: y_hi,
        r0: y1,
        r1: y0,
    };

    let mut plot = Plot {
        width,
        height: 0.0,
        marks: Vec::new(),
        labels: Vec::new(),
        legend: Vec::new(),
        legend_y: ROW / 2.0,
    };

    // The grid and its labels.
    for (v, text) in y_ticks.iter().zip(tick_labels) {
        let y = ys.at(*v);
        if *v != 0.0 || y_lo > 0.0 {
            plot.marks.push(Mark::Rule {
                a: [x0, y],
                b: [x1, y],
                tone: Tone::Line,
            });
        }
        plot.labels.push(Label {
            x: x0 - 8.0,
            y,
            text,
            align: Align::End,
            tone: Tone::Ink3,
        });
    }

    // The x axis: bands for categories, a scale for numbers.
    let band = (x1 - x0) / n_cat.max(1) as f32;
    let band_mid = |c: usize| x0 + band * (c as f32 + 0.5);
    let mut xs = Scale {
        d0: 0.0,
        d1: 1.0,
        r0: x0,
        r1: x1,
    };
    let label_y = y1 + 6.0 + ROW / 2.0;
    if categorical {
        let widest = spec
            .x
            .categories
            .iter()
            .map(|c| text_width(c))
            .fold(0.0, f32::max)
            + 8.0;
        let every = ((widest / band).ceil() as usize).max(1);
        for (c, name) in spec.x.categories.iter().enumerate() {
            if c % every == 0 {
                plot.labels.push(Label {
                    x: band_mid(c),
                    y: label_y,
                    text: name.clone(),
                    align: Align::Middle,
                    tone: Tone::Ink3,
                });
            }
        }
    } else {
        let (mut xlo, mut xhi) = (f64::INFINITY, f64::NEG_INFINITY);
        for p in spec.series.iter().flat_map(|s| &s.points) {
            xlo = xlo.min(p[0]);
            xhi = xhi.max(p[0]);
        }
        let xlo = spec.x.min.unwrap_or(xlo);
        let xhi = spec.x.max.unwrap_or(xhi);
        let count = (((x1 - x0) / 90.0) as usize).clamp(2, 8);
        let (a, b, step) = ticks(xlo, xhi.max(xlo + f64::EPSILON), count);
        let (a, b) = (spec.x.min.unwrap_or(a), spec.x.max.unwrap_or(b));
        xs = Scale {
            d0: a,
            d1: b,
            r0: x0,
            r1: x1,
        };
        let mut t = (a / step).ceil() * step;
        let mut n = 0;
        while t <= b + step * 1e-9 && n < 16 {
            plot.labels.push(Label {
                x: xs.at(t),
                y: label_y,
                text: format(t, step, spec.x.unit.as_deref()),
                align: Align::Middle,
                tone: Tone::Ink3,
            });
            if spec.kind == Kind::Scatter && t != a {
                let x = xs.at(t);
                plot.marks.push(Mark::Rule {
                    a: [x, y0],
                    b: [x, y1],
                    tone: Tone::Line,
                });
            }
            t += step;
            n += 1;
        }
    }

    let base = ys.at(0f64.clamp(y_lo, y_hi));
    match spec.kind {
        Kind::Bar => bars(spec, &mut plot, &ys, band, &band_mid, base),
        Kind::Line | Kind::Area => lines(spec, &mut plot, &ys, &xs, &band_mid, base, direct, x1),
        Kind::Scatter => {
            for (i, s) in spec.series.iter().enumerate() {
                for p in &s.points {
                    plot.marks.push(Mark::Dot {
                        at: [xs.at(p[0]), ys.at(p[1])],
                        tone: Tone::Series(i),
                    });
                }
            }
        }
    }
    plot.marks.push(Mark::Rule {
        a: [x0, base],
        b: [x1, base],
        tone: Tone::LineStrong,
    });

    // Titles and legend.
    let mut bottom = label_y + ROW / 2.0;
    if let Some(label) = &spec.x.label {
        bottom += 4.0;
        plot.labels.push(Label {
            x: (x0 + x1) / 2.0,
            y: bottom + ROW / 2.0,
            text: label.clone(),
            align: Align::Middle,
            tone: Tone::Ink2,
        });
        bottom += ROW;
    }
    if let Some(label) = &spec.y.label {
        plot.labels.push(Label {
            x: 0.0,
            y: ROW / 2.0,
            text: label.clone(),
            align: Align::Start,
            tone: Tone::Ink2,
        });
    }
    if legend {
        plot.legend = spec
            .series
            .iter()
            .enumerate()
            .map(|(i, s)| LegendEntry {
                name: s.name.clone(),
                tone: Tone::Series(i),
            })
            .collect();
    }
    plot.height = bottom.ceil();
    plot
}

/// The outline of a bar from `base` to `end` (above or below), its far end rounded.
pub fn bar_path(x: f32, w: f32, base: f32, end: f32, rounded: bool) -> Vec<Seg> {
    let (top, bottom) = (end.min(base), end.max(base));
    let r = if rounded {
        BAR_RADIUS.min(w / 2.0).min(bottom - top)
    } else {
        0.0
    };
    if end <= base {
        vec![
            Seg::Move([x, bottom]),
            Seg::Line([x, top + r]),
            Seg::Quad([x, top], [x + r, top]),
            Seg::Line([x + w - r, top]),
            Seg::Quad([x + w, top], [x + w, top + r]),
            Seg::Line([x + w, bottom]),
            Seg::Close,
        ]
    } else {
        vec![
            Seg::Move([x, top]),
            Seg::Line([x + w, top]),
            Seg::Line([x + w, bottom - r]),
            Seg::Quad([x + w, bottom], [x + w - r, bottom]),
            Seg::Line([x + r, bottom]),
            Seg::Quad([x, bottom], [x, bottom - r]),
            Seg::Close,
        ]
    }
}

fn bars(spec: &Spec, plot: &mut Plot, ys: &Scale, band: f32, band_mid: &dyn Fn(usize) -> f32, base: f32) {
    let k = if spec.stacked { 1 } else { spec.series.len() };
    let group = (band * 0.72).min(BAR_MAX * k as f32 + GAP * (k - 1) as f32);
    let w = ((group - GAP * (k - 1) as f32) / k as f32).max(1.0);
    let lone = spec.series.len() == 1 && spec.x.categories.len() <= 12;
    for c in 0..spec.x.categories.len() {
        let left = band_mid(c) - group / 2.0;
        if spec.stacked {
            let mut sum = 0.0;
            let last = spec
                .series
                .iter()
                .rposition(|s| s.values[c].is_some_and(|v| v > 0.0));
            for (i, s) in spec.series.iter().enumerate() {
                let Some(v) = s.values[c].filter(|v| *v > 0.0) else {
                    continue;
                };
                let from = ys.at(sum) - if sum > 0.0 { GAP } else { 0.0 };
                sum += v;
                let to = ys.at(sum);
                if from - to < 0.5 {
                    continue;
                }
                plot.marks.push(Mark::Fill {
                    path: bar_path(left, w, from, to, Some(i) == last),
                    tone: Tone::Series(i),
                    alpha: 1.0,
                });
            }
        } else {
            for (i, s) in spec.series.iter().enumerate() {
                let Some(v) = s.values[c] else { continue };
                let x = left + i as f32 * (w + GAP);
                let end = ys.at(v);
                plot.marks.push(Mark::Fill {
                    path: bar_path(x, w, base, end, true),
                    tone: Tone::Series(i),
                    alpha: 1.0,
                });
                if lone {
                    let above = end <= base;
                    plot.labels.push(Label {
                        x: x + w / 2.0,
                        y: if above {
                            end - ROW / 2.0 - 2.0
                        } else {
                            end + ROW / 2.0 + 2.0
                        },
                        text: format(v, nice_step(v), spec.y.unit.as_deref()),
                        align: Align::Middle,
                        tone: Tone::Ink2,
                    });
                }
            }
        }
    }
}

/// A step that prints `v` with the precision it was given, up to two decimals.
fn nice_step(v: f64) -> f64 {
    if v.fract() == 0.0 {
        1.0
    } else if (v * 10.0).fract().abs() < 1e-9 {
        0.1
    } else {
        0.01
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "the plot, its scales and bounds, which `layout` works out once for every mark kind"
)]
fn lines(
    spec: &Spec,
    plot: &mut Plot,
    ys: &Scale,
    xs: &Scale,
    band_mid: &dyn Fn(usize) -> f32,
    base: f32,
    direct: bool,
    x1: f32,
) {
    let categorical = spec.categorical();
    // Each series as runs of points, split at gaps; with the stack below it for stacked areas.
    let mut floor: Vec<f64> = vec![0.0; spec.x.categories.len()];
    let mut ends: Vec<(f32, usize)> = Vec::new();
    for (i, s) in spec.series.iter().enumerate() {
        let mut runs: Vec<Vec<([f32; 2], f32)>> = vec![Vec::new()];
        if categorical {
            for (c, v) in s.values.iter().enumerate() {
                match v {
                    Some(v) => {
                        let (top, under) = if spec.stacked {
                            (floor[c] + v, floor[c])
                        } else {
                            (*v, 0.0)
                        };
                        if spec.stacked {
                            floor[c] = top;
                        }
                        runs.last_mut()
                            .unwrap()
                            .push(([band_mid(c), ys.at(top)], ys.at(under)));
                    }
                    None => runs.push(Vec::new()),
                }
            }
        } else {
            let mut pts = s.points.clone();
            pts.sort_by(|a, b| a[0].total_cmp(&b[0]));
            for p in pts {
                runs[0].push(([xs.at(p[0]), ys.at(p[1])], base));
            }
        }
        for run in runs.iter().filter(|r| !r.is_empty()) {
            if spec.kind == Kind::Area {
                let mut path: Vec<Seg> = Vec::new();
                for (j, (p, _)) in run.iter().enumerate() {
                    path.push(if j == 0 { Seg::Move(*p) } else { Seg::Line(*p) });
                }
                for (p, under) in run.iter().rev() {
                    path.push(Seg::Line([p[0], *under]));
                }
                path.push(Seg::Close);
                let alpha = if spec.stacked { 0.85 } else { AREA_ALPHA };
                plot.marks.push(Mark::Fill {
                    path,
                    tone: Tone::Series(i),
                    alpha,
                });
            }
            if run.len() == 1 {
                plot.marks.push(Mark::Dot {
                    at: run[0].0,
                    tone: Tone::Series(i),
                });
            } else {
                plot.marks.push(Mark::Stroke {
                    points: run.iter().map(|(p, _)| *p).collect(),
                    tone: Tone::Series(i),
                });
            }
        }
        if let Some((p, _)) = runs.iter().rev().find_map(|r| r.last()) {
            ends.push((p[1], i));
        }
    }
    if direct {
        // Names at the line ends, nudged apart so they never overlap.
        ends.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut last = f32::NEG_INFINITY;
        for (y, i) in ends {
            let y = y.max(last + ROW);
            last = y;
            plot.labels.push(Label {
                x: x1 + 8.0,
                y,
                text: spec.series[i].name.clone(),
                align: Align::Start,
                tone: Tone::Ink2,
            });
        }
    }
}
