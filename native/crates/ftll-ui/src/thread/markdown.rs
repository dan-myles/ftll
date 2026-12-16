//! Replies as Markdown: GFM (tables, task lists, links, quotes), fenced code highlighted by
//! `rune-highlights` with a Copy button, inline paths and links to workspace files as links that
//! raise [`Intent::OpenFile`], and find matches.
//!
//! `rune_kit::Markdown` caches each source's parse, and while a reply streams it re-parses only
//! from the start of the last top-level block, so a delta never re-parses the whole message.
//!
//! Highlighter: `rune-highlights`, the lexers OpenCode's desktop app colours code with, translated
//! from their WebAssembly to Rust at build time (80 languages, about 0.1–0.6 ms per thousand lines
//! optimised). It is already part of Rune, so it adds nothing to the binary; syntect would add its
//! regex engine and bundled syntax set, tree-sitter a C grammar per language.

use crate::i18n::Translate;
use std::borrow::Cow;
use std::rc::Rc;

use rune::{El, Tx, col, row};
use rune_kit::{Case, CodeFrame, Highlight, Kit, Markdown, MarkdownStyle, markdown};
use unicode_segmentation::UnicodeSegmentation;

use super::Intent;
use super::links::{self, LinkTarget};
use crate::app::State;
use crate::sidebar::projects::chevron;
use crate::theme::{self, Theme, motion, radius, size, space, text};

/// Rune notifies every math client in the process when any formula finishes.
/// Subscribe before building the first possible formula in this window. Keep
/// the subscription across commits because a memo can retain a pending row.
#[derive(Default)]
pub(crate) struct Math {
    client: std::cell::OnceCell<rune_kit::math::Client>,
    waker: Option<rune::Waker>,
}

impl Math {
    pub(crate) fn with_waker(waker: rune::Waker) -> Self {
        Self {
            waker: Some(waker),
            ..Self::default()
        }
    }

    pub(super) fn changed(&self) -> bool {
        self.client.get().is_some_and(rune_kit::math::Client::changed)
    }
}

fn markdown(src: &str) -> Markdown {
    if let Some(math) = rune::provided::<Math>()
        && math.client.get().is_none()
        && rune_kit::math::may_have_math(src)
    {
        math.client.get_or_init(|| {
            let client = rune_kit::math::Client::default();
            if let Some(wake) = &math.waker {
                client.set_waker(wake.clone());
            }
            client
        });
    }
    Markdown::new(src)
}

/// What find marks in a reply: the query, and whether this reply holds the hit being shown.
#[derive(Debug, Clone, Copy)]
pub struct Marks<'a> {
    pub query: &'a str,
    pub current: bool,
}

/// The key of the match being shown, for find to scroll to.
pub const CURRENT_MATCH: &str = "find-current";

/// Whether `text` holds `query`, ignoring ASCII case.
pub fn holds(text: &str, query: &str) -> bool {
    let query = query.trim();
    !query.is_empty() && text.to_lowercase().contains(&query.to_lowercase())
}

/// Lines longer than this many characters are cut where they are drawn: laying out one huge line
/// costs a frame. Copy still gives the whole line.
const LONG_LINE: usize = 2000;

/// Characters kept before a find match shown from inside a cut line, and around it after.
const WINDOW_BEFORE: usize = 200;
const WINDOW_AFTER: usize = 800;

/// The original source of each fenced code block, by its place among the reply's code frames
/// (diff fences aren't code frames), kept only for blocks with a line cut for drawing.
type Originals = Vec<Option<String>>;

/// `line` cut to [`LONG_LINE`] grapheme clusters, or `None` when it fits. When `query` (lowercase)
/// matches past the cut, the line shows a window around the match instead, so find can show it.
fn cut_line(th: &Theme, line: &str, query: Option<&str>) -> Option<String> {
    if line.len() <= LONG_LINE {
        return None;
    }
    let (cut, _) = line.grapheme_indices(true).nth(LONG_LINE)?;
    let found = query.and_then(|q| line.to_lowercase().find(q).map(|at| (at, q.len())));
    match found {
        Some((at, len)) if at + len > cut && line.is_char_boundary(at) => {
            let start = line[..at]
                .grapheme_indices(true)
                .rev()
                .nth(WINDOW_BEFORE)
                .map_or(0, |(i, _)| i);
            let end = line[at..]
                .grapheme_indices(true)
                .nth(WINDOW_AFTER)
                .map_or(line.len(), |(i, _)| at + i);
            let before = line[..start].chars().count();
            let after = line[end..].chars().count();
            Some(localized!(
                th,
                "… {before} characters … {} … {after} more characters",
                "… {before} caracteres … {} … {after} caracteres más",
                &line[start..end]
            ))
        }
        _ => Some(localized!(
            th,
            "{} … {} more characters",
            "{} … {} caracteres más",
            &line[..cut],
            line[cut..].chars().count()
        )),
    }
}

/// A fence that opens a code block: its marker and length, and whether it is a code frame.
fn fence_open(line: &str) -> Option<(u8, usize, bool)> {
    let text = line.trim_start_matches(' ');
    if line.len() - text.len() > 3 {
        return None;
    }
    let mark = *text.as_bytes().first().filter(|b| **b == b'`' || **b == b'~')?;
    let run = text.bytes().take_while(|&b| b == mark).count();
    let language = text[run..].split_whitespace().next().unwrap_or_default();
    (run >= 3).then_some((mark, run, !matches!(language, "diff" | "patch")))
}

fn fence_closes(line: &str, mark: u8, len: usize) -> bool {
    let text = line.trim_start_matches(' ');
    let run = text.bytes().take_while(|&b| b == mark).count();
    line.len() - text.len() <= 3 && run >= len && text[run..].trim().is_empty()
}

/// A fenced block being read: how it closes, which code frame it is, its lines, whether one was cut.
struct OpenFence<'a> {
    mark: u8,
    len: usize,
    frame: Option<usize>,
    lines: Vec<&'a str>,
    cut: bool,
}

impl OpenFence<'_> {
    fn close(&self, originals: &mut Originals) {
        if let Some(index) = self.frame.filter(|_| self.cut) {
            originals.resize(originals.len().max(index + 1), None);
            originals[index] = Some(self.lines.join("\n"));
        }
    }
}

/// `src` with every line over [`LONG_LINE`] characters cut for drawing, and the original source
/// of each code block a cut touched, so its Copy gives the block exactly as written.
fn cut_long_lines<'a>(th: &Theme, src: &'a str, query: Option<&str>) -> (Cow<'a, str>, Originals) {
    let mut originals = Originals::new();
    if !src.split('\n').any(|line| line.len() > LONG_LINE) {
        return (Cow::Borrowed(src), originals);
    }
    let query = query.map(|q| q.trim().to_lowercase()).filter(|q| !q.is_empty());
    let mut shown: Vec<Cow<'_, str>> = Vec::new();
    let mut fence: Option<OpenFence<'_>> = None;
    let mut frames = 0;
    for line in src.split('\n') {
        if let Some(open) = &mut fence {
            if fence_closes(line, open.mark, open.len) {
                open.close(&mut originals);
                fence = None;
            } else {
                open.lines.push(line);
                if let Some(short) = cut_line(th, line, query.as_deref()) {
                    open.cut = true;
                    shown.push(Cow::Owned(short));
                    continue;
                }
            }
            shown.push(Cow::Borrowed(line));
            continue;
        }
        if let Some((mark, len, is_frame)) = fence_open(line) {
            let frame = is_frame.then(|| {
                frames += 1;
                frames - 1
            });
            fence = Some(OpenFence {
                mark,
                len,
                frame,
                lines: Vec::new(),
                cut: false,
            });
            shown.push(Cow::Borrowed(line));
            continue;
        }
        shown.push(cut_line(th, line, query.as_deref()).map_or(Cow::Borrowed(line), Cow::Owned));
    }
    if let Some(open) = &fence {
        open.close(&mut originals);
    }
    (Cow::Owned(shown.join("\n")), originals)
}

thread_local! {
    /// The kit and Markdown style for the last theme drawn: building them costs more than a
    /// streaming frame should spend, and they change only with the theme.
    static STYLES: std::cell::RefCell<Option<(ThemeKey, Rc<Kit>, MarkdownStyle)>> =
        const { std::cell::RefCell::new(None) };
}

type ThemeKey = theme::ThemeKey;

fn styles(th: &Theme) -> (Rc<Kit>, MarkdownStyle) {
    let key = theme::key(th);
    STYLES.with(|cell| {
        let mut cell = cell.borrow_mut();
        match &*cell {
            Some((k, kit, style)) if *k == key => (Rc::clone(kit), style.clone()),
            _ => {
                let kit = Rc::new(theme::kit::kit(th));
                let style = theme::kit::markdown(th)
                    .body_font(th.text(text::REPLY))
                    .code_block_font(th.text(ftll_design::theme::brand::CODE))
                    .code_block_radius(ftll_design::theme::brand::RADIUS_FIELD)
                    .code_block_padding(16., 14.);
                *cell = Some((key, Rc::clone(&kit), style.clone()));
                (kit, style)
            }
        }
    })
}

/// `src` as Markdown. `marks` highlights find matches when the find bar is open; the first match
/// of the current hit is keyed [`CURRENT_MATCH`].
pub fn view(th: &Theme, src: &str, streaming: bool, marks: Option<Marks<'_>>) -> El {
    styled(th, src, streaming, marks, styles(th), text::REPLY)
}

/// File previews use document headings and the Files well, with the same links and code
/// handling as the transcript.
pub(crate) fn file(th: &Theme, src: &str) -> El {
    use ftll_design::theme::brand;
    let (kit, style) = styles(th);
    let p = brand::palette(th);
    let style = style
        .text(p.foreground)
        .body_font(th.text(brand::BODY))
        .heading_font(1, th.text(ftll_design::theme::files::HEADING))
        .heading_font(2, th.text(brand::TITLE))
        .paragraph_margin(0., 18.)
        .code_block(p.well, p.border)
        .code_block_radius(brand::RADIUS_CARD)
        .code_block_font(th.text(brand::CODE))
        .code_block_padding(space::X4, 14.);
    styled(th, src, false, None, (kit, style), brand::BODY)
}

/// Keep the summary's links, lists and code, but set it apart from the agent's reply.
pub(super) fn summary(th: &Theme, src: &str, marks: Option<Marks<'_>>) -> El {
    let (kit, style) = styles(th);
    let style = style.text(th.ink2).body_font(th.text(text::UI));
    styled(th, src, false, marks, (kit, style), text::UI)
}

fn styled(
    th: &Theme,
    src: &str,
    streaming: bool,
    marks: Option<Marks<'_>>,
    (kit, style): (Rc<Kit>, MarkdownStyle),
    body: rune::TextStyle,
) -> El {
    let (shown, originals) = cut_long_lines(th, src, marks.map(|m| m.query));
    let src = shown.as_ref();
    let frames_key = (theme::key(th), originals.clone());
    let originals = Rc::new(originals);
    let theme = *th;
    let mut md = markdown(src);
    if !streaming && let Some(transform) = reserve_inline_math(src, th.text(body), &style) {
        md = md.input_transform(transform).copy_source(true);
    }
    let mut md = md
        .style(style)
        .streaming(streaming)
        .selectable(true)
        .code_frame(move |card, frame| code_card(&theme, card, frame, &originals))
        .code_frame_key(frames_key)
        // N2: a diagram's card on the radius scale, as a code block's is.
        .diagram_frame(|card, _| card.radius(ftll_design::theme::brand::RADIUS_FIELD))
        .code_link(th.ink, |code| links::file_ref(code).map(|file| file.url()))
        .on_link_tx(|s: &mut State, url: &str, tx: &mut Tx| s.open_link(url, tx));
    if let Some(marks) = marks.filter(|m| !m.query.trim().is_empty()) {
        let found = markdown::find(src, marks.query.trim(), Case::Insensitive);
        md = md.highlights(found.into_iter().enumerate().map(|(n, ranges)| {
            let mark = match marks.current && n == 0 {
                true => Highlight::current().key(CURRENT_MATCH).bg(theme.line_strong),
                false => Highlight::new().bg(theme.select),
            }
            .radius(radius::CHIP);
            (ranges, mark)
        }));
    }
    md.build(&kit)
}

// Artifacts (H5)
/// The byte range and review state of a passage in the open artifact.
#[derive(Hash)]
pub struct Passage {
    pub id: u64,
    pub range: std::ops::Range<usize>,
    pub focused: bool,
    pub resolved: bool,
}

/// A source whose long lines had to be cut for drawing is shown unlit,
/// since the ranges no longer line up.
pub fn view_lit(th: &Theme, src: &str, passages: &[Passage]) -> El {
    let (shown, originals) = cut_long_lines(th, src, None);
    let whole = matches!(shown, Cow::Borrowed(_));
    let src = shown.as_ref();
    let frames_key = (theme::key(th), originals.clone());
    let originals = Rc::new(originals);
    let (kit, style) = styles(th);
    let theme = *th;
    let mut md = markdown(src)
        .style(style)
        .selectable(true)
        .code_frame(move |card, frame| code_card(&theme, card, frame, &originals))
        .code_frame_key(frames_key)
        .diagram_frame(|card, _| card.radius(ftll_design::theme::brand::RADIUS_FIELD))
        .code_link(th.ink, |code| links::file_ref(code).map(|file| file.url()))
        .on_link_tx(|s: &mut State, url: &str, tx: &mut Tx| s.open_link(url, tx));
    if whole {
        md = md.highlights(passages.iter().map(|passage| {
            // Never the find bar's current match: its ring is the signal colour.
            let mark = Highlight::new()
                .bg(if passage.focused {
                    theme.line_strong
                } else if passage.resolved {
                    rune::Color::TRANSPARENT
                } else {
                    theme.select
                })
                .key(format!("artifact-mark-{}", passage.id))
                // No side padding: a passage that runs the line's full width stays inside it.
                .pad(0.0)
                .radius(radius::CHIP);
            (vec![passage.range.clone()], mark)
        }));
    }
    md.build(&kit)
}

/// A piece of a reply: Markdown, or a closed `<details>` block drawn as a disclosure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment<'a> {
    Markdown(&'a str),
    Details { summary: &'a str, body: &'a str },
}

/// Splits closed top-level `<details>` blocks out of `src`, walking it line by line as Markdown
/// does: a block opens with `<details>` at the start of a line outside fenced code and ends at its
/// matching `</details>`. A block still streaming in, malformed, or inside a fence stays Markdown.
/// Replies without `<details` take no work beyond a scan.
pub fn segments(src: &str) -> Vec<Segment<'_>> {
    let mut out = Vec::new();
    let mut plain = 0;
    let mut fence: Option<(u8, usize)> = None;
    // Where the open block starts, and how deep its `<details>` nest so far.
    let mut block: Option<(usize, usize)> = None;
    let mut at = 0;
    while at < src.len() {
        let end = src[at..].find('\n').map_or(src.len(), |i| at + i + 1);
        let line = &src[at..end];
        let text = line.trim_start_matches(' ');
        let indent = line.len() - text.len();
        if let Some((mark, len)) = fence {
            let run = text.bytes().take_while(|&b| b == mark).count();
            if indent < 4 && run >= len && text[run..].trim().is_empty() {
                fence = None;
            }
            at = end;
            continue;
        }
        let mark = text.bytes().next().filter(|b| *b == b'`' || *b == b'~');
        if let Some(mark) = mark
            && indent < 4
        {
            let run = text.bytes().take_while(|&b| b == mark).count();
            if run >= 3 {
                fence = Some((mark, run));
                at = end;
                continue;
            }
        }
        if block.is_none() && indent < 4 && opens_details(text) {
            block = Some((at, 0));
        }
        if let Some((start, mut depth)) = block {
            let mut closed_at = None;
            for (offset, opening) in tags(line) {
                if opening {
                    depth += 1;
                } else if depth > 0 {
                    depth -= 1;
                    if depth == 0 {
                        closed_at = Some(at + offset + "</details>".len());
                        break;
                    }
                }
            }
            block = Some((start, depth));
            if let Some(close) = closed_at {
                if let Some(details) = details(&src[start..close]) {
                    if !src[plain..start].trim().is_empty() {
                        out.push(Segment::Markdown(&src[plain..start]));
                    }
                    out.push(details);
                    plain = close;
                }
                block = None;
                at = close;
                continue;
            }
        }
        at = end;
    }
    if !src[plain..].trim().is_empty() || out.is_empty() {
        out.push(Segment::Markdown(&src[plain..]));
    }
    out
}

/// Whether a line starts a `<details>` element: the tag name ends there.
fn opens_details(text: &str) -> bool {
    text.strip_prefix("<details")
        .and_then(|rest| rest.chars().next())
        .is_some_and(|c| c == '>' || c.is_whitespace())
}

/// The `<details` openings (true) and `</details>` closings (false) in `line`, in order.
fn tags(line: &str) -> Vec<(usize, bool)> {
    let mut found: Vec<(usize, bool)> = line
        .match_indices("<details")
        .filter(|(i, _)| opens_details(&line[*i..]))
        .map(|(i, _)| (i, true))
        .chain(line.match_indices("</details>").map(|(i, _)| (i, false)))
        .collect();
    found.sort_unstable();
    found
}

/// A whole `<details>…</details>` block as a disclosure, or `None` when its tags are malformed.
fn details(block: &str) -> Option<Segment<'_>> {
    let open_end = block.find('>')? + 1;
    let close = block.len().checked_sub("</details>".len())?;
    if open_end > close || !block[close..].starts_with("</details>") {
        return None;
    }
    let inner = &block[open_end..close];
    let trimmed = inner.trim_start();
    let (summary, body) = match trimmed
        .strip_prefix("<summary>")
        .and_then(|rest| rest.split_once("</summary>"))
    {
        Some((summary, body)) => (summary.trim(), body),
        None => ("Details", inner),
    };
    Some(Segment::Details {
        summary,
        body: body.trim_matches('\n'),
    })
}

/// A reply: Markdown with its `<details>` blocks as disclosures, each opened by a press.
pub fn message(
    s: &State,
    th: &Theme,
    owner: &str,
    src: &str,
    streaming: bool,
    marks: Option<Marks<'_>>,
) -> El {
    if !src.contains("<details") {
        return view(th, src, streaming, marks);
    }
    let mut out = col().w_full().gap(space::X2);
    let parts = segments(src);
    let last = parts.len() - 1;
    // Only the first part holding the query carries the current match.
    let mut current = marks.is_some_and(|m| m.current);
    for (n, part) in parts.into_iter().enumerate() {
        let text_of = match &part {
            Segment::Markdown(text) => *text,
            Segment::Details { body, .. } => *body,
        };
        let holds_it = marks.is_some_and(|m| holds(text_of, m.query));
        let marks = marks.map(|m| Marks {
            current: current && holds_it,
            ..m
        });
        current &= !holds_it;
        out = match part {
            Segment::Markdown(text) => out.child(col().key(format!("md-{n}")).w_full().child(view(
                th,
                text,
                streaming && n == last,
                marks,
            ))),
            Segment::Details { summary, body } => {
                let key = format!("details-{owner}-{n}");
                let open = s.transcript.is_expanded(&key);
                let toggle = key.clone();
                let mut block = col().key(key).w_full().gap(space::X2).child(
                    motion::hover(
                        row()
                            .role("button")
                            .label(summary.to_owned())
                            .focusable(true)
                            .hit()
                            .h(theme::size::TOOL_LINE)
                            .px(space::X1)
                            .ml(-space::X1)
                            .gap(space::X2)
                            .center_y()
                            .radius(radius::CHIP),
                        th.hover,
                    )
                    .child(chevron(th, open))
                    .child(text::line(th, summary.to_owned(), text::UI_STRONG).color(th.ink))
                    .on_press(move |s: &mut State| s.toggle(&toggle)),
                );
                if open {
                    block = block.child(col().w_full().pl(space::X5).child(view(th, body, false, marks)));
                }
                out.child(block)
            }
        };
    }
    out
}

/// Rune draws literal TeX until its bitmap arrives. For a short inline equation the
/// delimiters, spacing commands and typeface names can cost an extra line. Use a
/// readable approximation in the same body font while the real equation renders.
fn compact_equation(raw: &str) -> Option<String> {
    let tex = raw.strip_prefix('$')?.strip_suffix('$')?;
    // Leave complex expressions and incomplete scripts to Rune's literal fallback.
    if tex.len() > 96 || !tex.starts_with(|c: char| c.is_ascii_alphanumeric()) {
        return None;
    }
    let mut out = String::new();
    let mut rest = tex;
    let mut script = false;
    while !rest.is_empty() {
        if let Some(tail) = rest.strip_prefix(r"\,") {
            out.push('\u{2009}');
            rest = tail;
        } else if let Some(tail) = rest
            .strip_prefix(r"\text{")
            .or_else(|| rest.strip_prefix(r"\mathrm{"))
        {
            let (unit, tail) = tail.split_once('}')?;
            if unit.is_empty() || !unit.chars().all(|c| c.is_ascii_alphanumeric() || c == ' ') {
                return None;
            }
            out.push_str(unit);
            rest = tail;
        } else {
            let ch = rest.chars().next()?;
            if matches!(ch, '_' | '^') {
                if script
                    || !out.ends_with(|c: char| c.is_ascii_alphanumeric())
                    || !rest[1..].starts_with(|c: char| c.is_ascii_alphanumeric())
                {
                    return None;
                }
                script = true;
                if ch == '_' {
                    out.push('\\');
                }
            } else if !ch.is_ascii_alphanumeric() {
                if !" =+-/.,()".contains(ch) {
                    return None;
                }
                script = false;
            }
            out.push(ch);
            rest = &rest[ch.len_utf8()..];
        }
    }
    Some(out.replace(' ', "\u{a0}"))
}

/// Ask the same worker for the same cache entry as Rune's inline renderer. Rune
/// calls the code-frame hook only while a math fence would still show its source.
/// The enclosing math::collect records the pending work for just this row.
fn preparing(raw: &str, mut font: rune::TextStyle, style: &MarkdownStyle) -> bool {
    let tex = raw[1..raw.len() - 1].trim();
    // Rune's text-style equations use 1.1 em after KaTeX's 1.21 em scaling.
    font.size *= 1.1 / 1.21;
    let pending = Rc::new(std::cell::Cell::new(false));
    let flag = pending.clone();
    let _ = Markdown::new(format!("~~~math\n\\textstyle {tex}\n~~~"))
        .code_frame(move |card, _| {
            flag.set(true);
            card
        })
        .render(&style.clone().body_font(font));
    pending.get()
}

fn reserve_inline_math(
    src: &str,
    font: rune::TextStyle,
    style: &MarkdownStyle,
) -> Option<markdown::InputTransform> {
    if !src.contains('$') || src.len() > 64 * 1024 {
        return None;
    }
    let mut edits = Vec::new();
    let blocks = markdown::parse_cached(src);
    let mut checked = 0;
    'blocks: for block in blocks.iter() {
        let markdown::Block::Para(p) = block else { continue };
        for &(a, b, kind) in &p.spans {
            if kind != markdown::Style::Math {
                continue;
            }
            let raw = &p.text[a..b];
            let Some(compact) = compact_equation(raw) else {
                continue;
            };
            // Limit the extra work for dense documents. Leave ambiguous occurrences
            // alone rather than replacing a matching literal inside a code sample.
            checked += 1;
            if checked > 16 {
                break 'blocks;
            }
            let mut hits = src.match_indices(raw);
            let Some((start, _)) = hits.next() else { continue };
            if hits.next().is_some() || !preparing(raw, font, style) {
                continue;
            }
            edits.push(markdown::InputEdit::new(start..start + raw.len(), compact));
        }
    }
    if edits.is_empty() {
        return None;
    }
    let key = rune::memo::digest(&(src, &edits));
    Some(markdown::InputTransform::new(move |_| edits.clone()).key(key))
}

/// Estimate a display formula's height in lines of prose. A short sum with limits can
/// be taller than a long equation. Let wrapped or multiline source take any extra room.
fn math_height(th: &Theme, source: &str) -> f32 {
    let has = |ops: &[&str]| ops.iter().any(|op| source.contains(op));
    let line = th.text(text::REPLY).line_height;
    if has(&[r"\sum", r"\prod", r"\bigcup", r"\bigcap"]) && source.contains('_') {
        3.0 * line
    } else if has(&[r"\begin{", r"\int", r"\binom"])
        || (source.contains(r"\left") && source.contains(r"\frac"))
    {
        2.0 * line + space::X1
    } else if has(&[r"\frac", r"\dfrac"]) {
        2.0 * line
    } else if has(&[r"\lim", r"\sqrt"]) {
        1.5 * line
    } else {
        line
    }
}

/// A fenced code block with its language and a Copy button.
fn code_card(th: &Theme, card: El, frame: &CodeFrame<'_>, originals: &Originals) -> El {
    let language = th.language;
    // A block with a line cut for drawing copies as written.
    let source = match originals.get(frame.index) {
        Some(Some(original)) => original.clone(),
        _ => frame.source.to_owned(),
    };
    let copy = theme::parts::icon_button_at(th, &theme::icon::COPY, language.tr("Copy code"), size::CHIP)
        .key("copy")
        .on_press_tx(move |s: &mut State, tx: &mut Tx| {
            tx.copy(source.clone());
            s.transcript.toast = Some(language.tr("Copied code").into());
        });
    // Rune shows the source until display math renders, or permanently if it fails.
    // Keep Copy beside the source so its header doesn't push the next paragraph down.
    let card = card
        .fill(rune::Color::TRANSPARENT)
        .border(0.0, rune::Color::TRANSPARENT);
    if !frame.open && rune_kit::math::is_math_fence(frame.language) {
        return row()
            .key(format!("code-{}", frame.index))
            .w_full()
            .min_h(math_height(th, frame.source))
            .center_y()
            .radius(radius::CONTROL)
            .fill(th.well)
            .child(card.py(0.0).shrink())
            .child(copy.mr(space::X1));
    }
    let language = frame.language.unwrap_or("text").to_owned();
    // One frame: the language and Copy on a quiet strip at its top, the code under a hairline.
    col()
        .key(format!("code-{}", frame.index))
        .w_full()
        .radius(radius::CONTROL)
        .fill(th.well)
        .border(1.0, th.line)
        .clip_corners([ftll_design::theme::brand::RADIUS_FIELD; 4])
        .child(
            row()
                .w_full()
                .h(size::CHIP + space::X1)
                .pl(space::X3)
                .pr(space::X1)
                .center_y()
                .border_sides(theme::glass::BOTTOM, th.line)
                .child(text::line(th, language, text::FIGURE).color(th.ink3).grow(1.0))
                .child(copy),
        )
        .child(card)
}

impl State {
    /// A pressed link: web pages open in the browser, workspace files raise [`Intent::OpenFile`].
    pub fn open_link(&mut self, url: &str, tx: &mut Tx) {
        // Deep links (N1): an `ftll://` link in a message opens here, as from outside.
        if crate::links::is_ftll(url) {
            self.follow_link(url);
            return;
        }
        match links::link_target(url) {
            Some(LinkTarget::Web(url)) => {
                if tx.open_url(&url).is_err() {
                    tx.copy(url.clone());
                    self.transcript.toast = Some(localized!(self, "Copied {url}", "Se copió {url}"));
                }
            }
            Some(LinkTarget::File(file)) => self.emit_intent(Intent::OpenFile(file), tx),
            None => {}
        }
    }

    /// Raises `intent` once its path is confined to the thread's project; a path outside it
    /// raises nothing and says so.
    pub fn emit_intent(&mut self, intent: Intent, tx: &mut Tx) {
        let root = self
            .selected
            .as_ref()
            .and_then(|id| self.store.shell.thread(id))
            .and_then(|thread| self.store.shell.projects.iter().find(|p| p.id == thread.project))
            .map(|project| project.path.clone())
            .unwrap_or_default();
        let confined = match intent {
            Intent::OpenFile(file) => links::in_project(&file.path, &root).map(|path| {
                Intent::OpenFile(links::FileRef {
                    path,
                    line: file.line,
                })
            }),
            Intent::OpenDiff { item, path } => {
                links::in_project(&path, &root).map(|path| Intent::OpenDiff { item, path })
            }
        };
        let Some(intent) = confined else {
            self.transcript.toast = Some(self.tr("That file is outside this project").into());
            self.transcript.epoch += 1;
            return;
        };
        // With no commander (for example a scene), keep the transcript's local fallback.
        if let Intent::OpenFile(file) = &intent
            && self.outbox.is_some()
            && self.selected.is_some()
        {
            if self.files.viewer.as_ref().is_some_and(|v| v.edit.is_some()) {
                self.git.open = true;
                self.git.tab = crate::git::Tab::Files;
                self.transcript.toast = Some(localized!(
                    self,
                    "Save or cancel your edit before opening another file.",
                    "Guarda o cancela la edición antes de abrir otro archivo."
                ));
            } else {
                self.transcript.toast = None;
                self.files_open(&file.path, file.line);
            }
            self.transcript.epoch += 1;
            return;
        }
        let view = self.selected.as_ref().and_then(|id| self.store.threads.get(id));
        self.transcript.emit(intent, view, tx, self.language());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_blocks_split_out_and_open_ones_stay_markdown() {
        let src = "Before.\n\n<details>\n<summary>Full log</summary>\n\n```\nok\n```\n</details>\n\nAfter.";
        assert_eq!(
            segments(src),
            [
                Segment::Markdown("Before.\n\n"),
                Segment::Details {
                    summary: "Full log",
                    body: "```\nok\n```"
                },
                Segment::Markdown("\n\nAfter."),
            ]
        );
        let streaming = "Before.\n<details><summary>Log</summary>\nstill coming";
        assert_eq!(segments(streaming), [Segment::Markdown(streaming)]);
        let nested = "<details><summary>A</summary><details><summary>B</summary>b</details></details>";
        assert_eq!(segments(nested).len(), 1);
        assert_eq!(segments(nested).len(), 1);
        assert!(matches!(
            segments(nested)[0],
            Segment::Details { summary: "A", .. }
        ));
    }

    #[test]
    fn fenced_html_stays_code() {
        let src = "```html\n<details><summary>Example</summary>body</details>\n```";
        assert_eq!(segments(src), [Segment::Markdown(src)]);
        let tilde = "~~~\n<details>\nx\n</details>\n~~~\n";
        assert_eq!(segments(tilde), [Segment::Markdown(tilde)]);
    }

    #[test]
    fn malformed_details_stay_text_and_never_panic() {
        for src in [
            "<details",
            "<details</details>",
            "<details\n</details>",
            "<details foo</details>",
            "<detailsx>a</detailsx>",
            "</details><details>",
            "<details><summary>x</details>",
            "<details>\u{e9}</details>\u{e9}",
            "a <details>inline</details> b",
        ] {
            let got = segments(src);
            let rebuilt: usize = got
                .iter()
                .map(|s| match s {
                    Segment::Markdown(m) => m.len(),
                    Segment::Details { .. } => 0,
                })
                .sum();
            assert!(rebuilt <= src.len(), "{src:?}");
        }
        assert_eq!(
            segments("<details foo</details>"),
            [Segment::Markdown("<details foo</details>")]
        );
        assert_eq!(
            segments("a <details>inline</details> b"),
            [Segment::Markdown("a <details>inline</details> b")]
        );
        assert!(matches!(
            segments("<details><summary>x</details>")[0],
            Segment::Details {
                summary: "Details",
                ..
            }
        ));
    }
}
