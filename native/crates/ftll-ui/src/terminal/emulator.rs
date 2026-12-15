//! The VT emulator: `alacritty_terminal`'s grid and parser, and what the view reads from it.
//!
//! `alacritty_terminal` rather than `vte` alone: it is the parser (`vte`) plus everything a
//! terminal needs on top of it, tested by Alacritty's users for years: the grid with its
//! scrollback ring, wide characters, reflow when the width changes, the alternate screen,
//! modes (bracketed paste, application cursor keys, mouse reporting), cursor shapes, selection
//! by character, word and line, and per-line damage. Its PTY and event loop go unused: bytes
//! arrive from the satellite.
//!
//! The view never walks the scrollback. [`Emulator::damage`] names the viewport rows that
//! changed since the last look, and [`Emulator::row`] turns one viewport row into [`Row`]: text
//! runs of one style each, placed by column, and background fills.

use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color as VtColor, CursorShape, NamedColor, Processor};
use ftll_protocol::terminal::{HISTORY_LINES, Size, TerminalInfo};

/// A colour as the program asked for it; the view resolves it against the theme's palette, so a
/// change of appearance needs no new parse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Ink {
    Fg,
    Bg,
    /// One of the 256-colour palette (0 to 15 are the theme's ANSI colours).
    Index(u8),
    Rgb(u8, u8, u8),
}

/// Text of one style, from column `col`, `cols` cells wide.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Run {
    pub col: u16,
    pub cols: u16,
    pub text: String,
    pub fg: Ink,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub dim: bool,
}

/// A background other than the terminal's own, over `cols` cells from `col`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Fill {
    pub col: u16,
    pub cols: u16,
    pub bg: Ink,
}

/// One viewport row, ready to draw.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Row {
    pub runs: Vec<Run>,
    pub fills: Vec<Fill>,
    /// Covers everything the row draws: two rows with equal hashes look the same.
    pub hash: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shape {
    Block,
    Beam,
    Underline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Cursor {
    pub row: u16,
    pub col: u16,
    pub shape: Shape,
    /// Two cells wide: on a wide character.
    pub wide: bool,
}

/// How the program wants the mouse reported, if at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mouse {
    /// Presses and releases.
    Click,
    /// And motion with a button down.
    Drag,
    /// And all motion.
    Motion,
}

/// The modes input encoding depends on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Modes {
    pub app_cursor: bool,
    pub app_keypad: bool,
    pub bracketed_paste: bool,
    pub mouse: Option<Mouse>,
    pub sgr_mouse: bool,
    pub alt_screen: bool,
    pub alternate_scroll: bool,
    pub focus_events: bool,
}

/// Which viewport rows changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Damage {
    All,
    Rows(Vec<usize>),
}

/// Where the terminal is, from the app's side.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub enum Status {
    #[default]
    Starting,
    Running,
    /// The link dropped; it attaches again on the next one.
    Detached,
    Exited(Option<i32>),
    Closed,
    Failed(String),
}

/// What the parser asked of the app while it ran.
#[derive(Default)]
struct Asked {
    /// Bytes to send back to the program (answers to status and cursor reports).
    replies: Vec<u8>,
    title: Option<Option<String>>,
}

#[derive(Clone)]
struct Listener(Arc<Mutex<Asked>>);

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        let mut asked = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match event {
            Event::PtyWrite(text) => asked.replies.extend_from_slice(text.as_bytes()),
            Event::Title(title) => asked.title = Some(Some(title)),
            Event::ResetTitle => asked.title = Some(None),
            // OSC 52 clipboard writes and reads, colour queries and the rest: not from a
            // program on another machine.
            _ => {}
        }
    }
}

struct Dims(Size);

impl Dimensions for Dims {
    fn total_lines(&self) -> usize {
        self.0.rows as usize
    }

    fn screen_lines(&self) -> usize {
        self.0.rows as usize
    }

    fn columns(&self) -> usize {
        self.0.cols as usize
    }
}

pub struct Emulator {
    term: Term<Listener>,
    parser: Processor,
    asked: Arc<Mutex<Asked>>,
    size: Size,
    pub status: Status,
    pub info: Option<TerminalInfo>,
    pub title: Option<String>,
    /// Bumped by everything the view draws that damage doesn't cover: a reset, a status.
    pub revision: u64,
}

fn config() -> Config {
    Config {
        scrolling_history: HISTORY_LINES,
        ..Config::default()
    }
}

impl Emulator {
    pub fn new(size: Size) -> Self {
        let size = clamp(size);
        let asked = Arc::new(Mutex::new(Asked::default()));
        Self {
            term: Term::new(config(), &Dims(size), Listener(asked.clone())),
            parser: Processor::new(),
            asked,
            size,
            status: Status::Starting,
            info: None,
            title: None,
            revision: 0,
        }
    }

    pub fn size(&self) -> Size {
        self.size
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.term, bytes);
        let mut asked = self
            .asked
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(title) = asked.title.take() {
            self.title = title;
            self.revision += 1;
        }
    }

    /// Starts over with an empty screen and scrollback, at the same size.
    pub fn reset(&mut self) {
        self.term = Term::new(config(), &Dims(self.size), Listener(self.asked.clone()));
        self.parser = Processor::new();
        self.title = None;
        self.revision += 1;
    }

    /// Resizes the grid (reflowing wrapped lines). True when the size changed.
    pub fn resize(&mut self, size: Size) -> bool {
        let size = clamp(size);
        if size == self.size {
            return false;
        }
        self.size = size;
        self.term.resize(Dims(size));
        self.revision += 1;
        true
    }

    /// Bytes the program asked to have sent back to it.
    pub fn take_replies(&mut self) -> Vec<u8> {
        std::mem::take(
            &mut self
                .asked
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .replies,
        )
    }

    /// The rows changed since the last call.
    pub fn damage(&mut self) -> Damage {
        let damage = match self.term.damage() {
            alacritty_terminal::term::TermDamage::Full => Damage::All,
            alacritty_terminal::term::TermDamage::Partial(lines) => {
                Damage::Rows(lines.map(|line| line.line).collect())
            }
        };
        self.term.reset_damage();
        damage
    }

    pub fn modes(&self) -> Modes {
        let mode = *self.term.mode();
        let mouse = if mode.contains(TermMode::MOUSE_MOTION) {
            Some(Mouse::Motion)
        } else if mode.contains(TermMode::MOUSE_DRAG) {
            Some(Mouse::Drag)
        } else if mode.contains(TermMode::MOUSE_REPORT_CLICK) {
            Some(Mouse::Click)
        } else {
            None
        };
        Modes {
            app_cursor: mode.contains(TermMode::APP_CURSOR),
            app_keypad: mode.contains(TermMode::APP_KEYPAD),
            bracketed_paste: mode.contains(TermMode::BRACKETED_PASTE),
            mouse,
            sgr_mouse: mode.contains(TermMode::SGR_MOUSE),
            alt_screen: mode.contains(TermMode::ALT_SCREEN),
            alternate_scroll: mode.contains(TermMode::ALTERNATE_SCROLL),
            focus_events: mode.contains(TermMode::FOCUS_IN_OUT),
        }
    }

    /// How far the view is scrolled back into history, in lines.
    pub fn offset(&self) -> usize {
        self.term.grid().display_offset()
    }

    /// Scrolls the view `lines` into history (negative: toward the present).
    pub fn scroll(&mut self, lines: i32) {
        if lines != 0 {
            self.term.scroll_display(Scroll::Delta(lines));
        }
    }

    pub fn scroll_to_bottom(&mut self) {
        if self.offset() != 0 {
            self.term.scroll_display(Scroll::Bottom);
        }
    }

    pub fn cursor(&self) -> Option<Cursor> {
        let content = self.term.renderable_content();
        let cursor = content.cursor;
        let shape = match cursor.shape {
            CursorShape::Hidden => return None,
            CursorShape::Beam => Shape::Beam,
            CursorShape::Underline => Shape::Underline,
            CursorShape::Block | CursorShape::HollowBlock => Shape::Block,
        };
        let row = cursor.point.line.0 + content.display_offset as i32;
        if row < 0 || row >= self.size.rows as i32 {
            return None;
        }
        let wide = self.term.grid()[cursor.point].flags.contains(Flags::WIDE_CHAR);
        Some(Cursor {
            row: row as u16,
            col: cursor.point.column.0 as u16,
            shape,
            wide,
        })
    }

    fn point(&self, row: usize, col: usize) -> Point {
        let line = row as i32 - self.offset() as i32;
        Point::new(Line(line), Column(col.min(self.size.cols as usize - 1)))
    }

    /// Starts a selection at viewport cell (`row`, `col`): `clicks` 1 by character, 2 by word,
    /// 3 by line. `right` when the press fell on the cell's right half.
    pub fn select(&mut self, row: usize, col: usize, right: bool, clicks: u32) {
        let kind = match clicks {
            0 | 1 => SelectionType::Simple,
            2 => SelectionType::Semantic,
            _ => SelectionType::Lines,
        };
        let side = if right { Side::Right } else { Side::Left };
        self.term.selection = Some(Selection::new(kind, self.point(row, col), side));
    }

    /// Moves the selection's moving end to viewport cell (`row`, `col`).
    pub fn extend(&mut self, row: usize, col: usize, right: bool) {
        let point = self.point(row, col);
        if let Some(selection) = self.term.selection.as_mut() {
            selection.update(point, if right { Side::Right } else { Side::Left });
        }
    }

    pub fn clear_selection(&mut self) {
        self.term.selection = None;
    }

    pub fn has_selection(&self) -> bool {
        self.term
            .selection
            .as_ref()
            .is_some_and(|selection| !selection.is_empty())
    }

    pub fn selection_text(&self) -> Option<String> {
        let text = self.term.selection_to_string()?;
        let text = text.strip_suffix('\n').unwrap_or(&text);
        (!text.is_empty()).then(|| text.to_owned())
    }

    /// The selection on screen, as (row, first column, last column) per viewport row.
    pub fn selection_spans(&self) -> Vec<(u16, u16, u16)> {
        let Some(range) = self.term.selection.as_ref().and_then(|s| s.to_range(&self.term)) else {
            return Vec::new();
        };
        let offset = self.offset() as i32;
        let last = self.size.cols.saturating_sub(1);
        let mut spans = Vec::new();
        for line in range.start.line.0..=range.end.line.0 {
            let row = line + offset;
            if row < 0 || row >= self.size.rows as i32 {
                continue;
            }
            let (from, to) = if range.is_block {
                (range.start.column.0 as u16, range.end.column.0 as u16)
            } else {
                let from = if line == range.start.line.0 {
                    range.start.column.0 as u16
                } else {
                    0
                };
                let to = if line == range.end.line.0 {
                    range.end.column.0 as u16
                } else {
                    last
                };
                (from, to)
            };
            spans.push((row as u16, from, to.min(last)));
        }
        spans
    }

    /// Viewport row `row`, as runs and fills.
    pub fn row(&self, row: usize) -> Row {
        let grid = self.term.grid();
        let line = Line(row as i32 - self.offset() as i32);
        let cells = &grid[line];
        let cols = self.size.cols as usize;
        let mut runs: Vec<Run> = Vec::new();
        let mut fills: Vec<Fill> = Vec::new();
        let mut wide_before = false;
        for c in 0..cols {
            let cell = &cells[Column(c)];
            if cell
                .flags
                .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
            {
                continue;
            }
            let (mut fg, fg_dim) = ink(cell.fg);
            let (mut bg, _) = ink(cell.bg);
            if cell.flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if cell.flags.contains(Flags::HIDDEN) {
                fg = bg;
            }
            let wide = cell.flags.contains(Flags::WIDE_CHAR);
            let width: u16 = if wide { 2 } else { 1 };
            let col = c as u16;
            if bg != Ink::Bg {
                match fills.last_mut() {
                    Some(fill) if fill.bg == bg && fill.col + fill.cols == col => fill.cols += width,
                    _ => fills.push(Fill { col, cols: width, bg }),
                }
            }
            let style = Run {
                col,
                cols: width,
                text: String::new(),
                fg,
                bold: cell.flags.contains(Flags::BOLD),
                italic: cell.flags.contains(Flags::ITALIC),
                underline: cell.flags.intersects(Flags::ALL_UNDERLINES),
                strike: cell.flags.contains(Flags::STRIKEOUT),
                dim: fg_dim || cell.flags.contains(Flags::DIM),
            };
            let joins = runs.last().is_some_and(|last| {
                !wide && !wide_before && last.col + last.cols == col && same_style(last, &style)
            });
            if !joins {
                runs.push(style);
            }
            let run = runs.last_mut().expect("a run");
            if joins {
                run.cols += width;
            }
            run.text.push(if cell.c == '\0' || cell.c == '\t' {
                ' '
            } else {
                cell.c
            });
            if let Some(marks) = cell.zerowidth() {
                run.text.extend(marks.iter());
            }
            wide_before = wide;
        }
        // Blanks at a run's ends draw nothing unless underlined or struck: the run starts at its
        // first mark and ends at its last.
        runs.retain_mut(|run| {
            if run.underline || run.strike {
                return true;
            }
            let lead = run.text.len() - run.text.trim_start_matches(' ').len();
            let kept = run.text.trim_end_matches(' ').len();
            if kept <= lead {
                return false;
            }
            let trail = run.text.len() - kept;
            run.text = run.text[lead..kept].to_owned();
            run.col += lead as u16;
            run.cols -= (lead + trail) as u16;
            true
        });
        let mut h = std::collections::hash_map::DefaultHasher::new();
        runs.hash(&mut h);
        fills.hash(&mut h);
        Row {
            runs,
            fills,
            hash: h.finish(),
        }
    }

    /// The viewport as plain text, one line per row with trailing blanks trimmed. For tests.
    pub fn screen_text(&self) -> String {
        (0..self.size.rows as usize)
            .map(|row| {
                let mut line = String::new();
                for run in self.row(row).runs {
                    while line.chars().count() < run.col as usize {
                        line.push(' ');
                    }
                    line.push_str(&run.text);
                }
                line
            })
            .collect::<Vec<_>>()
            .join("\n")
            .trim_end()
            .to_owned()
    }
}

fn same_style(a: &Run, b: &Run) -> bool {
    (a.fg, a.bold, a.italic, a.underline, a.strike, a.dim)
        == (b.fg, b.bold, b.italic, b.underline, b.strike, b.dim)
}

fn clamp(size: Size) -> Size {
    Size::new(
        size.cols.clamp(2, ftll_protocol::terminal::MAX_COLS),
        size.rows.clamp(1, ftll_protocol::terminal::MAX_ROWS),
    )
}

/// A cell colour as an [`Ink`], and whether it asked to be dim.
fn ink(color: VtColor) -> (Ink, bool) {
    match color {
        VtColor::Spec(rgb) => (Ink::Rgb(rgb.r, rgb.g, rgb.b), false),
        VtColor::Indexed(i) => (Ink::Index(i), false),
        VtColor::Named(named) => match named {
            NamedColor::Foreground | NamedColor::BrightForeground | NamedColor::Cursor => (Ink::Fg, false),
            NamedColor::DimForeground => (Ink::Fg, true),
            NamedColor::Background => (Ink::Bg, false),
            NamedColor::DimBlack => (Ink::Index(0), true),
            NamedColor::DimRed => (Ink::Index(1), true),
            NamedColor::DimGreen => (Ink::Index(2), true),
            NamedColor::DimYellow => (Ink::Index(3), true),
            NamedColor::DimBlue => (Ink::Index(4), true),
            NamedColor::DimMagenta => (Ink::Index(5), true),
            NamedColor::DimCyan => (Ink::Index(6), true),
            NamedColor::DimWhite => (Ink::Index(7), true),
            other => (Ink::Index((other as usize).min(15) as u8), false),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn emu(cols: u16, rows: u16) -> Emulator {
        Emulator::new(Size::new(cols, rows))
    }

    #[test]
    fn text_lands_in_rows_by_column() {
        let mut e = emu(20, 3);
        e.feed(b"hello\r\n  world");
        assert_eq!(e.screen_text(), "hello\n  world");
        let row = e.row(1);
        assert_eq!(row.runs.len(), 1);
        assert_eq!((row.runs[0].col, row.runs[0].cols), (2, 5));
    }

    #[test]
    fn styles_split_runs_and_colours_resolve_later() {
        let mut e = emu(40, 2);
        e.feed(b"\x1b[1;31mbold red\x1b[0m \x1b[38;5;208mo\x1b[38;2;1;2;3mt\x1b[3;4mx\x1b[0m");
        let runs = e.row(0).runs;
        assert_eq!(runs[0].text, "bold red");
        assert!(runs[0].bold);
        assert_eq!(runs[0].fg, Ink::Index(1));
        assert_eq!(runs[1].fg, Ink::Index(208));
        assert_eq!(runs[2].fg, Ink::Rgb(1, 2, 3));
        assert!(runs[3].italic && runs[3].underline);
    }

    #[test]
    fn backgrounds_and_inverse_become_fills() {
        let mut e = emu(20, 2);
        e.feed(b"\x1b[42m  \x1b[0m \x1b[7minv\x1b[0m");
        let row = e.row(0);
        assert_eq!(
            row.fills,
            vec![
                Fill {
                    col: 0,
                    cols: 2,
                    bg: Ink::Index(2)
                },
                Fill {
                    col: 3,
                    cols: 3,
                    bg: Ink::Fg
                },
            ]
        );
        assert_eq!(
            row.runs.last().unwrap().fg,
            Ink::Bg,
            "inverse text takes the ground colour"
        );
    }

    #[test]
    fn wide_characters_take_two_cells_and_their_own_run() {
        let mut e = emu(20, 2);
        e.feed("a漢b".as_bytes());
        let runs = e.row(0).runs;
        let placed: Vec<(u16, u16, &str)> = runs.iter().map(|r| (r.col, r.cols, r.text.as_str())).collect();
        assert_eq!(placed, vec![(0, 1, "a"), (1, 2, "漢"), (3, 1, "b")]);
    }

    #[test]
    fn damage_names_only_changed_rows() {
        let mut e = emu(20, 5);
        assert_eq!(e.damage(), Damage::All, "everything, at first");
        e.feed(b"\x1b[3;1Hx");
        let Damage::Rows(rows) = e.damage() else {
            panic!("partial")
        };
        assert!(rows.contains(&2), "{rows:?}");
        assert!(!rows.contains(&4), "{rows:?}");
        assert_eq!(
            e.damage(),
            Damage::Rows(vec![2]),
            "the cursor's row only, once quiet"
        );
    }

    #[test]
    fn scrollback_scrolls_and_the_view_reads_only_the_viewport() {
        let mut e = emu(10, 3);
        for i in 0..50 {
            e.feed(format!("{i}\r\n").as_bytes());
        }
        assert_eq!(e.screen_text(), "48\n49");
        e.scroll(10);
        assert_eq!(e.offset(), 10);
        assert!(e.screen_text().starts_with("38"), "{}", e.screen_text());
        assert_eq!(e.cursor(), None, "the cursor is below the view");
        e.scroll_to_bottom();
        assert_eq!(e.offset(), 0);
    }

    #[test]
    fn modes_and_cursor_shapes_follow_the_program() {
        let mut e = emu(20, 3);
        e.feed(b"\x1b[?1h\x1b[?2004h\x1b[?1002h\x1b[?1006h\x1b[?1049h\x1b[6 q");
        let m = e.modes();
        assert!(m.app_cursor && m.bracketed_paste && m.sgr_mouse && m.alt_screen);
        assert_eq!(m.mouse, Some(Mouse::Drag));
        assert_eq!(e.cursor().unwrap().shape, Shape::Beam);
        e.feed(b"\x1b[?25l");
        assert_eq!(e.cursor(), None);
    }

    #[test]
    fn selections_copy_by_character_word_and_line() {
        let mut e = emu(30, 3);
        e.feed(b"one two three\r\nfour five");
        e.select(0, 4, false, 1);
        e.extend(0, 6, true);
        assert_eq!(e.selection_text().as_deref(), Some("two"));
        assert_eq!(e.selection_spans(), vec![(0, 4, 6)]);
        e.select(1, 6, false, 2);
        assert_eq!(e.selection_text().as_deref(), Some("five"));
        e.select(0, 0, false, 3);
        e.extend(1, 0, false);
        assert_eq!(e.selection_text().as_deref(), Some("one two three\nfour five"));
        e.clear_selection();
        assert!(!e.has_selection());
    }

    #[test]
    fn status_reports_are_answered() {
        let mut e = emu(20, 5);
        e.feed(b"ab\x1b[6n");
        assert_eq!(e.take_replies(), b"\x1b[1;3R");
        e.feed(b"\x1b]0;my title\x07");
        assert_eq!(e.title.as_deref(), Some("my title"));
    }

    #[test]
    fn a_resize_reflows_and_a_reset_clears() {
        let mut e = emu(10, 3);
        e.feed(b"0123456789abc");
        assert!(e.resize(Size::new(20, 3)));
        assert_eq!(e.screen_text(), "0123456789abc");
        assert!(!e.resize(Size::new(20, 3)));
        e.reset();
        assert_eq!(e.screen_text(), "");
    }
}
