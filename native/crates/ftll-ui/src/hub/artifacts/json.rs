//! A JSON artifact as a folded tree: objects and arrays open to their first two levels, each one
//! toggled by a press. Parsed once per version; the rows a frame draws are the open ones, capped
//! at [`MAX_ROWS`], so a large document costs what shows.

use crate::i18n::Translate;
use std::collections::HashSet;

use serde_json::Value;

/// The most rows the tree draws; the rest is named in one line.
pub const MAX_ROWS: usize = 1_500;
/// Levels open until toggled.
const OPEN_DEPTH: usize = 2;
/// The most characters of a value a row shows.
const VALUE_CHARS: usize = 200;

/// A JSON version, parsed.
#[derive(Debug, Clone, PartialEq)]
pub struct Doc {
    pub slug: String,
    pub version: u64,
    pub root: Result<Value, String>,
    pub expanded: bool,
}

impl Doc {
    pub fn parse(slug: &str, version: u64, text: &str) -> Self {
        Self {
            slug: slug.to_owned(),
            version,
            root: serde_json::from_str(text).map_err(|e| e.to_string()),
            expanded: false,
        }
    }
}

/// One drawn row of the tree.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Row {
    /// `$`, `$.a`, `$.a[2]`: stable across versions with the same shape.
    pub path: String,
    pub depth: u16,
    /// The key or index, empty for the root.
    pub name: String,
    /// The value, or for a container what it holds: `{ 3 keys }`, `[ 12 items ]`.
    pub value: String,
    pub kind: Leaf,
    /// A container: open or closed.
    pub open: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Leaf {
    Container,
    String,
    Number,
    Bool,
    Null,
}

fn cut(text: String) -> String {
    if text.chars().count() <= VALUE_CHARS {
        return text;
    }
    let mut out: String = text.chars().take(VALUE_CHARS).collect();
    out.push('…');
    out
}

/// The rows of `root` with `toggled` paths flipped from their default, and how many were left out.
pub fn rows(
    language: crate::theme::Language,
    root: &Value,
    expanded: bool,
    toggled: &HashSet<String>,
) -> (Vec<Row>, usize) {
    let mut out = Vec::new();
    let mut left = 0usize;
    let mut stack: Vec<(String, u16, String, &Value)> = vec![("$".into(), 0, String::new(), root)];
    while let Some((path, depth, name, value)) = stack.pop() {
        if out.len() >= MAX_ROWS {
            left += 1;
            continue;
        }
        let (kind, shown, children): (Leaf, String, Vec<(String, String, &Value)>) = match value {
            Value::Object(map) => (
                Leaf::Container,
                match map.len() {
                    1 => language.tr("{ 1 key }").into(),
                    n => localized!(language, "{{ {n} keys }}", "{{ {n} claves }}"),
                },
                map.iter()
                    .map(|(k, v)| (format!("{path}.{k}"), k.clone(), v))
                    .collect(),
            ),
            Value::Array(items) => (
                Leaf::Container,
                match items.len() {
                    1 => language.tr("[ 1 item ]").into(),
                    n => localized!(language, "[ {n} items ]", "[ {n} elementos ]"),
                },
                items
                    .iter()
                    .enumerate()
                    .map(|(i, v)| (format!("{path}[{i}]"), i.to_string(), v))
                    .collect(),
            ),
            Value::String(text) => (Leaf::String, cut(format!("\"{text}\"")), Vec::new()),
            Value::Number(n) => (Leaf::Number, n.to_string(), Vec::new()),
            Value::Bool(b) => (Leaf::Bool, b.to_string(), Vec::new()),
            Value::Null => (Leaf::Null, "null".into(), Vec::new()),
        };
        let open = (kind == Leaf::Container)
            .then(|| (expanded || usize::from(depth) < OPEN_DEPTH) != toggled.contains(&path));
        out.push(Row {
            path: path.clone(),
            depth,
            name,
            value: shown,
            kind,
            open,
        });
        if open == Some(true) {
            for (child, key, v) in children.into_iter().rev() {
                stack.push((child, depth + 1, key, v));
            }
        }
    }
    (out, left)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_levels_open_and_a_toggle_flips_one() {
        let doc: Value = serde_json::json!({ "a": { "b": { "c": 1 } }, "list": [true, null, "x"] });
        let (rows, left) = rows(crate::theme::Language::English, &doc, false, &HashSet::new());
        let paths: Vec<&str> = rows.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "$",
                "$.a",
                "$.a.b",
                "$.list",
                "$.list[0]",
                "$.list[1]",
                "$.list[2]"
            ]
        );
        assert_eq!(rows[2].open, Some(false));
        assert_eq!((rows[3].value.as_str(), left), ("[ 3 items ]", 0));
        let toggled: HashSet<String> = ["$.a.b".to_owned(), "$.list".to_owned()].into();
        let (rows, _) = super::rows(crate::theme::Language::English, &doc, false, &toggled);
        let paths: Vec<&str> = rows.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(paths, ["$", "$.a", "$.a.b", "$.a.b.c", "$.list"]);
    }
}
