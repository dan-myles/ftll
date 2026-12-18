//! `visual` (the model sees `ftll_visual`): a chart or an HTML visual, posted into the calling
//! thread's transcript. The call is the transcript item; its arguments are the
//! [`ftll_protocol::visual::Source`]. The commander checks and renders it
//! (`ftll-commander/src/visual`).

use ftll_protocol::visual::{MAX_HTML, MAX_TITLE, Source};
use serde_json::{Value, json};

use crate::ToolResult;
use crate::registry::ToolSpec;

pub const NAME: &str = "visual";

/// The guide the model reads: the actions, the vocabulary and the rules. `docs/VISUALS.md` says
/// the same at more length.
pub const GUIDE: &str = include_str!("visual.md");

pub const SPEC: ToolSpec = ToolSpec {
    name: NAME,
    description: GUIDE,
    schema,
};

fn schema() -> Value {
    json!({
        "type": "object",
        "required": ["action", "title"],
        "properties": {
            "action": { "type": "string", "enum": ["chart", "html"] },
            "title": { "type": "string", "maxLength": MAX_TITLE, "description": "A short title in sentence case." },
            "spec": { "type": "object", "description": "`chart`: the chart as data (see the tool's description)." },
            "html": { "type": "string", "maxLength": MAX_HTML, "description": "`html`: the body's HTML, inline SVG allowed." },
            "height": { "type": "integer", "description": "`html`: about how tall it renders, in points (optional)." }
        }
    })
}

pub const USAGE: &str = "Call it with `action` \"chart\", `title` and `spec`, or `action` \"html\", `title` \
and `html`.";

/// The call's source, checked for everything but rendering: a title, the HTML's size, and a
/// chart spec FTLL can draw.
pub fn parse(arguments: &Value) -> Result<Source, ToolResult> {
    let source: Source = crate::tools::parse(arguments, USAGE)?;
    let title = source.title().trim();
    if title.is_empty() {
        return Err(ToolResult::error("`title` is empty."));
    }
    if title.chars().count() > MAX_TITLE {
        return Err(ToolResult::error(format!(
            "`title` is longer than {MAX_TITLE} characters."
        )));
    }
    match &source {
        Source::Html { html, .. } => {
            if html.trim().is_empty() {
                return Err(ToolResult::error("`html` is empty."));
            }
            if html.len() > MAX_HTML {
                return Err(ToolResult::error(format!(
                    "`html` is {} bytes; the most is {MAX_HTML}. Show less, or split it into two visuals.",
                    html.len()
                )));
            }
        }
        Source::Chart { spec, .. } => {
            chart(spec)?;
        }
    }
    Ok(source)
}

/// `spec` as a chart FTLL can draw, or what to change.
pub fn chart(spec: &Value) -> Result<ftll_chart::Spec, ToolResult> {
    let spec: ftll_chart::Spec = serde_json::from_value(spec.clone())
        .map_err(|e| ToolResult::error(format!("`spec` doesn't fit a chart: {e}. {USAGE}")))?;
    spec.check()
        .map_err(|e| ToolResult::error(format!("The chart can't be drawn: {e}")))?;
    Ok(spec)
}
