//! A file change as a compact unified diff: add and remove counts, the changed lines with their
//! numbers, and "Open diff" for the Git pane.

use crate::i18n::Translate;
use ftll_design::theme::brand;
use ftll_protocol::{FilePatch, ItemStatus, TurnItem};
use rune::{El, col, row};

use super::items::quiet;
use super::{Intent, tools};
use crate::app::State;
use crate::theme::{Theme, glass, icon, motion, parts, size, space, text};

/// Lines shown before "Show all" on a long patch.
const PREVIEW_LINES: usize = 14;
/// One line-number column (old or new): four digits of `CODE`.
const NUMBER_WIDTH: f32 = 30.0;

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
    /// The line's number in the old file: none on an added line.
    pub old: Option<u32>,
    /// The line's number in the new file: none on a removed line.
    pub new: Option<u32>,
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
                old: None,
                new: None,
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
        let at_old = (kind != LineKind::Added).then(|| {
            old += 1;
            old - 1
        });
        let at_new = (kind != LineKind::Removed).then(|| {
            new += 1;
            new - 1
        });
        out.push(Line {
            kind,
            old: at_old,
            new: at_new,
            text,
        });
    }
    out
}

/// `+3 −1`, in the colours the lines use.
pub fn counts(th: &Theme, additions: u32, deletions: u32) -> El {
    row()
        .gap(10.)
        .child(text::line(th, format!("+{additions}"), brand::CODE).color(th.live))
        .child(text::line(th, format!("−{deletions}"), brand::CODE).color(th.fail))
}

/// A path as its file name and, when it has one, the folder it is in.
fn name_and_folder(path: &str) -> (&str, Option<&str>) {
    match path.trim_end_matches('/').rsplit_once('/') {
        Some((folder, name)) if !folder.is_empty() => (name, Some(folder)),
        Some((_, name)) => (name, None),
        None => (path, None),
    }
}

/// One file a finished run changed: every patch to it, and their counts summed.
struct Changed<'a> {
    path: &'a str,
    /// The first item that touched it: whose thread's workspace its path is shown from.
    item: &'a TurnItem,
    patches: Vec<(&'a TurnItem, usize, &'a FilePatch)>,
    additions: u32,
    deletions: u32,
}

/// The files a run changed (its file change items, `items`, in transcript order), in the order it
/// first touched them.
fn changed_in<'a>(view: &'a ftll_client::ThreadView, items: &[usize]) -> Vec<Changed<'a>> {
    let mut files: Vec<Changed<'a>> = Vec::new();
    for item in items.iter().map(|&i| &view.items[i]) {
        let ftll_protocol::TurnItemBody::FileChange { path, diffs } = &item.body else {
            continue;
        };
        // An edit that failed or was denied, with nothing to show, changed nothing.
        if diffs.is_empty() && item.status == ItemStatus::Failed {
            continue;
        }
        if diffs.is_empty() {
            if !files.iter().any(|f| f.path == path) {
                files.push(Changed {
                    path,
                    item,
                    patches: Vec::new(),
                    additions: 0,
                    deletions: 0,
                });
            }
            continue;
        }
        for (index, patch) in diffs.iter().enumerate() {
            let at = match files.iter().position(|f| f.path == patch.path) {
                Some(at) => at,
                None => {
                    files.push(Changed {
                        path: &patch.path,
                        item,
                        patches: Vec::new(),
                        additions: 0,
                        deletions: 0,
                    });
                    files.len() - 1
                }
            };
            let file = &mut files[at];
            file.patches.push((item, index, patch));
            file.additions += patch.additions;
            file.deletions += patch.deletions;
        }
    }
    files
}

/// Every file a finished run changed, as one list: how many and the summed counts in
/// its head, then a row per file. A row opens to the file's diff. `at` is the run's place in the
/// thread's runs.
pub fn changes(s: &State, th: &Theme, view: &ftll_client::ThreadView, at: usize) -> El {
    let run = &view.runs[at];
    let items = s
        .transcript
        .timeline
        .changes
        .get(&at)
        .map_or(&[][..], Vec::as_slice);
    let files = changed_in(view, items);
    let (added, removed) = files
        .iter()
        .fold((0, 0), |(a, d), f| (a + f.additions, d + f.deletions));
    let noun = th.tr(if files.len() == 1 { "file" } else { "files" });
    let fold = format!("changes-fold-{}", run.id);
    let folded = s.transcript.is_expanded(&fold);
    let label = localized!(th, "Edited {} {noun}", "Edición de {} {noun}", files.len());
    let names = files
        .iter()
        .take(2)
        .map(|f| name_and_folder(f.path).0)
        .collect::<Vec<_>>();
    let overview = match files.len() {
        0 => None,
        1 | 2 => Some(names.join(", ")),
        n => Some(localized!(
            th,
            "{}, and {} more",
            "{} y {} más",
            names.join(", "),
            n - 2
        )),
    };
    let mut card = col().key(format!("changes-{}", run.id)).w_full().child(
        motion::hover(
            row()
                .key("changes-head")
                .role("button")
                .label(label.clone())
                .expanded(!folded)
                .focusable(true)
                .hit()
                .w_full()
                .min_h(70.)
                .border_sides(glass::TOP, th.line)
                .gap(13.)
                .center_y(),
            th.hover,
        )
        .child(icon::icon(&icon::FILE_DIFF, th.action))
        .child(
            col()
                .grow(1.)
                .shrink()
                .gap(3.)
                .child(text::clipped(th, label, text::TURN_TITLE).color(th.ink))
                .children(overview.map(|names| text::clipped(th, names, text::TURN_DETAIL).color(th.ink3))),
        )
        .child(counts(th, added, removed))
        .child(parts::change_ratio(th, added, removed))
        .child(crate::sidebar::projects::chevron(th, !folded))
        .on_press(move |s: &mut State| s.toggle(&fold)),
    );
    if folded {
        return card;
    }
    for file in &files {
        let first = file.patches.first();
        let key = first.map(|(item, index, _)| format!("file-{}-{index}", item.id));
        let open = key.as_ref().is_some_and(|k| s.transcript.is_expanded(k));
        let shown = tools::in_workspace(s, file.item, file.path);
        let (name, folder) = name_and_folder(&shown);
        let mut line = row()
            .key(
                key.clone()
                    .map_or_else(|| format!("file-{}", file.path), |k| format!("row-{k}")),
            )
            .w_full()
            .h(size::ROW + space::X1)
            .px(space::X2)
            .gap(space::X2)
            .center_y()
            .hover_group()
            .border_sides(glass::BOTTOM, th.line)
            .child(icon::small(&icon::FILE_TEXT, th.ink3))
            .child(
                text::clipped(th, name.to_owned(), brand::CODE)
                    .color(th.ink)
                    .shrink(),
            )
            .children(folder.map(|f| {
                text::clipped(th, f.to_owned(), text::CODE)
                    .color(th.ink3)
                    .shrink()
            }))
            .child(rune::el().grow(1.0))
            // Open diff, for the diff pane: shown under the pointer.
            .children(first.map(|(item, index, patch)| {
                let (item, path) = (item.id.clone(), patch.path.clone());
                crate::theme::parts::icon_button_at(th, &icon::PANEL_RIGHT, th.tr("Open diff"), size::CHIP)
                    .key(format!("open-diff-{item}-{index}"))
                    .group_opacity(0.0, 1.0)
                    .on_press_tx(move |s: &mut State, tx: &mut rune::Tx| {
                        s.emit_intent(
                            Intent::OpenDiff {
                                item: item.clone(),
                                path: path.clone(),
                            },
                            tx,
                        )
                    })
            }))
            .children((!file.patches.is_empty()).then(|| counts(th, file.additions, file.deletions)))
            .children(
                (!file.patches.is_empty()).then(|| parts::change_ratio(th, file.additions, file.deletions)),
            );
        if let Some(key) = key {
            line = motion::hover(
                line.role("button")
                    .label(format!(
                        "{}, {}",
                        file.path,
                        th.tr(if open { "open" } else { "closed" })
                    ))
                    .expanded(open)
                    .focusable(true)
                    .hit(),
                th.hover,
            )
            .child(crate::sidebar::projects::chevron(th, open))
            .on_press(move |s: &mut State| s.toggle(&key));
        }
        card = card.child(line);
        if open {
            for (item, index, patch) in &file.patches {
                card = card.child(patch_body(s, th, item, *index, patch, true));
            }
        }
    }
    card
}

/// A `file_change` item: one card per changed file, each with its diff.
pub fn view(s: &State, th: &Theme, item: &TurnItem, path: &str, diffs: &[FilePatch]) -> El {
    let key = format!("item-{}", item.id);
    if diffs.is_empty() {
        let verb = match item.status {
            ItemStatus::Running => th.tr("Editing"),
            ItemStatus::Failed => th.tr("Failed to edit"),
            ItemStatus::Completed => th.tr("Edited"),
        };
        return col()
            .key(key)
            .w_full()
            .child(tools::line_row(s, th, item, [verb, verb], path, None));
    }
    let mut cards = col().key(key).w_full().gap(space::X2);
    for (index, diff) in diffs.iter().enumerate() {
        cards = cards.child(file_card(s, th, item, index, diff));
    }
    cards
}

/// A transcript patch and a proposed edit identify each file the same way.
pub(crate) fn file_header(
    th: &Theme,
    path: String,
    status: Option<&str>,
    additions: u32,
    deletions: u32,
) -> El {
    row()
        .w_full()
        .min_h(44.)
        .pl(14.)
        .pr(space::X1)
        .gap(space::X3)
        .center_y()
        .border_sides(glass::BOTTOM, th.line)
        .child(
            text::clipped(th, path, brand::CODE)
                .color(th.ink)
                .grow(1.)
                .shrink(),
        )
        .children(status.map(|label| text::line(th, label, text::UI).color(th.ink2)))
        .child(if status.is_some() && deletions == 0 {
            text::line(th, format!("+{additions}"), brand::CODE).color(th.live)
        } else {
            counts(th, additions, deletions)
        })
}

fn file_card(s: &State, th: &Theme, item: &TurnItem, index: usize, diff: &FilePatch) -> El {
    let open = {
        let (item, path) = (item.id.clone(), diff.path.clone());
        quiet(
            th,
            format!("open-diff-{}-{index}", item),
            th.tr("Open diff"),
            th.tr("Open diff"),
        )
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
    let header = file_header(
        th,
        tools::in_workspace(s, item, &diff.path),
        None,
        diff.additions,
        diff.deletions,
    )
    .child(open);
    let card = col()
        .key(format!("diff-card-{}-{index}", item.id))
        .w_full()
        .border(1., th.line)
        .radius(brand::RADIUS_FIELD)
        .clip_rounded(brand::RADIUS_FIELD)
        .child(header);
    card.child(patch_body(s, th, item, index, diff, false))
}

/// A patch's lines, `PREVIEW_LINES` of them until "Show all" is pressed. `inset` draws it inside
/// a changes card, on a hairline, keyed so a file link can scroll to it.
fn patch_body(s: &State, th: &Theme, item: &TurnItem, index: usize, diff: &FilePatch, inset: bool) -> El {
    let expand_key = format!("diff-{}-{index}", item.id);
    let expanded = s.transcript.expanded.contains(&expand_key);
    let all = lines(&diff.patch);
    let shown = if expanded {
        all.len()
    } else {
        all.len().min(PREVIEW_LINES)
    };
    let hit = s
        .transcript
        .find
        .as_ref()
        .and_then(|f| f.patch_match(&item.id, index));
    let mut body = col().w_full().py(space::X1);
    if inset {
        body = body
            .key(format!("diff-card-{}-{index}", item.id))
            .border_sides(glass::TOP, th.line);
    }
    for (n, line) in all[..shown].iter().enumerate() {
        let drawn = line_view(th, line);
        body = body.child(match hit == Some(n) {
            true => drawn.key(super::markdown::CURRENT_MATCH).fill(th.line_strong),
            false => drawn,
        });
    }
    let mut out = col().w_full().child(body);
    if all.len() > PREVIEW_LINES {
        let label = if expanded {
            th.tr("Show less").to_owned()
        } else {
            localized!(th, "Show all {} lines", "Mostrar las {} líneas", all.len())
        };
        out = out.child(
            motion::hover(
                row()
                    .key(format!("toggle-{expand_key}"))
                    .role("button")
                    .label(label.clone())
                    .hit()
                    .w_full()
                    .h(size::TOOL_LINE)
                    .px(space::X3)
                    .center_y()
                    .border_sides(glass::TOP, th.line),
                th.hover,
            )
            .child(text::line(th, label, text::UI).color(th.ink3))
            .on_press(move |s: &mut State| s.toggle(&expand_key)),
        );
    }
    out
}

pub fn line_view(th: &Theme, line: &Line<'_>) -> El {
    let (fill, sign, color) = match line.kind {
        LineKind::Added => (
            Some(th.live.alpha(crate::theme::tint::CHANGED_LINE)),
            "+",
            th.live,
        ),
        LineKind::Removed => (
            Some(th.fail.alpha(crate::theme::tint::CHANGED_LINE)),
            "−",
            th.fail,
        ),
        LineKind::Context => (None, " ", th.ink),
        LineKind::Hunk => {
            return row()
                .w_full()
                .h(space::X5)
                .px(space::X3)
                .center_y()
                .fill(th.well)
                .child(text::line(th, "⋯", text::CODE).color(th.ink3));
        }
    };
    let number = |n: Option<u32>| {
        text::line(th, n.map(|n| n.to_string()).unwrap_or_default(), text::TURN_META)
            .color(th.ink3)
            .w(NUMBER_WIDTH)
    };
    let mut e = row()
        .w_full()
        .px(10.)
        .py(1.)
        .center_y()
        .gap(space::X2)
        .child(number(line.old))
        .child(number(line.new))
        .child(text::line(th, sign, text::PATCH).color(color).w(space::X2))
        .child(
            text::clipped(th, line.text.to_owned(), text::PATCH)
                .color(color)
                .grow(1.0)
                .shrink()
                .selectable(true),
        );
    if let Some(fill) = fill {
        e = e.fill(fill);
    }
    e
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATCH: &str = "Index: src/main.rs\n===\n--- src/main.rs\n+++ src/main.rs\n@@ -1,3 +1,3 @@\n fn main() {\n-    println!(\"hello\");\n+    println!(\"hello, world\");\n }\n";

    #[test]
    fn a_patch_reads_as_numbered_lines() {
        let got = lines(PATCH);
        let kinds: Vec<_> = got.iter().map(|l| (l.kind, l.old, l.new, l.text)).collect();
        // Two gutters: a removed line has no new number, an added one no old number.
        assert_eq!(
            kinds,
            [
                (LineKind::Hunk, None, None, "@@ -1,3 +1,3 @@"),
                (LineKind::Context, Some(1), Some(1), "fn main() {"),
                (LineKind::Removed, Some(2), None, "    println!(\"hello\");"),
                (LineKind::Added, None, Some(2), "    println!(\"hello, world\");"),
                (LineKind::Context, Some(3), Some(3), "}"),
            ]
        );
    }

    #[test]
    fn a_new_file_counts_from_one() {
        let got = lines("--- /dev/null\n+++ a.md\n@@ -0,0 +1,2 @@\n+# A\n+b\n");
        assert_eq!((got[1].old, got[1].new), (None, Some(1)));
        assert_eq!(got[2].new, Some(2));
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
