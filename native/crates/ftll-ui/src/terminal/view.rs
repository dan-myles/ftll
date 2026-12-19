//! The terminal dock: shells, split controls and each pane's cell grid.
//!
//! A pane draws exactly its viewport: one element per row, memoised on the row's hash, so a
//! frame rebuilds only rows whose cells changed, and a row is text runs placed by column on the
//! cell grid (a wide or fallback glyph never shifts the cells after it). Scrollback is the
//! emulator's to page through; nothing here grows with it. The cursor and selection are drawn
//! over the rows. Nothing blinks, so an idle terminal draws no frames.

use crate::i18n::Translate;
use ftll_design::theme::terminal::{self as tokens, Palette};
use ftll_design::theme::{brand, code};
use ftll_protocol::terminal::Size;
use rune::{Chord, ChordKey, ChordMod, Drag, El, Key, KeyEvent, Phase, Tx, WheelEvent, col, el, row};

use super::emulator::{Ink, Mouse, Row, Shape, Status};
use super::keys::{self, Action, Button};
use super::{Dir, Group, Node, Pane, PaneId, TermTab, pane_key};
use crate::app::State;
use crate::theme::parts::{self, Tone};
use crate::theme::{self, Theme, glass, icon, motion, space, text};

/// The most a paste sends.
const MAX_PASTE: usize = 1024 * 1024;

/// The terminal shares the thread's width. Short windows keep the composer
/// and the last lines of the transcript above the shell.
pub fn dock(s: &State, th: &Theme, window: (f32, f32)) -> El {
    let height = (window.1 * 0.4).min(tokens::DOCK_HEIGHT);
    let hide = parts::icon_button(th, &icon::X, th.tr("Hide terminal"))
        .key("terminal-hide")
        .on_press_tx(State::terminal_toggle);
    let dock = col()
        .key("terminal")
        .w_full()
        .h(height)
        .fill(th.base)
        .border_sides(glass::TOP, th.line);
    let group = s.selected.as_ref().and_then(|t| s.terminal.threads.get(t));
    let Some((group, tab)) = group.and_then(|g| Some((g, g.tab()?))) else {
        return dock.child(
            row()
                .w_full()
                .center_y()
                .child(empty(th, group.is_none_or(|g| g.loaded)))
                .child(hide),
        );
    };
    let body = Panes {
        th,
        group,
        tab,
        cell: tokens::cell(th),
        palette: tokens::palette(th),
    };
    let maximized = Node::Leaf(tab.focus);
    let root = if tab.maximized { &maximized } else { &tab.root };
    dock.child(strip(s, th, group, tab, window.0 - s.side_width()).child(hide))
        .child(body.node(root, &mut 0).px(22.).py(10.))
}

fn empty(th: &Theme, loaded: bool) -> El {
    let body = col()
        .key("terminal-empty")
        .w_full()
        .grow(1.0)
        .padding(space::X5)
        .gap(space::X2);
    if !loaded {
        return body.child(text::line(th, th.tr("Starting a terminal"), text::UI).color(th.ink3));
    }
    body.child(text::line(th, th.tr("No terminal"), text::UI_STRONG).color(th.ink))
        .child(
            text::para(
                th,
                th.tr("A terminal opens in this thread's folder, on its machine."),
                text::UI,
            )
            .color(th.ink2),
        )
        .child(
            row().child(
                theme::button(th, "terminal-start", th.tr("New terminal"), Tone::Secondary)
                    .on_press_tx(|s: &mut State, tx: &mut Tx| s.terminal_new(tx)),
            ),
        )
}

/// A pane's name: its shell's title, else what the machine calls it.
fn name(group: &Group, pane: PaneId) -> String {
    let Some(pane) = group.panes.get(&pane) else {
        return "Terminal".into();
    };
    let screen = &pane.session.screen;
    screen
        .title
        .clone()
        .filter(|t| !t.trim().is_empty())
        .or_else(|| Some(screen.label.clone()).filter(|l| !l.is_empty()))
        .unwrap_or_else(|| "Terminal".into())
}

fn shell_label(th: &Theme, label: String, selected: bool) -> El {
    let ink = if selected { th.ink } else { th.ink3 };
    row()
        .center_y()
        .h(tokens::STRIP_HEIGHT)
        .gap(8.)
        .px(8.)
        .max_w(200.)
        .child(icon::small(&icon::TERMINAL, ink))
        .child(
            text::clipped(th, label, tokens::SHELL)
                .shrink()
                .min_w(0.)
                .color(ink),
        )
}

/// Keep the shell actions visible even when the tabs scroll.
fn strip(s: &State, th: &Theme, group: &Group, active: &TermTab, width: f32) -> El {
    let tabs = group.tabs.iter().map(|tab| {
        let id = tab.id;
        let label = name(group, tab.first_visible());
        let selected = id == active.id;
        let button = shell_label(th, label.clone(), selected)
            .key(format!("terminal-tab-{}", id.0))
            .role("tab")
            .label(label)
            .a11y_selected(selected)
            .focusable(true)
            .hit()
            .on_press_tx(move |s: &mut State, tx: &mut Tx| s.terminal_show_tab(id, tx));
        let tab = if selected {
            row()
                .center_y()
                .child(button)
                .child(close(th, tab.first_visible()))
                .border_sides(glass::BOTTOM, th.ink)
        } else {
            motion::hover(button, th.hover)
        };
        motion::screen(tab).frame_motion(motion::SNAP)
    });
    let machine = crate::machines::thread::of_selected(s).filter(|_| width >= 560.);
    row()
        .w_full()
        .h(tokens::STRIP_HEIGHT)
        .px(14.)
        .fill(code::bar(th))
        .border_sides(glass::BOTTOM, th.line)
        .center_y()
        .gap(space::X1)
        .child(
            col()
                .key("terminal-tab-scroll")
                .grow(1.)
                .shrink()
                .w(0.)
                .min_w(0.)
                .h(tokens::STRIP_HEIGHT)
                .scroll_x()
                .child(
                    row()
                        .key("terminal-tabs")
                        .role("tablist")
                        .center_y()
                        .gap(10.)
                        .children(tabs),
                ),
        )
        .children(machine.map(|id| {
            let ink = if crate::machines::is_offline(s, &id) {
                th.ink3
            } else {
                brand::palette(th).sage
            };
            row()
                .center_y()
                .gap(8.)
                .mr(6.)
                .child(el().size(6., 6.).radius(3.).fill(ink))
                .child(
                    text::clipped(th, crate::machines::name_of(s, &id), tokens::SHELL)
                        .max_w(150.)
                        .color(th.ink3),
                )
                .child(el().ml(9.).w(1.).h(16.).fill(th.line))
        }))
        .children(actions(th, group, active))
}

// Keep the button labels and the shortcuts on the same chords. Plain Ctrl belongs to the shell.
const fn primary(letter: char) -> Chord {
    Chord::new(ChordKey::Char(letter)).with(ChordMod::Primary)
}

const fn shortcut(letter: char) -> Chord {
    if cfg!(target_os = "macos") {
        primary(letter)
    } else {
        primary(letter).with(ChordMod::Shift)
    }
}

const BESIDE: Chord = shortcut('d');
const BELOW: Chord = if cfg!(target_os = "macos") {
    BESIDE.with(ChordMod::Shift)
} else {
    shortcut('e')
};
const NEW: Chord = shortcut('t');

fn maximize(th: &Theme, pane: PaneId, maximized: bool) -> El {
    let (glyph, label) = if maximized {
        (&icon::ROWS_2, th.tr("Restore split"))
    } else {
        (&icon::MAXIMIZE_2, th.tr("Maximize terminal"))
    };
    parts::icon_button(th, glyph, label)
        .key(format!("terminal-maximize-{}", pane.0))
        .on_press_tx(move |s: &mut State, tx: &mut Tx| s.terminal_maximize(pane, tx))
}

fn close(th: &Theme, pane: PaneId) -> El {
    parts::icon_button(th, &icon::X, th.tr("Close terminal"))
        .key(format!("terminal-close-{}", pane.0))
        .on_press_tx(move |s: &mut State, tx: &mut Tx| {
            s.terminal_focus(pane);
            s.terminal_close(tx);
        })
}

fn actions(th: &Theme, group: &Group, active: &TermTab) -> Vec<El> {
    let selected = group
        .focused()
        .is_some_and(|p| !p.session.screen.selection.is_empty());
    let mut out = Vec::new();
    if selected {
        out.push(
            parts::icon_button(th, &icon::MESSAGES_SQUARE, th.tr("Add the selection to the chat"))
                .key("terminal-excerpt")
                .on_press_tx(|s: &mut State, tx: &mut Tx| {
                    s.terminal_excerpt();
                    // The question about it goes on in the composer.
                    tx.focus("composer-input", false);
                }),
        );
    }
    out.push(
        parts::icon_button(
            th,
            &icon::PLUS,
            &format!("{}, {}", th.tr("New terminal"), NEW.label()),
        )
        .key("terminal-new")
        .on_press_tx(|s: &mut State, tx: &mut Tx| s.terminal_new(tx)),
    );
    out.push(
        parts::icon_button(
            th,
            &icon::COLUMNS_2,
            &format!("{}, {}", th.tr("Split beside"), BESIDE.label()),
        )
        .key("terminal-split")
        .on_press_tx(|s: &mut State, tx: &mut Tx| s.terminal_split(Dir::Across, tx)),
    );
    out.push(
        parts::icon_button(
            th,
            &icon::ROWS_2,
            &format!("{}, {}", th.tr("Split below"), BELOW.label()),
        )
        .key("terminal-split-down")
        .on_press_tx(|s: &mut State, tx: &mut Tx| s.terminal_split(Dir::Down, tx)),
    );
    let first = active.first_visible();
    if matches!(active.root, Node::Split { .. }) {
        out.push(maximize(th, first, active.maximized));
    }
    out
}

struct Panes<'a> {
    th: &'a Theme,
    group: &'a Group,
    tab: &'a TermTab,
    cell: (f32, f32),
    palette: Palette,
}

impl Panes<'_> {
    // The first pane's close and maximize actions live in the shared strip.
    fn node(&self, tree: &Node, number: &mut usize) -> El {
        let mut strip = None;
        let body = match tree {
            Node::Leaf(id) => {
                *number += 1;
                let Some(p) = self.group.panes.get(id) else {
                    return el().grow(1.);
                };
                if *number > 1 {
                    let label = format!("{} {}", number, name(self.group, *id));
                    strip = Some(
                        row()
                            .w_full()
                            .center_y()
                            .gap(space::X1)
                            .child(shell_label(self.th, label, true).min_w(0.).shrink())
                            .child(el().grow(1.))
                            .child(maximize(self.th, *id, false))
                            .child(close(self.th, *id)),
                    );
                }
                pane(self.th, p, *id == self.tab.focus, self.cell, &self.palette)
            }
            Node::Split { dir, first, second } => {
                let split = match dir {
                    Dir::Across => row(),
                    Dir::Down => col(),
                };
                split
                    .grow(1.)
                    .min_w(0.)
                    .min_h(0.)
                    .gap(space::X2)
                    .child(self.node(first, number))
                    .child(self.node(second, number))
            }
        };
        col()
            .grow(1.)
            .min_w(0.)
            .min_h(0.)
            .gap(space::X2)
            .children(strip)
            .child(body)
    }
}

fn status_line(th: &Theme, pane: &Pane) -> Option<El> {
    let what = match &pane.session.screen.status {
        Status::Running => return None,
        Status::Starting => th.tr("Starting").to_owned(),
        Status::Detached => th.tr("Reconnecting").to_owned(),
        Status::Exited(Some(code)) => localized!(th, "Exited with code {code}", "Terminó con código {code}"),
        Status::Exited(None) => th.tr("Ended by a signal").to_owned(),
        Status::Closed => th.tr("Closed").to_owned(),
        Status::Failed(message) => message.clone(),
    };
    let id = pane.id;
    let ended = matches!(pane.session.screen.status, Status::Exited(_) | Status::Failed(_));
    Some(
        row()
            .key(format!("terminal-status-{}", id.0))
            .w_full()
            .px(space::X3)
            .py(space::X1)
            .gap(space::X3)
            .center_y()
            .child(
                text::clipped(th, what, text::UI)
                    .color(th.ink3)
                    .shrink()
                    .grow(1.0),
            )
            .children(ended.then(|| {
                theme::button(
                    th,
                    &format!("terminal-dismiss-{}", id.0),
                    th.tr("Close"),
                    Tone::Quiet,
                )
                .on_press_tx(move |s: &mut State, tx: &mut Tx| {
                    s.terminal_focus(id);
                    s.terminal_close(tx);
                })
            })),
    )
}

fn pane(th: &Theme, pane: &Pane, focused: bool, cell: (f32, f32), palette: &Palette) -> El {
    let id = pane.id;
    let screen = &pane.session.screen;
    let (cw, ch) = cell;
    let rows = screen.rows.iter().enumerate().map(|(r, row)| {
        rune::memo(
            format!("trow-{}-{r}", id.0),
            (row.hash, th.dark, th.text_scale.to_bits()),
            || row_el(th, row, cell, palette),
        )
    });
    let mut grid = el()
        .key(pane_key(id))
        .grow(1.0)
        .shrink()
        .w_full()
        .min_h(0.0)
        .clip_soft(0.0)
        .focusable(true)
        .label("Terminal")
        .trace_name(tokens::TRACE)
        .child(col().w_full().children(rows))
        .on_key(move |s: &mut State, key: &KeyEvent, tx: &mut Tx| on_key(s, id, key, tx))
        .on_drag(move |s: &mut State, drag: &mut Drag, tx: &mut Tx| on_drag(s, id, drag, cell, tx))
        .on_wheel(move |s: &mut State, wheel: WheelEvent, _: &mut Tx| on_wheel(s, id, wheel, cell))
        .on_layout_tx(move |s: &mut State, rect: [f32; 4], tx: &mut Tx| on_layout(s, id, rect, cell, tx));
    for &(r, from, to) in &screen.selection {
        grid = grid.child(
            el().pin(Some(from as f32 * cw), Some(r as f32 * ch), None, None)
                .size((to - from + 1) as f32 * cw, ch)
                .fill(palette.selection)
                .trace_name(tokens::TRACE),
        );
    }
    if let Some(cursor) = screen.cursor.filter(|_| screen.offset == 0) {
        grid = grid.child(cursor_el(
            th,
            screen.rows.get(cursor.row as usize).map(|r| &**r),
            cursor,
            focused,
            cell,
            palette,
        ));
    }
    col()
        .key(format!("terminal-box-{}", id.0))
        .grow(1.0)
        .shrink()
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .fill(palette.ground)
        .trace_name(tokens::TRACE)
        .child(grid)
        .children(status_line(th, pane))
}

fn resolve(ink: Ink, dim: bool, palette: &Palette) -> rune::Color {
    let c = match ink {
        Ink::Fg => palette.fg,
        Ink::Bg => palette.ground,
        Ink::Index(i) => tokens::indexed(palette, i),
        Ink::Rgb(r, g, b) => tokens::rgb(r, g, b),
    };
    if dim { tokens::dim(palette, c) } else { c }
}

/// One row: its fills, then its text. A row of one-cell characters is one text element with a
/// span per run, spaced out to the runs' columns: every Geist Mono glyph is one cell wide, so
/// the columns hold. A row with a wide character places each run at its column instead.
fn row_el(th: &Theme, row: &Row, (cw, ch): (f32, f32), palette: &Palette) -> El {
    let mut e = el().h(ch).w_full().trace_name(tokens::TRACE);
    for fill in &row.fills {
        e = e.child(
            el().pin(Some(fill.col as f32 * cw), Some(0.0), None, None)
                .size(fill.cols as f32 * cw, ch)
                .fill(resolve(fill.bg, false, palette))
                .trace_name(tokens::TRACE),
        );
    }
    let narrow = row.runs.iter().all(|r| r.text.chars().count() == r.cols as usize);
    if narrow {
        let mut line = String::new();
        let mut spans = Vec::with_capacity(row.runs.len());
        let mut at = 0usize;
        for run in &row.runs {
            if run.text.is_empty() {
                continue;
            }
            while at < run.col as usize {
                line.push(' ');
                at += 1;
            }
            let start = line.len();
            line.push_str(&run.text);
            at += run.cols as usize;
            let fg = resolve(run.fg, run.dim, palette);
            let mut span = rune::Span::new(start, line.len()).color(fg);
            if run.bold {
                span = span.weight(tokens::TEXT_BOLD.weight);
            }
            if run.italic {
                span = span.italic();
            }
            if run.underline {
                span.underline = Some(fg);
            }
            spans.push(span);
        }
        let bare = row.fills.is_empty()
            && !row
                .runs
                .iter()
                .any(|r| r.strike || (r.underline && r.text.is_empty()));
        if bare {
            // The common row: the text is the row, one element.
            return rune::rich(line, spans)
                .font(tokens::style(th, false, false))
                .nowrap()
                .h(ch)
                .trace_name(tokens::TRACE);
        }
        if !line.is_empty() {
            e = e.child(
                rune::rich(line, spans)
                    .font(tokens::style(th, false, false))
                    .nowrap()
                    .pin(Some(0.0), Some(0.0), None, None)
                    .trace_name(tokens::TRACE),
            );
        }
    } else {
        for run in row.runs.iter().filter(|r| !r.text.is_empty()) {
            let fg = resolve(run.fg, run.dim, palette);
            let mut text = rune::text(run.text.clone())
                .font(tokens::style(th, run.bold, run.italic))
                .color(fg)
                .nowrap()
                .pin(Some(run.col as f32 * cw), Some(0.0), None, None)
                .trace_name(tokens::TRACE);
            if run.underline {
                text = text.child(line_el(0.0, ch - 2.0, run.cols as f32 * cw, fg));
            }
            e = e.child(text);
        }
    }
    // Strikes, and underlines a span can't carry (blank cells).
    for run in &row.runs {
        let fg = resolve(run.fg, run.dim, palette);
        let x = run.col as f32 * cw;
        if run.strike {
            e = e.child(line_el(x, (ch / 2.0).round(), run.cols as f32 * cw, fg));
        }
        if run.underline && run.text.is_empty() {
            e = e.child(line_el(x, ch - 2.0, run.cols as f32 * cw, fg));
        }
    }
    e
}

fn line_el(x: f32, y: f32, w: f32, c: rune::Color) -> El {
    el().pin(Some(x), Some(y), None, None)
        .size(w, 1.0)
        .fill(c)
        .trace_name(tokens::TRACE)
}

fn cursor_el(
    th: &Theme,
    row: Option<&Row>,
    cursor: super::emulator::Cursor,
    focused: bool,
    (cw, ch): (f32, f32),
    palette: &Palette,
) -> El {
    let (x, y) = (cursor.col as f32 * cw, cursor.row as f32 * ch);
    let w = if cursor.wide { 2.0 * cw } else { cw };
    let base = el().key("terminal-cursor").trace_name(tokens::TRACE);
    match (cursor.shape, focused) {
        (Shape::Beam, _) => base
            .pin(Some(x), Some(y), None, None)
            .size(2.0, ch)
            .fill(palette.cursor),
        (Shape::Underline, _) => base
            .pin(Some(x), Some(y + ch - 2.0), None, None)
            .size(w, 2.0)
            .fill(palette.cursor),
        (Shape::Block, false) => base
            .pin(Some(x), Some(y), None, None)
            .size(w, ch)
            .border(1.0, palette.cursor),
        (Shape::Block, true) => {
            // The glyph under the block, in the ground colour.
            let under = row.and_then(|row| {
                row.runs.iter().find_map(|run| {
                    let at = cursor.col.checked_sub(run.col)? as usize;
                    (at < run.cols as usize).then(|| {
                        let c = run.text.chars().nth(at).unwrap_or(' ');
                        (c, run.bold, run.italic)
                    })
                })
            });
            let block = base
                .pin(Some(x), Some(y), None, None)
                .size(w, ch)
                .fill(palette.cursor);
            match under.filter(|(c, ..)| !c.is_whitespace()) {
                Some((c, bold, italic)) => block.child(
                    rune::text(c.to_string())
                        .font(tokens::style(th, bold, italic))
                        .color(palette.on_cursor)
                        .nowrap()
                        .pin(Some(0.0), Some(0.0), None, None)
                        .trace_name(tokens::TRACE),
                ),
                None => block,
            }
        }
    }
}

fn on_layout(s: &mut State, id: PaneId, [_, _, w, h]: [f32; 4], (cw, ch): (f32, f32), tx: &mut Tx) {
    let size = Size::new(
        ((w / cw).floor() as u16).clamp(2, ftll_protocol::terminal::MAX_COLS),
        ((h / ch).floor() as u16).clamp(1, ftll_protocol::terminal::MAX_ROWS),
    );
    let Some(pane) = s.terminal.pane_mut(id) else {
        tx.live_only();
        return;
    };
    if pane.session.screen.size == size {
        tx.live_only();
        return;
    }
    pane.session.resize(size);
    s.terminal.size = Some(size);
}

fn on_key(s: &mut State, id: PaneId, key: &KeyEvent, tx: &mut Tx) -> bool {
    let m = key.mods;
    let mac = cfg!(target_os = "macos");
    if m.cmd {
        if shortcut('c').matches_tx(key, tx) {
            let text = s
                .terminal
                .pane_mut(id)
                .and_then(|p| p.session.with(|e| e.selection_text()));
            if let Some(text) = text {
                tx.copy(text);
            }
            return true;
        }
        if shortcut('v').matches_tx(key, tx) {
            tx.read_clipboard(
                move |s: &mut State, content: &rune::ClipboardContent, _: &mut Tx| {
                    if let Some(pane) = s.terminal.pane_mut(id) {
                        let text: String = content.text().chars().take(MAX_PASTE).collect();
                        let bytes = keys::paste(&text, &pane.session.screen.modes);
                        pane.session.write(bytes);
                    }
                },
            );
            return true;
        }
        if BESIDE.matches_tx(key, tx) {
            s.terminal_split(Dir::Across, tx);
            return true;
        }
        if BELOW.matches_tx(key, tx) {
            s.terminal_split(Dir::Down, tx);
            return true;
        }
        if NEW.matches_tx(key, tx) || shortcut('n').matches_tx(key, tx) {
            s.terminal_new(tx);
            return true;
        }
        if shortcut('w').matches_tx(key, tx) {
            s.terminal_close(tx);
            return true;
        }
        if mac && shortcut('k').matches_tx(key, tx) {
            // Clear: the shell redraws its prompt on Ctrl+L.
            if let Some(pane) = s.terminal.pane_mut(id) {
                pane.session.write(vec![0x0c]);
            }
            return true;
        }
        let cycle = |letter| {
            primary(letter)
                .with(if mac { ChordMod::Shift } else { ChordMod::Alt })
                .matches_tx(key, tx)
        };
        if cycle('[') {
            s.terminal_cycle(-1, tx);
            return true;
        }
        if cycle(']') {
            s.terminal_cycle(1, tx);
            return true;
        }
        // Let the app handle the panel toggle and other unclaimed shortcuts.
        if mac || m.shift || primary('j').matches_tx(key, tx) {
            return false;
        }
    }
    let Some(pane) = s.terminal.pane_mut(id) else {
        return false;
    };
    // Shift+PageUp and PageDown page through history.
    if m.shift && matches!(key.key, Key::PageUp | Key::PageDown) && !pane.session.screen.modes.alt_screen {
        let page = pane.session.screen.size.rows.saturating_sub(1).max(1) as i32;
        let lines = if key.key == Key::PageUp { page } else { -page };
        pane.session.with(|e| e.scroll(lines));
        return true;
    }
    match keys::encode(key, &pane.session.screen.modes) {
        Some(bytes) => {
            pane.session.with(|e| e.clear_selection());
            pane.session.write(bytes);
            true
        }
        None => false,
    }
}

fn cell_at(pane: &Pane, x: f32, y: f32, (cw, ch): (f32, f32)) -> (usize, usize, bool) {
    let size = pane.session.screen.size;
    let col = (x / cw).max(0.0);
    let row = ((y / ch).max(0.0) as usize).min(size.rows.saturating_sub(1) as usize);
    let right = col.fract() > 0.5;
    (
        (col as usize).min(size.cols.saturating_sub(1) as usize),
        row,
        right,
    )
}

fn on_drag(s: &mut State, id: PaneId, d: &mut Drag, cell: (f32, f32), tx: &mut Tx) {
    if d.phase == Phase::Down {
        s.terminal_focus(id);
        tx.focus(pane_key(id), false);
    }
    let mods = tx.mods();
    let Some(pane) = s.terminal.pane_mut(id) else {
        return;
    };
    let (col, row, right) = cell_at(pane, d.x, d.y, cell);
    let modes = pane.session.screen.modes;
    // A program that takes the mouse gets it, unless Shift is held.
    if let Some(mouse) = modes.mouse.filter(|_| !mods.shift) {
        let action = match d.phase {
            Phase::Down => Some(Action::Press),
            Phase::Up => Some(Action::Release),
            Phase::Move if mouse != Mouse::Click => Some(Action::Motion),
            Phase::Move => None,
        };
        let moved = pane.pressed != Some((row, col));
        if let Some(action) = action.filter(|a| *a != Action::Motion || moved)
            && let Some(bytes) = keys::mouse(Button::Left, action, col as u16, row as u16, mods, &modes)
        {
            pane.session.write(bytes);
        }
        pane.pressed = (d.phase != Phase::Up).then_some((row, col));
        return;
    }
    match d.phase {
        Phase::Down => {
            if d.clicks >= 2 {
                pane.session.with(|e| e.select(row, col, right, d.clicks));
                pane.pressed = None;
            } else {
                pane.session.with(|e| e.clear_selection());
                pane.pressed = Some((row, col));
            }
        }
        Phase::Move => {
            if let Some((r, c)) = pane.pressed.take() {
                pane.session.with(|e| e.select(r, c, false, 1));
            }
            pane.session.with(|e| e.extend(row, col, right));
        }
        Phase::Up => pane.pressed = None,
    }
}

fn on_wheel(s: &mut State, id: PaneId, e: WheelEvent, (cw, ch): (f32, f32)) -> bool {
    let Some(pane) = s.terminal.pane_mut(id) else {
        return false;
    };
    pane.wheel += e.dy / ch;
    let lines = pane.wheel.trunc() as i32;
    if lines == 0 {
        return true;
    }
    pane.wheel -= lines as f32;
    let modes = pane.session.screen.modes;
    if modes.mouse.is_some() {
        let button = if lines > 0 {
            Button::WheelUp
        } else {
            Button::WheelDown
        };
        let (col, row) = ((e.x / cw).max(0.0) as u16, (e.y / ch).max(0.0) as u16);
        for _ in 0..lines.unsigned_abs() {
            if let Some(bytes) = keys::mouse(button, Action::Press, col, row, e.mods, &modes) {
                pane.session.write(bytes);
            }
        }
    } else if modes.alt_screen {
        // A full-screen program without the mouse: the wheel is the arrow keys.
        let key = if lines > 0 { Key::Up } else { Key::Down };
        let event = KeyEvent {
            key,
            mods: rune::Mods::default(),
        };
        if let Some(bytes) = keys::encode(&event, &modes) {
            pane.session.write(bytes.repeat(lines.unsigned_abs() as usize));
        }
    } else {
        pane.session.with(|em| em.scroll(lines));
    }
    true
}
