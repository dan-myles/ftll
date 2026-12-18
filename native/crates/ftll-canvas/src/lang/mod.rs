//! The canvas language: what Iris writes inside a ```` ```canvas ```` fence in its reply, one
//! statement per line (`docs/GENERATIVE-CANVAS.md` §3).
//!
//! [`Stream`] finds the fences in streamed text and cuts finished lines; [`Compiler`] turns each
//! line into the ops of one patch, or a refusal that stays local to the line; [`write`] puts a
//! document back into the language for `describe`.

mod compile;
mod parse;
mod write;

pub use compile::{Compiler, Outcome};

/// The composition the Construct writes when Construct mode first opens: Today, from live blocks.
pub const TODAY: &str = include_str!("today.canvas");
pub use compile::format_num;
pub use write::write;

/// A finished line inside a canvas fence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// Its number in the whole message, from 1.
    pub n: u32,
    pub text: String,
    /// Where the stream stands just after it: the position to store with its patch.
    pub after: Position,
}

/// How far a message has been read: bytes of its text, lines, and whether inside a fence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Position {
    pub bytes: usize,
    pub line: u32,
    pub inside: bool,
}

/// One message's text as it streams in.
#[derive(Debug, Clone, Default)]
pub struct Stream {
    at: Position,
    /// The unfinished line so far (only its first bytes once it is too long), and its length.
    pending: String,
    pending_len: usize,
}

const OPEN: &str = "```canvas";
use ftll_protocol::canvas::MAX_LINE;

impl Stream {
    /// A stream that has read up to `at`, for a message resumed after a restart.
    pub fn resume(at: Position) -> Stream {
        Stream {
            at,
            ..Stream::default()
        }
    }

    pub fn position(&self) -> Position {
        self.at
    }

    /// Reads more of the message; returns the canvas lines it finished. A line longer than
    /// [`MAX_LINE`] is skipped whole.
    pub fn push(&mut self, text: &str) -> Vec<Line> {
        let mut out = Vec::new();
        let mut rest = text;
        while let Some(nl) = rest.find('\n') {
            let (piece, tail) = rest.split_at(nl);
            rest = &tail[1..];
            let length = self.pending_len + piece.len();
            let mut line = std::mem::take(&mut self.pending);
            self.pending_len = 0;
            self.at.bytes += length + 1;
            self.at.line += 1;
            if length > MAX_LINE {
                continue;
            }
            line.push_str(piece);
            let trimmed = line.trim();
            if !self.at.inside {
                self.at.inside = trimmed == OPEN;
            } else if trimmed.starts_with("```") {
                self.at.inside = false;
            } else {
                out.push(Line {
                    n: self.at.line,
                    text: line,
                    after: self.at,
                });
            }
        }
        self.pending_len += rest.len();
        if self.pending_len <= MAX_LINE {
            self.pending.push_str(rest);
        }
        out
    }

    /// Reads the rest of a message from `whole`, its full text, given that everything before
    /// [`Stream::position`] and the unfinished line were read already. A message replaced whole
    /// (a read-back) or resumed after a restart goes through here.
    pub fn catch_up(&mut self, whole: &str) -> Vec<Line> {
        let from = self.at.bytes + self.pending_len;
        match whole.get(from..) {
            Some(rest) => self.push(rest),
            None => Vec::new(),
        }
    }
}

/// A part of a message as the transcript shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part<'a> {
    Text(&'a str),
    /// A canvas block (or one still streaming): the transcript shows a small marker.
    Drawing,
}

/// The message with its canvas fences cut out, in order.
pub fn parts(text: &str) -> Vec<Part<'_>> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut at = 0;
    let mut inside: Option<usize> = None;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim();
        match inside {
            None if trimmed == OPEN => {
                if at > start {
                    out.push(Part::Text(&text[start..at]));
                }
                inside = Some(at);
            }
            Some(_) if trimmed.starts_with("```") => {
                out.push(Part::Drawing);
                inside = None;
                start = at + line.len();
            }
            _ => {}
        }
        at += line.len();
    }
    match inside {
        Some(_) => out.push(Part::Drawing),
        None if start < text.len() => out.push(Part::Text(&text[start..])),
        None => {}
    }
    out
}
