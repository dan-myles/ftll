//! Text in an inline SVG, drawn in FTLL's faces. Blitz hands each inline `<svg>` to usvg with a
//! font database of the machine's own fonts that it keeps to itself, so an agent's labels would
//! come out in whatever the machine has. So before Blitz sees a document, each inline SVG with
//! text goes through usvg here, with Space Grotesk and JetBrains Mono only, and comes back with its text laid
//! out as paths.
//!
//! The SVG keeps its own root element, and so how the page sizes it; only what's inside is
//! usvg's. `currentColor` still resolves against the page: the root's colour goes in as a marker
//! colour and comes back out as `currentColor`. An SVG usvg can't read is left as it was.
//!
//! Only the PNG path does this. The page a browser opens keeps live text, in Space Grotesk through
//! `@font-face`.

use std::sync::{Arc, LazyLock};

use usvg::fontdb;

use crate::page::{MONO, SANS};

/// Stands in for the page's `currentColor` on the way through usvg.
const MARKER: &str = "#fe01fd";

/// FTLL's two faces, and every generic family mapped to them.
static FONTS: LazyLock<Arc<fontdb::Database>> = LazyLock::new(|| {
    let mut db = fontdb::Database::new();
    db.load_font_data(SANS.to_vec());
    db.load_font_data(MONO.to_vec());
    db.set_sans_serif_family("Space Grotesk");
    db.set_serif_family("Space Grotesk");
    db.set_cursive_family("Space Grotesk");
    db.set_fantasy_family("Space Grotesk");
    db.set_monospace_family("JetBrains Mono");
    Arc::new(db)
});

/// `document` with the text of each inline SVG in its body laid out as paths in FTLL's faces.
pub fn in_ftll_faces(document: &str) -> String {
    // Only the body: a stylesheet's text is raw and may say anything.
    let start = document.find("<body").unwrap_or(0);
    if !document[start..].contains("<text") {
        return document.to_owned();
    }
    let mut out = String::with_capacity(document.len());
    out.push_str(&document[..start]);
    let mut rest = &document[start..];
    while let Some(at) = rest.find("<svg") {
        out.push_str(&rest[..at]);
        let Some(len) = svg_len(&rest[at..]) else {
            break;
        };
        let svg = &rest[at..at + len];
        match svg.contains("<text").then(|| flattened(svg)).flatten() {
            Some(flat) => out.push_str(&flat),
            None => out.push_str(svg),
        }
        rest = &rest[at + len..];
    }
    out.push_str(rest);
    out
}

/// How long the `<svg>` element `text` starts with is, nested ones and all.
fn svg_len(text: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut at = 0;
    loop {
        let open = text[at..].find("<svg").map(|i| at + i);
        let close = text[at..].find("</svg>").map(|i| at + i);
        match (open, close) {
            (Some(open), Some(close)) if open < close => {
                depth += 1;
                at = open + 4;
            }
            (_, Some(close)) => {
                depth = depth.checked_sub(1)?;
                at = close + "</svg>".len();
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => return None,
        }
    }
}

/// The attributes of an element's start tag as FTLL's sanitizer and charts write them:
/// ` name="value"`, values escaped.
fn attrs(tag: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let mut rest = tag;
    while let Some(eq) = rest.find("=\"") {
        let name = rest[..eq].rsplit(char::is_whitespace).next().unwrap_or_default();
        let after = &rest[eq + 2..];
        let Some(end) = after.find('"') else { break };
        out.push((name, &after[..end]));
        rest = &after[end + 1..];
    }
    out
}

/// One `<svg>…</svg>` with its text as paths, or `None` when usvg can't read it.
fn flattened(svg: &str) -> Option<String> {
    let open_end = svg.find('>')?;
    let tag = &svg[4..open_end];
    let inner = &svg[open_end + 1..svg.len() - "</svg>".len()];
    let attrs = attrs(tag);
    let has = |name: &str| attrs.iter().any(|(n, _)| *n == name);

    // What usvg reads: the SVG as an XML document of its own, with its root colour marked.
    let mut source = String::from("<svg");
    for (name, value) in &attrs {
        source.push_str(&format!(" {name}=\"{value}\""));
    }
    if !has("xmlns") {
        source.push_str(" xmlns=\"http://www.w3.org/2000/svg\"");
    }
    if !has("xmlns:xlink") && svg.contains("xlink:") {
        source.push_str(" xmlns:xlink=\"http://www.w3.org/1999/xlink\"");
    }
    if !has("color") {
        source.push_str(&format!(" color=\"{MARKER}\""));
    }
    source.push('>');
    source.push_str(inner);
    source.push_str("</svg>");
    let options = usvg::Options {
        fontdb: FONTS.clone(),
        font_family: "Space Grotesk".into(),
        ..Default::default()
    };
    let tree = usvg::Tree::from_str(&source, &options).ok()?;
    let written = tree.to_string(&usvg::WriteOptions::default());
    let body_start = written.find('>')? + 1;
    let body_end = written.rfind("</svg>")?;
    let body = written[body_start..body_end].replace(MARKER, "currentColor");

    // The page sizes the SVG by its own root. usvg's content is in its size's units, with the
    // viewBox's offset and scale already applied, so a viewBox becomes that size.
    let mut out = String::from("<svg");
    for (name, value) in &attrs {
        if *name != "viewBox" {
            out.push_str(&format!(" {name}=\"{value}\""));
        }
    }
    if has("viewBox") {
        let size = tree.size();
        out.push_str(&format!(" viewBox=\"0 0 {} {}\"", size.width(), size.height()));
    }
    out.push('>');
    out.push_str(&body);
    out.push_str("</svg>");
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_text_becomes_paths_in_the_bundled_fonts_and_keeps_the_page_colour() {
        // Both faces answer to the names the database maps the generic families to.
        let families: Vec<String> = FONTS
            .faces()
            .flat_map(|face| face.families.iter().map(|(name, _)| name.clone()))
            .collect();
        assert!(families.contains(&"Space Grotesk".to_owned()), "{families:?}");
        assert!(families.contains(&"JetBrains Mono".to_owned()), "{families:?}");

        let document = r##"<html><head><style>p:before { content: "<svg><text>" }</style></head><body><p>a</p><svg width="100%" viewBox="10 20 400 200" fill="currentColor"><rect width="5" height="5" fill="#123456"/><svg><text x="1" y="9">inner</text></svg><text x="30" y="60" font-family="ui-monospace">Label</text></svg><svg width="10"><rect width="1" height="1"/></svg></body></html>"##;
        let out = in_ftll_faces(document);
        assert!(out.starts_with(r#"<html><head><style>p:before { content: "<svg><text>" }</style>"#));
        assert!(!out[out.find("<body").unwrap()..].contains("<text"), "{out}");
        assert!(
            out.contains(r#"<svg width="100%" fill="currentColor" viewBox="0 0 400 200">"#),
            "{out}"
        );
        assert!(out.contains(r##"fill="#123456""##), "{out}");
        assert!(
            out.contains(r#"fill="currentColor""#) && !out.contains(MARKER),
            "{out}"
        );
        assert!(
            out.ends_with(r#"<svg width="10"><rect width="1" height="1"/></svg></body></html>"#),
            "{out}"
        );
        // An SVG usvg can't read is left as it was.
        let broken = "<body><svg><text>a</svg></body>";
        assert_eq!(in_ftll_faces(broken), broken);
    }
}
