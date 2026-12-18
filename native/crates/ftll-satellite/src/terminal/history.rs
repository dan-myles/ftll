//! A terminal's output, bounded: the newest lines up to a line count and a byte count.
//!
//! Every byte keeps its offset from the terminal's start, so an app that read up to an offset
//! gets only what came after it. Trimming cuts after a newline where it can, so a replay starts
//! on a fresh line and outside any escape sequence. What is cut still passes through a VT parser
//! here, which remembers the modes it set (the alternate screen, bracketed paste, application
//! cursor keys, mouse reporting); a replay from the cut starts with a preamble that sets them
//! again, so a full-screen program replays onto the right screen.

use std::collections::VecDeque;

/// Terminal modes that outlive the bytes that set them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Modes {
    pub alt_screen: bool,
    pub bracketed_paste: bool,
    pub app_cursor: bool,
    pub app_keypad: bool,
    pub cursor_hidden: bool,
    /// The mouse tracking mode set (1000, 1002 or 1003), if any.
    pub mouse: Option<u16>,
    pub mouse_sgr: bool,
    pub focus_events: bool,
}

impl Modes {
    /// The escape sequences that put a fresh terminal in these modes.
    pub fn preamble(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let mut set = |on: bool, mode: u16| {
            if on {
                out.extend_from_slice(format!("\x1b[?{mode}h").as_bytes());
            }
        };
        set(self.alt_screen, 1049);
        set(self.bracketed_paste, 2004);
        set(self.app_cursor, 1);
        set(self.mouse_sgr, 1006);
        set(self.focus_events, 1004);
        if let Some(mouse) = self.mouse {
            set(true, mouse);
        }
        if self.cursor_hidden {
            out.extend_from_slice(b"\x1b[?25l");
        }
        if self.app_keypad {
            out.extend_from_slice(b"\x1b=");
        }
        out
    }

    fn private(&mut self, mode: u16, on: bool) {
        match mode {
            47 | 1047 | 1049 => self.alt_screen = on,
            2004 => self.bracketed_paste = on,
            1 => self.app_cursor = on,
            25 => self.cursor_hidden = !on,
            1000 | 1002 | 1003 => {
                if on {
                    self.mouse = Some(mode);
                } else if self.mouse == Some(mode) {
                    self.mouse = None;
                }
            }
            1006 => self.mouse_sgr = on,
            1004 => self.focus_events = on,
            _ => {}
        }
    }
}

impl vte::Perform for Modes {
    fn csi_dispatch(&mut self, params: &vte::Params, intermediates: &[u8], ignore: bool, action: char) {
        if ignore || intermediates != b"?" || !matches!(action, 'h' | 'l') {
            return;
        }
        for param in params {
            if let Some(&mode) = param.first() {
                self.private(mode, action == 'h');
            }
        }
    }

    fn esc_dispatch(&mut self, intermediates: &[u8], _ignore: bool, byte: u8) {
        match (intermediates, byte) {
            ([], b'=') => self.app_keypad = true,
            ([], b'>') => self.app_keypad = false,
            // RIS: a full reset.
            ([], b'c') => *self = Modes::default(),
            _ => {}
        }
    }
}

pub struct History {
    buf: VecDeque<u8>,
    /// The offset of `buf[0]`.
    start: u64,
    /// Offsets of every newline in `buf`, oldest first.
    newlines: VecDeque<u64>,
    max_bytes: usize,
    max_lines: usize,
    /// The modes as of `start`: what the trimmed bytes set.
    modes: Modes,
    parser: vte::Parser,
}

impl History {
    pub fn new(max_bytes: usize, max_lines: usize) -> Self {
        Self {
            buf: VecDeque::new(),
            start: 0,
            newlines: VecDeque::new(),
            max_bytes: max_bytes.max(1),
            max_lines,
            modes: Modes::default(),
            parser: vte::Parser::new(),
        }
    }

    /// The oldest offset kept.
    pub fn start(&self) -> u64 {
        self.start
    }

    /// The offset after the newest byte.
    pub fn end(&self) -> u64 {
        self.start + self.buf.len() as u64
    }

    /// The modes in force where the history starts.
    pub fn modes(&self) -> Modes {
        self.modes
    }

    pub fn push(&mut self, bytes: &[u8]) {
        let base = self.end();
        for (i, &b) in bytes.iter().enumerate() {
            if b == b'\n' {
                self.newlines.push_back(base + i as u64);
            }
        }
        self.buf.extend(bytes);
        self.trim();
    }

    fn trim(&mut self) {
        let mut cut = self.start;
        // Keep at most `max_lines` whole lines before the one being written.
        if self.newlines.len() > self.max_lines {
            cut = cut.max(self.newlines[self.newlines.len() - self.max_lines - 1] + 1);
        }
        if self.end() - cut > self.max_bytes as u64 {
            let least = self.end() - self.max_bytes as u64;
            // The first line start at or after `least`; inside one long line, the first
            // character boundary.
            let at = self.newlines.partition_point(|&n| n + 1 < least);
            cut = match self.newlines.get(at) {
                Some(&newline) => newline + 1,
                None => {
                    let mut at = least;
                    while at < self.end() && self.buf[(at - self.start) as usize] & 0xC0 == 0x80 {
                        at += 1;
                    }
                    at
                }
            };
        }
        if cut > self.start {
            self.drop_front((cut - self.start) as usize);
        }
    }

    fn drop_front(&mut self, n: usize) {
        let dropped: Vec<u8> = self.buf.drain(..n).collect();
        self.parser.advance(&mut self.modes, &dropped);
        self.start += n as u64;
        while self.newlines.front().is_some_and(|&at| at < self.start) {
            self.newlines.pop_front();
        }
    }

    /// Up to `max` bytes from offset `from`, or `None` once `from` is no longer kept (or is past
    /// the end).
    pub fn read(&self, from: u64, max: usize) -> Option<Vec<u8>> {
        if from < self.start || from > self.end() {
            return None;
        }
        let at = (from - self.start) as usize;
        let n = (self.buf.len() - at).min(max);
        Some(self.buf.range(at..at + n).copied().collect())
    }
}
