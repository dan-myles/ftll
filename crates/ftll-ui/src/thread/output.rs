//! A tool call's whole output, however long, at frame rate: split into chunks of lines, drawn as
//! a virtual list inside its scroll box, so a growing command lays out only the chunks on screen
//! and redraws only the last one. The split is extended as output arrives, never redone, unless
//! the output was replaced rather than grown.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;

use ftll_protocol::{ItemStatus, TurnItem, TurnItemBody, TurnItemId};
use rune::tok::{radius, type_};
use rune::{El, GrowthSpec, ScrollSpec, Tx, col, memo, row, text};

use unicode_segmentation::GraphemeCursor;

use crate::app::State;
use crate::theme::Palette;

/// Lines per chunk, and bytes per chunk for output with few line breaks.
const CHUNK_LINES: usize = 64;
const CHUNK_BYTES: usize = 16 * 1024;
/// The output box is this tall and scrolls.
const HEIGHT: f32 = 320.0;
const ESTIMATED_CHUNK: f32 = 64.0 * 16.0;

/// Where each chunk of one output starts.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Split {
    starts: Vec<usize>,
    /// How much of the output the split covers.
    scanned: usize,
    /// Lines in the last chunk so far.
    lines: usize,
    /// Bumped each time the output is replaced rather than grown, so chunks drawn from the old
    /// text are dropped, measurements included.
    version: u64,
}

impl Split {
    fn reset(&mut self) {
        *self = Split {
            version: self.version + 1,
            ..Split::default()
        };
    }

    /// Extends the split over what `output` grew by. A chunk that fills up by size ends only
    /// between grapheme clusters, so a combining mark or a CRLF pair is never cut in two.
    fn update(&mut self, output: &str) {
        if output.len() < self.scanned {
            self.reset();
        }
        if self.starts.is_empty() {
            self.starts.push(0);
        }
        let bytes = output.as_bytes();
        let mut at = self.scanned;
        while at < bytes.len() {
            let start = *self.starts.last().unwrap_or(&0);
            let by_lines = self.lines >= CHUNK_LINES;
            let by_size =
                at - start >= CHUNK_BYTES && output.is_char_boundary(at) && grapheme_boundary(output, at);
            if by_lines || by_size {
                self.starts.push(at);
                self.lines = 0;
            }
            if bytes[at] == b'\n' {
                self.lines += 1;
            }
            at += 1;
        }
        self.scanned = bytes.len();
    }

    fn chunk<'a>(&self, output: &'a str, index: usize) -> &'a str {
        let start = self
            .starts
            .get(index)
            .copied()
            .unwrap_or(output.len())
            .min(output.len());
        let end = self
            .starts
            .get(index + 1)
            .copied()
            .unwrap_or(output.len())
            .min(output.len());
        &output[start..end]
    }

    fn chunk_of(&self, offset: usize) -> usize {
        self.starts.partition_point(|&s| s <= offset).saturating_sub(1)
    }
}

fn grapheme_boundary(text: &str, at: usize) -> bool {
    GraphemeCursor::new(at, text.len(), true)
        .is_boundary(text, 0)
        .unwrap_or(true)
}

/// The split of every expanded output, kept between frames.
#[derive(Default)]
pub struct Outputs {
    splits: RefCell<HashMap<TurnItemId, Split>>,
}

impl Outputs {
    /// `item`'s output was replaced, not grown: split it again from the start.
    pub fn replaced(&self, item: &TurnItemId) {
        if let Some(split) = self.splits.borrow_mut().get_mut(item) {
            split.reset();
        }
    }

    /// Every output may have been replaced, as by a snapshot: split them all again, each under a
    /// new version, so no chunk drawn from the old text is reused.
    pub fn replaced_all(&self) {
        for split in self.splits.borrow_mut().values_mut() {
            split.reset();
        }
    }

    /// How many chunks `output` has, and its version, bringing its split up to date.
    fn count(&self, item: &TurnItemId, output: &str) -> (usize, u64) {
        let mut splits = self.splits.borrow_mut();
        let split = splits.entry(item.clone()).or_default();
        split.update(output);
        (split.starts.len(), split.version)
    }

    /// Chunk `index` of `item`'s output, and where it starts.
    fn chunk<'a>(&self, item: &TurnItemId, output: &'a str, index: usize) -> (usize, &'a str) {
        match self.splits.borrow().get(item) {
            Some(split) => (
                split.starts.get(index).copied().unwrap_or(0),
                split.chunk(output, index),
            ),
            None => (0, output),
        }
    }

    /// The chunk holding byte `offset` of `item`'s output, and where that chunk starts.
    pub fn chunk_of(&self, item: &TurnItemId, output: &str, offset: usize) -> (String, usize) {
        let mut splits = self.splits.borrow_mut();
        let split = splits.entry(item.clone()).or_default();
        split.update(output);
        let index = split.chunk_of(offset);
        (chunk_key(item, split.version, index), split.starts[index])
    }

    pub fn clear(&self) {
        self.splits.borrow_mut().clear();
    }
}

/// The output of a command or tool call.
pub fn text_of(body: &TurnItemBody) -> Option<&str> {
    match body {
        TurnItemBody::CommandExecution { output, .. } | TurnItemBody::Tool { output, .. } => {
            output.as_deref()
        }
        _ => None,
    }
}

/// The key of chunk `index` of version `version` of `item`'s output.
pub fn chunk_key(item: &TurnItemId, version: u64, index: usize) -> String {
    format!("out-{item}-{version}-{index}")
}

fn output_of<'a>(s: &'a State, item: &TurnItemId) -> Option<&'a str> {
    let view = s.thread()?;
    let index = *s.transcript.timeline.index_of.get(item)?;
    text_of(&view.items.get(index)?.body)
}

/// `item`'s whole output in a scroll box that follows the end while the call runs, with Copy.
pub fn view(s: &State, p: &Palette, item: &TurnItem, output: &str) -> El {
    let (count, version) = s.transcript.outputs.count(&item.id, output);
    let running = item.status == ItemStatus::Running;
    let copy = {
        let id = item.id.clone();
        row()
            .key("copy-output")
            .role("button")
            .label("Copy output")
            .focusable(true)
            .px(8.0)
            .h(22.0)
            .center()
            .radius(radius::SM)
            .hover_fill(p.hover)
            .child(text("Copy output").font(type_::LABEL).color(p.muted))
            .on_press_tx(move |s: &mut State, tx: &mut Tx| {
                if let Some(output) = output_of(s, &id) {
                    tx.copy(output.to_owned());
                    s.transcript.toast = Some("Copied the output".into());
                }
            })
    };
    let (id, key_id) = (item.id.clone(), item.id.clone());
    let (muted, accent) = (p.muted, p.accent);
    let chunks = col()
        .key(format!("out-{}", item.id))
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            count,
            ESTIMATED_CHUNK,
            move |_: &State, i| Cow::Owned(chunk_key(&key_id, version, i)),
            move |s: &State, i| {
                let Some(output) = output_of(s, &id) else {
                    return col();
                };
                let (start, chunk) = s.transcript.outputs.chunk(&id, output, i);
                // The line holding the match find shows, as an offset into this chunk.
                let hit = s
                    .transcript
                    .find
                    .as_ref()
                    .and_then(|f| f.output_match(&id))
                    .and_then(|at| at.checked_sub(start))
                    .filter(|&at| at < chunk.len());
                memo(chunk_key(&id, version, i), (chunk.len(), hit), || {
                    chunk_view(chunk, hit, muted, accent)
                })
            },
        )
        .virtual_rows_version(version)
        .virtual_rows_append_only();
    col()
        .key("output")
        .w_full()
        .pl(22.0)
        .gap(4.0)
        .child(row().w_full().child(row().grow(1.0)).child(copy))
        .child(
            col()
                .key("output-scroll")
                .w_full()
                .max_h(HEIGHT)
                .px(10.0)
                .py(6.0)
                .radius(radius::SM)
                .fill(p.card)
                .scroll(ScrollSpec {
                    stick_bottom: running,
                })
                .child(chunks),
        )
}

fn lines_text(lines: &str, color: rune::Color) -> El {
    text(lines.strip_suffix('\n').unwrap_or(lines).to_owned())
        .font(type_::LABEL.mono())
        .color(color)
        .wrap()
        .selectable(true)
}

/// One chunk of output; when find shows a match in it (`hit`, an offset into the chunk), that
/// line is drawn on its own, highlighted and keyed, so find can scroll to the very line.
fn chunk_view(chunk: &str, hit: Option<usize>, muted: rune::Color, accent: rune::Color) -> El {
    let Some(at) = hit.filter(|&at| chunk.is_char_boundary(at)) else {
        return lines_text(chunk, muted);
    };
    let line_start = chunk[..at].rfind('\n').map_or(0, |i| i + 1);
    let line_end = chunk[at..].find('\n').map_or(chunk.len(), |i| at + i + 1);
    let mut el = col().w_full();
    if line_start > 0 {
        el = el.child(lines_text(&chunk[..line_start], muted));
    }
    el = el.child(
        col()
            .key(super::markdown::CURRENT_MATCH)
            .w_full()
            .radius(radius::SM)
            .fill(accent.alpha(0.28))
            .child(lines_text(&chunk[line_start..line_end], muted)),
    );
    if line_end < chunk.len() {
        el = el.child(lines_text(&chunk[line_end..], muted));
    }
    el
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(output: &str) -> Split {
        let mut split = Split::default();
        split.update(output);
        split
    }

    #[test]
    fn output_splits_every_64_lines_and_grows_without_a_rescan() {
        let output: String = (0..200).map(|n| format!("line {n}\n")).collect();
        let whole = split(&output);
        assert_eq!(whole.starts.len(), 4);
        assert!(whole.chunk(&output, 0).starts_with("line 0\n"));
        assert!(whole.chunk(&output, 1).starts_with("line 64\n"));

        let mut grown = split(&output[..1000]);
        grown.update(&output);
        assert_eq!(grown, whole, "growing in steps splits the same as all at once");
    }

    #[test]
    fn a_replaced_output_is_split_again_under_a_new_version() {
        let header = "header\n".repeat(200);
        let mut s = split(&format!("{header}old result\n"));
        s.reset();
        s.update(&format!("{header}new result plus more\n"));
        let fresh = split(&format!("{header}new result plus more\n"));
        assert_eq!(s.starts, fresh.starts);
        assert_eq!(
            s.version,
            fresh.version + 1,
            "chunks drawn before the replacement are dropped"
        );
    }

    #[test]
    fn size_cuts_keep_graphemes_and_crlf_whole() {
        let combining = format!("{}e\u{301}tail", "a".repeat(CHUNK_BYTES - 1));
        let s = split(&combining);
        assert!(
            s.starts.iter().all(|&at| grapheme_boundary(&combining, at)),
            "{:?}",
            s.starts
        );
        let crlf = format!("{}\r\nnext", "b".repeat(CHUNK_BYTES - 1));
        let s = split(&crlf);
        assert!(
            s.starts.iter().all(|&at| !crlf[..at].ends_with('\r')),
            "{:?}",
            s.starts
        );
        let mut streamed = Split::default();
        for end in (0..combining.len())
            .filter(|&i| combining.is_char_boundary(i))
            .step_by(997)
        {
            streamed.update(&combining[..end]);
        }
        streamed.update(&combining);
        assert_eq!(
            streamed.starts,
            split(&combining).starts,
            "streamed in pieces, split the same"
        );
    }

    #[test]
    fn a_huge_line_splits_by_size_at_character_boundaries() {
        let output = "é".repeat(40_000);
        let s = split(&output);
        assert!(s.starts.len() > 1);
        assert!(s.starts.iter().all(|&at| output.is_char_boundary(at)));
        let rebuilt: String = (0..s.starts.len()).map(|i| s.chunk(&output, i)).collect();
        assert_eq!(rebuilt, output);
        assert_eq!(s.chunk_of(output.len() - 1), s.starts.len() - 1);
    }
}
