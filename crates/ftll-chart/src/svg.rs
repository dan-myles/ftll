//! A [`Plot`] as an SVG document, for the commander: a PNG to save, and the page the browser
//! opens. Colours come from the caller, by role, so the SVG matches the theme it renders for.

use std::fmt::Write;

use crate::layout::{Align, FONT, LegendEntry, Mark, Plot, Seg, Tone};

/// What each [`Tone`] is, as CSS colours.
pub struct Colours<'a> {
    pub series: &'a [String],
    pub other: &'a str,
    pub line: &'a str,
    pub line_strong: &'a str,
    pub ink2: &'a str,
    pub ink3: &'a str,
    pub ground: &'a str,
    /// The `font-family` labels use.
    pub font: &'a str,
}

impl Colours<'_> {
    fn of(&self, tone: Tone) -> &str {
        match tone {
            Tone::Series(i) => self.series.get(i).map_or(self.other, String::as_str),
            Tone::Line => self.line,
            Tone::LineStrong => self.line_strong,
            Tone::Ink2 => self.ink2,
            Tone::Ink3 => self.ink3,
            Tone::Ground => self.ground,
        }
    }
}

/// `text` safe inside an XML text node or attribute.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn path_data(path: &[Seg]) -> String {
    let mut d = String::new();
    for seg in path {
        let _ = match seg {
            Seg::Move([x, y]) => write!(d, "M{x:.2} {y:.2}"),
            Seg::Line([x, y]) => write!(d, "L{x:.2} {y:.2}"),
            Seg::Quad([cx, cy], [x, y]) => write!(d, "Q{cx:.2} {cy:.2} {x:.2} {y:.2}"),
            Seg::Close => write!(d, "Z"),
        };
    }
    d
}

/// The legend as the drawer lays it: a 10 pt key, 6 pt, the name, 16 pt to the next.
pub fn legend_positions(legend: &[LegendEntry], width: f32) -> Vec<f32> {
    let widths: Vec<f32> = legend
        .iter()
        .map(|e| 16.0 + crate::layout::text_width(&e.name))
        .collect();
    let total: f32 = widths.iter().sum::<f32>() + 16.0 * widths.len().saturating_sub(1) as f32;
    let mut x = (width - total).max(0.0);
    widths
        .iter()
        .map(|w| {
            let at = x;
            x += w + 16.0;
            at
        })
        .collect()
}

/// `plot` as a standalone `<svg>` element, its labels and legend as SVG text.
pub fn svg(plot: &Plot, c: &Colours) -> String {
    svg_with(plot, c, true)
}

/// `plot`'s marks alone as an `<svg>` element, for a page that lays the labels out as text of
/// its own (so they are set in the page's face, not the SVG renderer's).
pub fn marks(plot: &Plot, c: &Colours) -> String {
    svg_with(plot, c, false)
}

fn svg_with(plot: &Plot, c: &Colours, labels: bool) -> String {
    let mut s = String::new();
    let _ = write!(
        s,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}" font-family="{font}" font-size="{FONT}">"#,
        w = plot.width,
        h = plot.height,
        font = escape(c.font),
    );
    for mark in &plot.marks {
        let _ = match mark {
            Mark::Fill { path, tone, alpha } => write!(
                s,
                r#"<path d="{}" fill="{}" fill-opacity="{alpha:.3}"/>"#,
                path_data(path),
                c.of(*tone)
            ),
            Mark::Stroke { points, tone } => {
                let pts: Vec<String> = points.iter().map(|[x, y]| format!("{x:.2},{y:.2}")).collect();
                write!(
                    s,
                    r#"<polyline points="{}" fill="none" stroke="{}" stroke-width="{}" stroke-linejoin="round" stroke-linecap="round"/>"#,
                    pts.join(" "),
                    c.of(*tone),
                    crate::layout::STROKE
                )
            }
            Mark::Rule { a, b, tone } => write!(
                s,
                r#"<line x1="{:.2}" y1="{:.2}" x2="{:.2}" y2="{:.2}" stroke="{}" stroke-width="1"/>"#,
                a[0],
                a[1] + 0.5,
                b[0],
                b[1] + 0.5,
                c.of(*tone)
            ),
            Mark::Dot { at, tone } => write!(
                s,
                r#"<circle cx="{:.2}" cy="{:.2}" r="{}" fill="{}" stroke="{}" stroke-width="{}"/>"#,
                at[0],
                at[1],
                crate::layout::DOT,
                c.of(*tone),
                c.ground,
                crate::layout::RING
            ),
        };
    }
    if !labels {
        s.push_str("</svg>");
        return s;
    }
    for label in &plot.labels {
        let anchor = match label.align {
            Align::Start => "start",
            Align::Middle => "middle",
            Align::End => "end",
        };
        let _ = write!(
            s,
            r#"<text x="{:.2}" y="{:.2}" text-anchor="{anchor}" fill="{}">{}</text>"#,
            label.x,
            label.y + FONT * 0.35,
            c.of(label.tone),
            escape(&label.text)
        );
    }
    for (entry, x) in plot.legend.iter().zip(legend_positions(&plot.legend, plot.width)) {
        let y = plot.legend_y;
        let _ = write!(
            s,
            r#"<rect x="{x:.2}" y="{:.2}" width="10" height="10" fill="{}"/><text x="{:.2}" y="{:.2}" fill="{}">{}</text>"#,
            y - 5.0,
            c.of(entry.tone),
            x + 16.0,
            y + FONT * 0.35,
            c.ink2,
            escape(&entry.name)
        );
    }
    s.push_str("</svg>");
    s
}
