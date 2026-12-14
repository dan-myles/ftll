//! An agent's HTML made safe to render and to open in a browser. It is parsed as a browser
//! would (html5ever, through Blitz's DOM), and written back out without:
//!
//! - scripts and anything that loads or embeds another document: `script`, `noscript`, `iframe`,
//!   `frame`, `frameset`, `object`, `embed`, `applet`, `link`, `meta`, `base`, `template`,
//!   `portal`;
//! - event handler attributes (`on*`);
//! - any URL that isn't a fragment (`#id`) or an inline image (`data:image/…`), in attributes
//!   and in CSS (`url(…)`, `@import`). Remote images and fonts never load.
//!
//! The page the browser opens carries a Content-Security-Policy that forbids the same, so a
//! mistake here still runs nothing ([`crate::page`]).

use blitz_dom::{BaseDocument, DocumentConfig, Node, NodeData};
use blitz_html::HtmlDocument;

/// The most elements a visual may have.
pub const MAX_ELEMENTS: usize = 20_000;

const DROPPED: &[&str] = &[
    "script", "noscript", "iframe", "frame", "frameset", "object", "embed", "applet", "link", "meta", "base",
    "template", "portal", "title",
];

/// Attributes that hold a URL.
const URL_ATTRS: &[&str] = &[
    "href",
    "src",
    "srcset",
    "action",
    "formaction",
    "poster",
    "background",
    "data",
    "cite",
    "ping",
    "lowsrc",
    "dynsrc",
    "longdesc",
    "manifest",
    "codebase",
    "archive",
    "usemap",
];

const VOID: &[&str] = &[
    "area", "br", "col", "embed", "hr", "img", "input", "param", "source", "track", "wbr",
];

/// What the agent's HTML comes to once clean: what goes in `<head>` (its styles) and in
/// `<body>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clean {
    pub head: String,
    pub body: String,
    /// What was taken out, for a test or a note: such as "script", "onclick", "url".
    pub removed: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    TooLarge(usize),
    TooManyElements(usize),
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::TooLarge(n) => write!(f, "the HTML is {n} bytes; the most is {}", crate::MAX_HTML),
            Refused::TooManyElements(n) => {
                write!(f, "the HTML has {n} elements; the most is {MAX_ELEMENTS}")
            }
        }
    }
}

/// `url` is safe to keep: a fragment, or an inline raster or SVG image.
fn safe_url(url: &str) -> bool {
    let u = url.trim().to_ascii_lowercase();
    u.starts_with('#') || u.starts_with("data:image/")
}

/// `css` with every `url(…)` that isn't [`safe_url`] emptied and every `@import` removed. Also
/// drops `expression(` and `behavior:`, old IE script hooks, for the browser's sake.
pub fn clean_css(css: &str, removed: &mut Vec<String>) -> String {
    let mut out = String::with_capacity(css.len());
    let lower = css.to_ascii_lowercase();
    let mut i = 0;
    while i < css.len() {
        let rest = &lower[i..];
        if rest.starts_with("@import") {
            // Up to the end of the rule.
            let end = rest.find(';').map_or(css.len(), |e| i + e + 1);
            removed.push("@import".into());
            i = end;
            continue;
        }
        if rest.starts_with("url(") {
            let close = rest.find(')').map_or(css.len(), |e| i + e + 1);
            let inner = css[i + 4..close.saturating_sub(1).max(i + 4)]
                .trim()
                .trim_matches(|c| c == '"' || c == '\'');
            if safe_url(inner) {
                out.push_str(&css[i..close]);
            } else {
                removed.push("url".into());
                out.push_str("none");
            }
            i = close;
            continue;
        }
        if rest.starts_with("expression(")
            || rest.starts_with("behavior:")
            || rest.starts_with("-moz-binding")
        {
            removed.push("css-script".into());
            out.push_str("x-");
            i += 1;
            continue;
        }
        let c = css[i..].chars().next().expect("in bounds");
        out.push(c);
        i += c.len_utf8();
    }
    out
}

fn escape_text(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
}

fn escape_attr(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            c => out.push(c),
        }
    }
}

struct Writer<'a> {
    doc: &'a BaseDocument,
    removed: Vec<String>,
    elements: usize,
}

impl Writer<'_> {
    fn children(&mut self, node: &Node, out: &mut String) {
        for id in &node.children {
            if let Some(child) = self.doc.get_node(*id) {
                self.node(child, out);
            }
        }
    }

    fn node(&mut self, node: &Node, out: &mut String) {
        match &node.data {
            NodeData::Text(text) => escape_text(&text.content, out),
            NodeData::Element(element) | NodeData::AnonymousBlock(element) => {
                self.elements += 1;
                let name = (*element.name.local).to_ascii_lowercase();
                if DROPPED.contains(&name.as_str()) {
                    self.removed.push(name);
                    return;
                }
                let tag: &str = &element.name.local;
                out.push('<');
                out.push_str(tag);
                for attr in element.attrs.iter() {
                    let local: &str = &attr.name.local;
                    let lower = local.to_ascii_lowercase();
                    if lower.starts_with("on") {
                        self.removed.push(lower);
                        continue;
                    }
                    let value = if lower == "style" {
                        clean_css(&attr.value, &mut self.removed)
                    } else if URL_ATTRS.contains(&lower.as_str()) && !safe_url(&attr.value) {
                        self.removed.push("url".into());
                        continue;
                    } else {
                        attr.value.clone()
                    };
                    out.push(' ');
                    if let Some(prefix) = &attr.name.prefix {
                        out.push_str(prefix);
                        out.push(':');
                    } else if &*attr.name.ns == "http://www.w3.org/1999/xlink" {
                        out.push_str("xlink:");
                    }
                    out.push_str(local);
                    out.push_str("=\"");
                    escape_attr(&value, out);
                    out.push('"');
                }
                if name == "svg" {
                    // usvg draws an inline SVG as its own document: unfilled text and shapes
                    // would be black on a dark ground, so they take the text colour, and labels
                    // FTLL's face, unless the agent says otherwise.
                    let has = |n: &str| element.attrs.iter().any(|a| &*a.name.local == n);
                    if !has("fill") {
                        out.push_str(" fill=\"currentColor\"");
                    }
                    if !has("font-family") {
                        out.push_str(" font-family=\"Space Grotesk, sans-serif\"");
                    }
                }
                out.push('>');
                if VOID.contains(&name.as_str()) {
                    return;
                }
                if name == "style" {
                    let mut css = String::new();
                    for id in &node.children {
                        if let Some(NodeData::Text(text)) = self.doc.get_node(*id).map(|n| &n.data) {
                            css.push_str(&text.content);
                        }
                    }
                    let css = clean_css(&css, &mut self.removed);
                    // Raw text: only its own end tag can close it.
                    out.push_str(&css.replace("</", "<\\/"));
                } else {
                    self.children(node, out);
                }
                out.push_str("</");
                out.push_str(tag);
                out.push('>');
            }
            NodeData::Document(_) => self.children(node, out),
            _ => {}
        }
    }
}

/// `html` clean, or why it can't be shown.
pub fn sanitize(html: &str) -> Result<Clean, Refused> {
    if html.len() > crate::MAX_HTML {
        return Err(Refused::TooLarge(html.len()));
    }
    let doc = HtmlDocument::from_html(html, DocumentConfig::default());
    let base: &BaseDocument = &doc;
    let mut writer = Writer {
        doc: base,
        removed: Vec::new(),
        elements: 0,
    };
    let (mut head, mut body) = (String::new(), String::new());
    let root = base.root_element();
    for id in &root.children {
        let Some(part) = base.get_node(*id) else { continue };
        let target = match part.element_data().map(|e| &*e.name.local) {
            Some("head") => &mut head,
            Some("body") => &mut body,
            _ => &mut body,
        };
        // The head and body themselves are ours; their contents are the agent's.
        if part.element_data().is_some() {
            writer.children(part, target);
        } else {
            writer.node(part, target);
        }
    }
    if writer.elements > MAX_ELEMENTS {
        return Err(Refused::TooManyElements(writer.elements));
    }
    writer.removed.sort();
    writer.removed.dedup();
    Ok(Clean {
        head,
        body,
        removed: writer.removed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_handlers_and_remote_urls_never_survive() {
        let html = r##"<style>@import url(https://e.com/x.css); p { background: url('https://e.com/a.png') }
.ok { background: url(data:image/png;base64,AAAA) }</style>
<h1 onclick="x()" ONMOUSEOVER="y()">Title</h1><script>alert(1)</script><noscript>n</noscript>
<iframe src="https://e.com"></iframe><a href="https://e.com" target="_blank">link</a><a href="#top">top</a>
<img src="https://e.com/t.png" srcset="https://e.com/2x.png 2x"><img src="data:image/png;base64,AAAA">
<p style="color: red; background-image: url(https://e.com/b.png)">kept</p><object data="x.swf"></object>
<svg width="10" height="10"><a xlink:href="javascript:alert(1)"><rect width="5" height="5"/></a><text>t</text></svg>
<math><mi>x</mi></math><form action="https://e.com"><input formaction="https://e.com"></form>"##;
        let clean = sanitize(html).unwrap();
        let all = format!("{}{}", clean.head, clean.body);
        for gone in [
            "<script",
            "alert",
            "onclick",
            "onmouseover",
            "e.com",
            "<iframe",
            "<noscript",
            "<object",
            "@import",
            "javascript:",
        ] {
            assert!(!all.to_ascii_lowercase().contains(gone), "{gone} survived: {all}");
        }
        for kept in [
            "Title",
            "kept",
            "color: red",
            "href=\"#top\"",
            "data:image/png;base64,AAAA",
            "<svg",
            "<rect",
            "fill=\"currentColor\"",
        ] {
            assert!(all.contains(kept), "{kept} was lost: {all}");
        }
        assert!(clean.head.contains("p { background: none }"), "{}", clean.head);
        assert!(clean.removed.contains(&"script".to_owned()) && clean.removed.contains(&"url".to_owned()));
        // Raw text can't close its own style element early.
        let sneaky = sanitize("<style>p::after { content: '</style><script>x()</script>' }</style>").unwrap();
        assert!(
            !sneaky.body.contains("<script") && !sneaky.head.contains("<script"),
            "{sneaky:?}"
        );
        // Bounds.
        assert_eq!(
            sanitize(&"x".repeat(crate::MAX_HTML + 1)),
            Err(Refused::TooLarge(crate::MAX_HTML + 1))
        );
        assert!(matches!(
            sanitize(&"<p>".repeat(MAX_ELEMENTS + 1)),
            Err(Refused::TooManyElements(_))
        ));
    }
}
