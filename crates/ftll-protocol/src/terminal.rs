//! Integrated terminals: a PTY per terminal on the satellite, started in its thread's workspace.
//!
//! Control goes as requests ([`crate::Request::TerminalAttach`], `TerminalResize`,
//! `TerminalClose`, `TerminalList`). Bytes go on a lane ([`crate::lane::LaneKind::Terminal`]):
//! the satellite opens one per attach and names it in [`crate::Reply::TerminalAttached`]. From
//! the satellite the lane carries [`Frame`]s (output, a reset, the exit, a resize, the close);
//! from the app it carries raw input bytes, which go to the PTY as they are.
//!
//! A terminal belongs to its satellite, not to a link: it keeps running when every app detaches,
//! and keeps the newest [`HISTORY_LINES`] lines or [`HISTORY_BYTES`] bytes of output, whichever
//! is less. Every output byte has an offset from the terminal's start; an app that attaches
//! again with `after` set to the offset it has read up to gets only what it missed, or the whole
//! history with `reset` when that offset is gone.

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::ids::ThreadId;

/// The widest terminal, in columns.
pub const MAX_COLS: u16 = 1000;
/// The tallest terminal, in rows.
pub const MAX_ROWS: u16 = 500;
/// Terminals one thread may have open.
pub const MAX_PER_THREAD: usize = 16;
/// Terminals one satellite may have open, across threads.
pub const MAX_TERMINALS: usize = 64;
/// The longest command a terminal may start with.
pub const MAX_COMMAND: usize = 8 * 1024;
/// The longest terminal id.
pub const MAX_ID: usize = 128;
/// Lines of output a terminal keeps.
pub const HISTORY_LINES: usize = 5_000;
/// Bytes of output a terminal keeps.
pub const HISTORY_BYTES: usize = 8 * 1024 * 1024;
/// The largest output frame the satellite writes.
pub const MAX_OUTPUT: usize = 64 * 1024;
/// The largest frame a reader accepts.
pub const MAX_FRAME: usize = 1024 * 1024;

/// Names a terminal within its thread. The app chooses it, so opening the same id twice (a
/// retry, a second window) reaches the same terminal. 1 to [`MAX_ID`] of `A-Z a-z 0-9 . _ -`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct TerminalId(String);

impl TerminalId {
    pub fn parse(id: &str) -> Option<Self> {
        let valid = !id.is_empty()
            && id.len() <= MAX_ID
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
        valid.then(|| Self(id.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for TerminalId {
    type Error = String;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value).ok_or_else(|| format!("not a terminal id: {value:?}"))
    }
}

impl From<TerminalId> for String {
    fn from(value: TerminalId) -> Self {
        value.0
    }
}

impl std::fmt::Display for TerminalId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A terminal's size in cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Size {
    pub cols: u16,
    pub rows: u16,
}

impl Size {
    pub const fn new(cols: u16, rows: u16) -> Self {
        Self { cols, rows }
    }

    /// Within 1 to [`MAX_COLS`] by 1 to [`MAX_ROWS`].
    pub fn valid(self) -> bool {
        (1..=MAX_COLS).contains(&self.cols) && (1..=MAX_ROWS).contains(&self.rows)
    }
}

/// What to start when an attach finds no terminal by that id.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Open {
    /// Typed into the new shell once it starts, as if the user had (a project's script, say).
    /// The shell stays when it ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    Running,
    /// The shell ended. `code` is its exit code, `None` when a signal ended it.
    Exited {
        code: Option<i32>,
    },
}

/// One terminal, as the satellite reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerminalInfo {
    pub thread: ThreadId,
    pub id: TerminalId,
    /// What a tab shows: the command it was opened with, else the shell's name.
    pub label: String,
    /// The folder it started in: the thread's workspace.
    pub cwd: String,
    pub size: Size,
    pub status: Status,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    pub created_at: Millis,
}

/// What the satellite sends on a terminal's lane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Frame {
    /// Output bytes, the next ones after everything sent before.
    Output(Vec<u8>),
    /// Clear the screen and start over: what follows is the history from offset `from`, the
    /// oldest byte kept. `preamble` is fed first, and counts toward no offset: the escape
    /// sequences that restore the modes trimmed output had set (the alternate screen, say). Every
    /// full replay starts with one, also when an app fell further behind than the history reaches.
    Reset { from: u64, preamble: Vec<u8> },
    /// The shell ended. Nothing follows; the satellite ends its side of the lane.
    Exited { code: Option<i32> },
    /// Another app resized the terminal.
    Resized(Size),
    /// The terminal was closed (by an app, or its thread was deleted). Nothing follows.
    Closed,
}

const OUTPUT: u8 = 0;
const RESET: u8 = 1;
const EXITED: u8 = 2;
const RESIZED: u8 = 3;
const CLOSED: u8 = 4;

impl Frame {
    /// Appends this frame to `out`: a kind byte, the payload's length (u32, little-endian), then
    /// the payload.
    pub fn encode(&self, out: &mut Vec<u8>) {
        let (kind, payload): (u8, std::borrow::Cow<'_, [u8]>) = match self {
            Frame::Output(bytes) => (OUTPUT, bytes.as_slice().into()),
            Frame::Reset { from, preamble } => {
                let mut payload = from.to_le_bytes().to_vec();
                payload.extend_from_slice(preamble);
                (RESET, payload.into())
            }
            Frame::Exited { code } => {
                let mut payload = vec![u8::from(code.is_some())];
                payload.extend_from_slice(&code.unwrap_or(0).to_le_bytes());
                (EXITED, payload.into())
            }
            Frame::Resized(size) => {
                let mut payload = size.cols.to_le_bytes().to_vec();
                payload.extend_from_slice(&size.rows.to_le_bytes());
                (RESIZED, payload.into())
            }
            Frame::Closed => (CLOSED, Vec::new().into()),
        };
        out.push(kind);
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&payload);
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        self.encode(&mut out);
        out
    }
}

/// Reassembles [`Frame`]s from lane chunks, which may split a frame anywhere.
#[derive(Debug, Default)]
pub struct Decoder {
    buf: Vec<u8>,
    at: usize,
}

impl Decoder {
    pub fn push(&mut self, chunk: &[u8]) {
        if self.at > 0 && self.at == self.buf.len() {
            self.buf.clear();
            self.at = 0;
        }
        self.buf.extend_from_slice(chunk);
    }

    /// The next whole frame, `Ok(None)` until one has arrived, or why the bytes aren't frames.
    pub fn next_frame(&mut self) -> Result<Option<Frame>, String> {
        let rest = &self.buf[self.at..];
        if rest.len() < 5 {
            return Ok(None);
        }
        let len = u32::from_le_bytes(rest[1..5].try_into().expect("four bytes")) as usize;
        if len > MAX_FRAME {
            return Err(format!("a terminal frame of {len} bytes is over the limit"));
        }
        if rest.len() < 5 + len {
            return Ok(None);
        }
        let payload = &rest[5..5 + len];
        let frame = match (rest[0], len) {
            (OUTPUT, _) => Frame::Output(payload.to_vec()),
            (RESET, 8..) => Frame::Reset {
                from: u64::from_le_bytes(payload[..8].try_into().expect("eight bytes")),
                preamble: payload[8..].to_vec(),
            },
            (EXITED, 5) => {
                let code = i32::from_le_bytes(payload[1..5].try_into().expect("four bytes"));
                Frame::Exited {
                    code: (payload[0] == 1).then_some(code),
                }
            }
            (RESIZED, 4) => Frame::Resized(Size {
                cols: u16::from_le_bytes([payload[0], payload[1]]),
                rows: u16::from_le_bytes([payload[2], payload[3]]),
            }),
            (CLOSED, 0) => Frame::Closed,
            (kind, len) => return Err(format!("unknown terminal frame {kind} of {len} bytes")),
        };
        self.at += 5 + len;
        if self.at == self.buf.len() {
            self.buf.clear();
            self.at = 0;
        } else if self.at > 64 * 1024 && self.at * 2 > self.buf.len() {
            self.buf.drain(..self.at);
            self.at = 0;
        }
        Ok(Some(frame))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_short_and_plain() {
        assert!(TerminalId::parse("term-1").is_some());
        assert!(TerminalId::parse("a.b_c-9").is_some());
        assert!(TerminalId::parse("").is_none());
        assert!(TerminalId::parse("../x").is_none());
        assert!(TerminalId::parse("a b").is_none());
        assert!(TerminalId::parse(&"x".repeat(MAX_ID + 1)).is_none());
        assert!(serde_json::from_str::<TerminalId>("\"a/b\"").is_err());
    }

    #[test]
    fn sizes_are_bounded() {
        assert!(Size::new(80, 24).valid());
        assert!(!Size::new(0, 24).valid());
        assert!(!Size::new(80, 0).valid());
        assert!(!Size::new(MAX_COLS + 1, 24).valid());
        assert!(!Size::new(80, MAX_ROWS + 1).valid());
    }

    #[test]
    fn frames_survive_any_split() {
        let frames = vec![
            Frame::Output(b"hello \x1b[31mred\x1b[0m\r\n".to_vec()),
            Frame::Reset {
                from: 1 << 40,
                preamble: b"\x1b[?1049h".to_vec(),
            },
            Frame::Reset {
                from: 0,
                preamble: Vec::new(),
            },
            Frame::Resized(Size::new(120, 40)),
            Frame::Output(Vec::new()),
            Frame::Exited { code: Some(-2) },
            Frame::Exited { code: None },
            Frame::Closed,
        ];
        let mut bytes = Vec::new();
        for frame in &frames {
            frame.encode(&mut bytes);
        }
        for step in [1, 2, 3, 7, bytes.len()] {
            let mut decoder = Decoder::default();
            let mut out = Vec::new();
            for chunk in bytes.chunks(step) {
                decoder.push(chunk);
                while let Some(frame) = decoder.next_frame().unwrap() {
                    out.push(frame);
                }
            }
            assert_eq!(out, frames, "split every {step} bytes");
        }
    }

    #[test]
    fn bad_frames_are_refused() {
        let mut decoder = Decoder::default();
        decoder.push(&[9, 0, 0, 0, 0]);
        assert!(decoder.next_frame().is_err());
        let mut decoder = Decoder::default();
        decoder.push(&[OUTPUT, 0xff, 0xff, 0xff, 0x7f]);
        assert!(decoder.next_frame().is_err(), "oversized");
        let mut decoder = Decoder::default();
        decoder.push(&[RESET, 1, 0, 0, 0, 0]);
        assert!(decoder.next_frame().is_err(), "a reset needs its offset");
    }

    #[test]
    fn infos_round_trip() {
        let info = TerminalInfo {
            thread: "t1".into(),
            id: TerminalId::parse("term-1").unwrap(),
            label: "zsh".into(),
            cwd: "/src/app".into(),
            size: Size::new(80, 24),
            status: Status::Exited { code: Some(0) },
            command: None,
            created_at: 5,
        };
        let json = serde_json::to_string(&info).unwrap();
        assert_eq!(
            json,
            r#"{"thread":"t1","id":"term-1","label":"zsh","cwd":"/src/app","size":{"cols":80,"rows":24},"status":{"state":"exited","code":0},"created_at":5}"#
        );
        assert_eq!(serde_json::from_str::<TerminalInfo>(&json).unwrap(), info);
    }
}
