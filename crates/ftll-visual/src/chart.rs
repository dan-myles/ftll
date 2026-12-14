//! A chart spec as a document: `ftll-chart`'s layout, its marks as SVG in the theme's colours and
//! its labels as positioned HTML text, set in Space Grotesk like the rest of FTLL (and selectable in the
//! browser; an inline SVG's own text is set in Space Grotesk too, see [`crate::svgtext`]). For the PNG a user saves and the
//! page the browser opens; the app draws the same layout natively.

use ftll_chart::layout::{Align, FONT, Tone};
use ftll_chart::svg::{Colours, escape, legend_positions, marks};
use ftll_chart::{Plot, Spec, layout};

use crate::page::{SHEET, Theme};

/// The body's padding each side, from the stylesheet (`--space-5`).
pub const PADDING: u32 = 20;
/// The box a label is laid in, so it can end or centre on its point.
const LABEL_BOX: f32 = 200.0;

struct Palette {
    series: Vec<String>,
    other: String,
    line: String,
    line_strong: String,
    ink2: String,
    ink3: String,
    ground: String,
}

impl Palette {
    fn of(theme: Theme) -> Self {
        let v = |n: &str| theme.var(n).unwrap_or("#888888").to_owned();
        Self {
            series: (1..=ftll_chart::spec::MAX_SERIES)
                .map(|i| v(&format!("series-{i}")))
                .collect(),
            other: v("series-other"),
            line: v("line"),
            line_strong: v("line-strong"),
            ink2: v("ink2"),
            ink3: v("ink3"),
            ground: v("ground"),
        }
    }

    fn colours(&self) -> Colours<'_> {
        Colours {
            series: &self.series,
            other: &self.other,
            line: &self.line,
            line_strong: &self.line_strong,
            ink2: &self.ink2,
            ink3: &self.ink3,
            ground: &self.ground,
            font: "Space Grotesk, sans-serif",
        }
    }

    fn tone(&self, tone: Tone) -> &str {
        match tone {
            Tone::Series(i) => self.series.get(i).unwrap_or(&self.other),
            Tone::Line => &self.line,
            Tone::LineStrong => &self.line_strong,
            Tone::Ink2 => &self.ink2,
            Tone::Ink3 => &self.ink3,
            Tone::Ground => &self.ground,
        }
    }
}

fn text_at(out: &mut String, x: f32, y: f32, align: Align, colour: &str, text: &str) {
    let (left, align) = match align {
        Align::Start => (x, "left"),
        Align::Middle => (x - LABEL_BOX / 2.0, "center"),
        Align::End => (x - LABEL_BOX, "right"),
    };
    let line = FONT + 4.0;
    out.push_str(&format!(
        "<div style=\"position:absolute;left:{left:.2}px;top:{:.2}px;width:{LABEL_BOX}px;height:{line}px;\
line-height:{line}px;text-align:{align};color:{colour};white-space:nowrap;\">{}</div>",
        y - line / 2.0,
        escape(text)
    ));
}

/// `plot` as HTML: the marks' SVG with the labels and the legend laid over it.
pub fn chart_html(plot: &Plot, theme: Theme) -> String {
    let palette = Palette::of(theme);
    let mut out = format!(
        "<div class=\"ftll-chart\" style=\"position:relative;width:{}px;height:{}px;\
font-size:{FONT}px;font-variant-numeric:tabular-nums;\">{}",
        plot.width,
        plot.height,
        marks(plot, &palette.colours())
    );
    for label in &plot.labels {
        text_at(
            &mut out,
            label.x,
            label.y,
            label.align,
            palette.tone(label.tone),
            &label.text,
        );
    }
    for (entry, x) in plot.legend.iter().zip(legend_positions(&plot.legend, plot.width)) {
        let y = plot.legend_y;
        out.push_str(&format!(
            "<div style=\"position:absolute;left:{x:.2}px;top:{:.2}px;width:10px;height:10px;\
background:{};\"></div>",
            y - 5.0,
            palette.tone(entry.tone)
        ));
        text_at(&mut out, x + 16.0, y, Align::Start, &palette.ink2, &entry.name);
    }
    out.push_str("</div>");
    out
}

/// The document Blitz renders for a chart `width` points wide.
pub fn chart_document(spec: &Spec, theme: Theme, width: u32) -> String {
    let inner = width.saturating_sub(2 * PADDING).max(120);
    format!(
        "<!doctype html><html><head><style>{}</style><style>{SHEET}</style></head><body>{}</body></html>",
        theme.tokens(),
        chart_html(&layout(spec, inner as f32), theme)
    )
}
