//! Agents' visuals (V1): an agent posts one with the `ftll_visual` tool, and the call itself is
//! the transcript item that shows it (a [`crate::TurnItemBody::Tool`] named [`TOOL`], its input
//! the [`Source`]). Charts the app draws natively; HTML the commander renders to a PNG with
//! Blitz, once per theme and width, cached by content hash, and the app fetches it as a blob.
//!
//! Wire names are dotted under `visual.`.

use serde::{Deserialize, Serialize};

use crate::lane::BlobId;

/// The tool call's name as the transcript shows it: the `ftll` server's `visual` tool.
pub const TOOL: &str = "ftll_visual";
/// The most bytes of HTML in one visual. The whole call fits in
/// [`crate::tool::MAX_ARGUMENTS`].
pub const MAX_HTML: usize = 60 * 1024;
/// The most characters in a visual's title.
pub const MAX_TITLE: usize = 120;
/// The widths, in points, a client may ask a visual rendered at.
pub const WIDTH: (u32, u32) = (240, 1600);
/// The tallest a rendered visual gets, in points; the rest is cut, saying so.
pub const MAX_HEIGHT: u32 = 4000;

/// What an agent posted: the `ftll_visual` call's arguments.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Source {
    /// HTML (and inline SVG) on FTLL's stylesheet. No scripts, no remote assets.
    Html {
        title: String,
        html: String,
        /// About how tall it renders, in points: the placeholder's height until it has.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        height: Option<u32>,
    },
    /// A chart as data (`ftll_chart::Spec`), drawn by FTLL.
    Chart { title: String, spec: serde_json::Value },
}

impl Source {
    pub fn title(&self) -> &str {
        match self {
            Source::Html { title, .. } | Source::Chart { title, .. } => title,
        }
    }

    /// The source a transcript's tool item carries, when it is a visual.
    pub fn of_tool(name: &str, input: &serde_json::Value) -> Option<Source> {
        (name == TOOL)
            .then(|| serde_json::from_value(input.clone()).ok())
            .flatten()
    }
}

/// Visual commands a client sends its commander. Neither changes anything.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// `source` as a PNG `width` points wide at 2x, in the dark or light theme. Replies
    /// [`Reply::Rendered`]; fails with `BadRequest` and the reason when it can't render.
    #[serde(rename = "visual.render")]
    Render {
        source: Source,
        dark: bool,
        width: u32,
        /// Discard a remembered failure for this render. A success or a running render is shared.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        retry: bool,
    },
    /// A short-lived, read-only link to `source` as a page in the dark or light theme, for the
    /// system browser. Replies [`Reply::Link`].
    #[serde(rename = "visual.open")]
    Open { source: Source, dark: bool },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    /// The PNG, as a blob: `width` by `height` device pixels at `scale` per point.
    #[serde(rename = "visual.rendered")]
    Rendered {
        blob: BlobId,
        width: u32,
        height: u32,
        scale: f32,
        /// The page was taller than [`MAX_HEIGHT`] and was cut.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        cut: bool,
    },
    #[serde(rename = "visual.link")]
    Link {
        url: String,
        /// When the link stops working, in Unix milliseconds.
        expires: crate::Millis,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tool_item_names_its_source() {
        let input = serde_json::json!({ "action": "html", "title": "T", "html": "<p>hi</p>" });
        assert_eq!(
            Source::of_tool(TOOL, &input),
            Some(Source::Html {
                title: "T".into(),
                html: "<p>hi</p>".into(),
                height: None
            })
        );
        assert_eq!(Source::of_tool("ftll_thread", &input), None);
        let render = crate::Command::Visual(Command::Render {
            source: Source::Chart {
                title: "c".into(),
                spec: serde_json::json!({}),
            },
            dark: true,
            width: 640,
            retry: false,
        });
        let wire = serde_json::to_value(&render).unwrap();
        assert_eq!(wire["command"], "visual.render");
        assert!(wire.get("retry").is_none());
        assert_eq!(wire["source"]["action"], "chart");
        assert_eq!(serde_json::from_value::<crate::Command>(wire).unwrap(), render);
    }
}
