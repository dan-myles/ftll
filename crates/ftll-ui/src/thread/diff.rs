//! A file change as a compact unified diff: add and remove counts, the changed lines with their
//! numbers, and "Open diff" for the Git pane.

use ftll_protocol::{FilePatch, ItemStatus, TurnItem};
use rune::tok::{radius, type_};
use rune::{Color, El, col, row, text};

use super::{Intent, tools};
use crate::app::State;
use crate::theme::Palette;

/// Lines shown before "Show all" on a long patch.
const PREVIEW_LINES: usize = 14;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    Context,
    Added,
    Removed,
    /// `@@ … @@`, drawn as a gap between hunks.
    Hunk,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line<'a> {
    pub kind: LineKind,
    /// The line's number in the new file, or the old one for a removed line.
    pub number: Option<u32>,
    pub text: &'a str,
}

/// The lines of a unified diff to draw, without its file headers.
pub fn lines(patch: &str) -> Vec<Line<'_>> {
    let (mut old, mut new) = (0u32, 0u32);
    let mut out = Vec::new();
    let mut in_hunk = false;
    for raw in patch.lines() {
        if let Some(header) = raw.strip_prefix("@@") {
            let mut sides = header.split_whitespace();
            let start = |side: Option<&str>, sign: char| {
                side.and_then(|s| s.strip_prefix(sign))
                    .and_then(|s| s.split(',').next())
                    .and_then(|n| n.parse::<u32>().ok())
                    .unwrap_or(1)
            };
            old = start(sides.next(), '-');
            new = start(sides.next(), '+');
            in_hunk = true;
            out.push(Line {
                kind: LineKind::Hunk,
                number: None,
                text: raw,
            });
            continue;
        }
        if !in_hunk {
            continue;
        }
        let (kind, text) = match raw.chars().next() {
            Some('+') => (LineKind::Added, &raw[1..]),
            Some('-') => (LineKind::Removed, &raw[1..]),
            Some(' ') => (LineKind::Context, &raw[1..]),
            Some('\\') => continue,
            None => (LineKind::Context, ""),
            Some(_) => {
                in_hunk = false;
                continue;
            }
        };
        let number = match kind {
            LineKind::Removed => {
                old += 1;
                Some(old - 1)
            }
            LineKind::Added => {
                new += 1;
                Some(new - 1)
            }
            _ => {
                old += 1;
                new += 1;
                Some(new - 1)
            }
        };
        out.push(Line { kind, number, text });
    }
    out
}

/// `+3 −1`, in the colours the lines use.
pub fn counts(p: &Palette, additions: u32, deletions: u32) -> El {
    row()
        .gap(6.0)
        .child(
            text(format!("+{additions}"))
                .font(type_::LABEL.mono())
                .color(added(p)),
        )
        .child(
            text(format!("−{deletions}"))
                .font(type_::LABEL.mono())
                .color(p.danger),
        )
}

fn added(p: &Palette) -> Color {
    p.running
}

/// A path as its file name and, when it has one, the folder it is in.
fn name_and_folder(path: &str) -> (&str, Option<&str>) {
    match path.trim_end_matches('/').rsplit_once('/') {
        Some((folder, name)) if !folder.is_empty() => (name, Some(folder)),
        Some((_, name)) => (name, None),
        None => (path, None),
    }
}

/// A `file_change` item: one card per changed file, each with its diff.
pub fn view(s: &State, p: &Palette, item: &TurnItem, path: &str, diffs: &[FilePatch]) -> El {
    let key = format!("item-{}", item.id);
    if diffs.is_empty() {
        let verb = match item.status {
            ItemStatus::Running => "Editing",
            ItemStatus::Failed => "Failed to edit",
            ItemStatus::Completed => "Edited",
        };
        return col()
            .key(key)
            .w_full()
            .child(tools::line_row(s, p, item, verb, path, None));
    }
    let mut cards = col().key(key).w_full().gap(8.0);
    for (index, diff) in diffs.iter().enumerate() {
        cards = cards.child(file_card(s, p, item, index, diff));
    }
    cards
}

fn file_card(s: &State, p: &Palette, item: &TurnItem, index: usize, diff: &FilePatch) -> El {
    let (name, folder) = name_and_folder(&diff.path);
    let expand_key = format!("diff-{}-{index}", item.id);
    let expanded = s.transcript.expanded.contains(&expand_key);
    let all = lines(&diff.patch);
    let shown = if expanded {
        all.len()
    } else {
        all.len().min(PREVIEW_LINES)
    };
    let open = {
        let (item, path) = (item.id.clone(), diff.path.clone());
        row()
            .key(format!("open-diff-{}-{index}", item))
            .role("button")
            .label("Open diff")
            .focusable(true)
            .px(8.0)
            .h(22.0)
            .center()
            .radius(radius::SM)
            .hover_fill(p.hover)
            .child(text("Open diff").font(type_::LABEL).color(p.muted))
            .on_press_tx(move |s: &mut State, tx: &mut rune::Tx| {
                s.emit_intent(
                    Intent::OpenDiff {
                        item: item.clone(),
                        path: path.clone(),
                    },
                    tx,
                )
            })
    };
    let header = row()
        .w_full()
        .h(32.0)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .child(text(name.to_owned()).font(type_::LABEL).color(p.text).nowrap())
        .child(
            text(folder.unwrap_or_default().to_owned())
                .font(type_::LABEL)
                .color(p.muted)
                .truncate()
                .grow(1.0)
                .shrink(),
        )
        .child(counts(p, diff.additions, diff.deletions))
        .child(open);
    let hit = s
        .transcript
        .find
        .as_ref()
        .and_then(|f| f.patch_match(&item.id, index));
    let mut body = col().w_full().py(4.0);
    for (n, line) in all[..shown].iter().enumerate() {
        let drawn = line_view(p, line);
        body = body.child(match hit == Some(n) {
            true => drawn
                .key(super::markdown::CURRENT_MATCH)
                .fill(p.accent.alpha(0.28)),
            false => drawn,
        });
    }
    let mut card = col()
        .key(format!("diff-card-{}-{index}", item.id))
        .w_full()
        .radius(radius::MD)
        .border(1.0, p.border)
        .fill(p.card)
        .clip_rounded(radius::MD)
        .child(header)
        .child(body);
    if all.len() > PREVIEW_LINES {
        let label = if expanded {
            "Show less".to_owned()
        } else {
            format!("Show all {} lines", all.len())
        };
        card = card.child(
            row()
                .key(format!("toggle-{expand_key}"))
                .role("button")
                .label(label.clone())
                .w_full()
                .h(26.0)
                .px(10.0)
                .center_y()
                .hover_fill(p.hover)
                .child(text(label).font(type_::LABEL).color(p.muted))
                .on_press(move |s: &mut State| s.toggle(&expand_key)),
        );
    }
    card
}

fn line_view(p: &Palette, line: &Line<'_>) -> El {
    let (fill, sign, color) = match line.kind {
        LineKind::Added => (Some(added(p).alpha(0.14)), "+", p.text),
        LineKind::Removed => (Some(p.danger.alpha(0.14)), "−", p.text),
        LineKind::Context => (None, " ", p.muted),
        LineKind::Hunk => {
            return row()
                .w_full()
                .h(18.0)
                .px(10.0)
                .center_y()
                .child(text("⋯").font(type_::LABEL.mono()).color(p.muted));
        }
    };
    let number = line.number.map(|n| n.to_string()).unwrap_or_default();
    let mut el = row()
        .w_full()
        .px(10.0)
        .gap(8.0)
        .child(
            text(number)
                .font(type_::LABEL.mono())
                .color(p.muted)
                .w(34.0)
                .nowrap(),
        )
        .child(text(sign).font(type_::LABEL.mono()).color(p.muted).w(10.0))
        .child(
            text(line.text.to_owned())
                .font(type_::LABEL.mono())
                .color(color)
                .truncate()
                .grow(1.0)
                .shrink()
                .selectable(true),
        );
    if let Some(fill) = fill {
        el = el.fill(fill);
    }
    el
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATCH: &str = "Index: src/main.rs\n===\n--- src/main.rs\n+++ src/main.rs\n@@ -1,3 +1,3 @@\n fn main() {\n-    println!(\"hello\");\n+    println!(\"hello, world\");\n }\n";

    #[test]
    fn a_patch_reads_as_numbered_lines() {
        let got = lines(PATCH);
        let kinds: Vec<_> = got.iter().map(|l| (l.kind, l.number, l.text)).collect();
        assert_eq!(
            kinds,
            [
                (LineKind::Hunk, None, "@@ -1,3 +1,3 @@"),
                (LineKind::Context, Some(1), "fn main() {"),
                (LineKind::Removed, Some(2), "    println!(\"hello\");"),
                (LineKind::Added, Some(2), "    println!(\"hello, world\");"),
                (LineKind::Context, Some(3), "}"),
            ]
        );
    }

    #[test]
    fn a_new_file_counts_from_one() {
        let got = lines("--- /dev/null\n+++ a.md\n@@ -0,0 +1,2 @@\n+# A\n+b\n");
        assert_eq!(got[1].number, Some(1));
        assert_eq!(got[2].number, Some(2));
        assert!(got[1..].iter().all(|l| l.kind == LineKind::Added));
    }

    #[test]
    fn a_path_shows_its_name_and_folder_once() {
        assert_eq!(name_and_folder("CHANGELOG.md"), ("CHANGELOG.md", None));
        assert_eq!(name_and_folder("/CHANGELOG.md"), ("CHANGELOG.md", None));
        assert_eq!(
            name_and_folder("src/thread/diff.rs"),
            ("diff.rs", Some("src/thread"))
        );
    }
}
