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

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    /// Lines kept: newlines, plus the line being written.
    pub fn lines(&self) -> usize {
        self.newlines.len() + 1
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

#[cfg(test)]
mod tests {
    use super::*;

    fn all(h: &History) -> Vec<u8> {
        h.read(h.start(), usize::MAX).unwrap()
    }

    #[test]
    fn offsets_resume_where_a_reader_left_off() {
        let mut h = History::new(1024, 100);
        h.push(b"one\n");
        h.push(b"two\n");
        assert_eq!((h.start(), h.end()), (0, 8));
        assert_eq!(h.read(4, 100).unwrap(), b"two\n");
        assert_eq!(h.read(8, 100).unwrap(), b"");
        assert_eq!(h.read(2, 3).unwrap(), b"e\nt");
        assert!(h.read(9, 1).is_none(), "past the end");
    }

    #[test]
    fn lines_are_bounded() {
        let mut h = History::new(1 << 20, 3);
        for i in 0..10 {
            h.push(format!("line {i}\n").as_bytes());
        }
        h.push(b"partial");
        assert_eq!(all(&h), b"line 7\nline 8\nline 9\npartial");
        assert_eq!(h.lines(), 4);
        assert!(h.read(0, 1).is_none(), "the first lines are gone");
        assert_eq!(h.end(), 10 * 7 + 7);
    }

    #[test]
    fn bytes_are_bounded_at_a_line_start() {
        let mut h = History::new(20, 1000);
        h.push(b"aaaaaaaaaa\nbbbbbbbbbb\ncccc");
        // 26 bytes over a 20 byte budget: the cut moves past the first newline.
        assert_eq!(all(&h), b"bbbbbbbbbb\ncccc");
        assert!(h.len() <= 20);
    }

    #[test]
    fn a_line_longer_than_the_budget_is_cut_at_a_character() {
        let mut h = History::new(7, 1000);
        h.push("ééééééé".as_bytes());
        let kept = all(&h);
        assert!(kept.len() <= 7);
        assert!(std::str::from_utf8(&kept).is_ok(), "cut on a character boundary");
    }

    #[test]
    fn a_flood_stays_within_both_bounds() {
        let mut h = History::new(8 * 1024, 50);
        for _ in 0..10_000 {
            h.push(b"y\ny\ny\ny\n");
        }
        assert!(h.len() <= 8 * 1024);
        assert!(h.lines() <= 51);
        assert_eq!(h.end(), 10_000 * 8);
    }

    #[test]
    fn modes_set_by_trimmed_bytes_come_back_in_the_preamble() {
        let mut h = History::new(1 << 20, 2);
        h.push(b"\x1b[?1049h\x1b[?2004h\x1b[?1h\x1b=\x1b[?25l\x1b[?1002h\x1b[?1006h\n");
        assert_eq!(h.modes(), Modes::default(), "nothing trimmed yet");
        h.push(b"a\nb\nc\n");
        let modes = h.modes();
        assert!(modes.alt_screen && modes.bracketed_paste && modes.app_cursor && modes.app_keypad);
        assert!(modes.cursor_hidden && modes.mouse_sgr);
        assert_eq!(modes.mouse, Some(1002));
        let preamble = String::from_utf8(modes.preamble()).unwrap();
        for part in [
            "\x1b[?1049h",
            "\x1b[?2004h",
            "\x1b[?1h",
            "\x1b[?1002h",
            "\x1b[?25l",
            "\x1b=",
        ] {
            assert!(preamble.contains(part), "{part:?} in {preamble:?}");
        }
        // Leaving the alternate screen and a full reset are tracked too.
        h.push(b"\x1b[?1049l\nx\ny\nz\n");
        assert!(!h.modes().alt_screen);
        h.push(b"\x1bc\n1\n2\n3\n");
        assert_eq!(h.modes(), Modes::default());
    }
}
