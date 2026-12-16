//! One file in the Files tab.
//!
//! Text draws as chunks of [`CHUNK`] lines in a virtual list, each a rune-kit `CodeView` with
//! its line numbers, so a frame builds only the chunks near the viewport and a 50,000-line file
//! costs what a short one does. Colour comes from Rune's own highlighter (Pierre's Highlights,
//! the lexers OpenCode's desktop app and FTLL's diffs use), run over the whole file on a thread
//! of its own; its tokens are bound to the file's generation, so a reload or another file
//! drops a late result, and until they arrive the code draws plain. Markdown renders (with its
//! source a press away), images decode off the UI thread, and binary or very large files say
//! so and offer an editor instead.

use crate::i18n::Translate;
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};

use base64::Engine;
use ftll_design::theme::brand;
use ftll_protocol::files::{Body, FileContent, MAX_SAVE};
use rune::{El, GrowthSpec, Image, ImageCache, ScrollSpec, Span, SurfaceFit, col, el, memo, row};
use rune_kit::syntax::{Syntax, SyntaxTheme};

use crate::app::State;
use crate::theme::{self, Theme, glass, kit, space, text};

/// Lines per virtual row.
pub const CHUNK: usize = 128;
const SOURCE: rune::TextStyle = brand::mono(13., 400., 25.);
const GUTTER: rune::TextStyle = brand::mono(12., 400., 25.);
/// The widest the code view draws, in columns; longer lines are cut, and the viewer says so.
pub const MAX_COLUMNS: usize = 2_000;
/// The edit field's key, for focus.
pub const EDITOR: &str = "files-editor";
/// The viewer's key.
pub const VIEWER: &str = "files-viewer";

/// A token run: byte range in the file and its kind.
pub type Token = (u32, u32, Syntax);

/// What the file is, once read.
#[derive(Debug, Clone, PartialEq)]
pub enum Shown {
    Loading,
    Failed(String),
    Text,
    Markdown,
    Image,
    Binary,
    TooLarge { size: u64, limit: u64 },
}

pub struct Viewer {
    pub path: String,
    /// This open's generation: results for an older one are dropped.
    pub file: u64,
    /// The line to show first, from 1.
    pub line: Option<u32>,
    /// A one-shot jump once the read has supplied the code viewport.
    jump: Option<u32>,
    pub shown: Shown,
    pub hash: String,
    pub size: u64,
    pub text: Option<Arc<str>>,
    /// Where each line starts, in bytes.
    pub starts: Arc<Vec<usize>>,
    /// The longest line, in columns (a tab counts four).
    pub columns: usize,
    /// The highlighter's tokens for this generation, once in.
    pub tokens: Option<Arc<Vec<Token>>>,
    pub lang: Option<&'static str>,
    /// Markdown drawn as its source.
    pub source: bool,
    pub image: Option<Image>,
    image_kind: String,
    pub actual_size: bool,
    /// An image's bytes until the decoder takes them (headless scenes fold before it exists).
    image_bytes: Option<Vec<u8>>,
    /// The app was told the image decoded: once, so a shown image asks for no more frames.
    image_announced: bool,
    pub edit: Option<rune::TextEdit>,
    pub saving: Option<ftll_protocol::RequestId>,
    pub save_error: Option<String>,
    /// Bumped when what the code view draws changes (text, tokens), for its rows' memo.
    pub version: u64,
}

fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = Vec::with_capacity(text.len() / 32 + 1);
    starts.push(0);
    starts.extend(
        text.bytes()
            .enumerate()
            .filter(|(_, b)| *b == b'\n')
            .map(|(i, _)| i + 1),
    );
    if starts.len() > 1 && starts.last() == Some(&text.len()) {
        starts.pop();
    }
    starts
}

fn is_markdown(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.ends_with(".md") || lower.ends_with(".markdown") || lower.ends_with(".mdx")
}

impl Viewer {
    pub fn loading(path: &str, file: u64, line: Option<u32>) -> Self {
        Self {
            path: path.to_owned(),
            file,
            line,
            shown: Shown::Loading,
            hash: String::new(),
            size: 0,
            text: None,
            starts: Arc::default(),
            columns: 0,
            tokens: None,
            lang: rune_kit::syntax::lang_for_path(path),
            source: line.is_some(),
            jump: line,
            image: None,
            image_kind: String::new(),
            actual_size: false,
            image_bytes: None,
            image_announced: false,
            edit: None,
            saving: None,
            save_error: None,
            version: 0,
        }
    }

    fn reveal_line(&mut self, tx: &mut rune::Tx, line_h: f32) {
        if self.text.is_some()
            && let Some(line) = self.jump.take()
        {
            let row = (line.saturating_sub(1) as usize).min(self.lines().saturating_sub(1));
            tx.scroll_to_y("files-code-scroll", row as f32 * line_h);
        }
    }

    pub fn failed(&mut self, message: String) {
        self.shown = Shown::Failed(message);
    }

    /// Takes the machine's read: text gets its lines and a highlight on the way, an image its
    /// decode.
    pub fn loaded(&mut self, content: FileContent, work: &mut Work) {
        self.hash = content.hash;
        self.size = content.size;
        self.version += 1;
        match content.body {
            Body::Text { text } => {
                self.set_text(text, work);
                self.shown = if is_markdown(&self.path) {
                    Shown::Markdown
                } else {
                    Shown::Text
                };
            }
            Body::Image { base64, mime } => {
                match base64::engine::general_purpose::STANDARD.decode(base64.as_bytes()) {
                    Ok(bytes) => {
                        self.image_kind = mime.strip_prefix("image/").unwrap_or(&mime).to_ascii_uppercase();
                        self.image_bytes = Some(bytes);
                        self.shown = Shown::Image;
                        work.decode(self);
                    }
                    Err(_) => self.shown = Shown::Failed("The image's bytes didn't decode.".into()),
                }
            }
            Body::Binary => self.shown = Shown::Binary,
            Body::TooLarge { limit } => {
                self.shown = Shown::TooLarge {
                    size: self.size,
                    limit,
                }
            }
        }
    }

    fn set_text(&mut self, text: String, work: &mut Work) {
        let text: Arc<str> = Arc::from(text);
        self.starts = Arc::new(line_starts(&text));
        self.columns = text
            .split('\n')
            .map(|line| line.chars().map(|c| if c == '\t' { 4 } else { 1 }).sum::<usize>())
            .max()
            .unwrap_or(0);
        self.tokens = None;
        if let Some(lang) = self.lang {
            work.highlight(self.file, self.version, lang, text.clone());
        }
        self.text = Some(text);
    }

    /// A save went through: the file is the edit now, under its new hash.
    pub fn saved(&mut self, text: String, hash: String, size: u64, work: &mut Work) {
        self.hash = hash;
        self.size = size;
        self.version += 1;
        self.set_text(text, work);
    }

    /// Text small enough to edit and save here.
    pub fn editable(&self) -> bool {
        matches!(self.shown, Shown::Text | Shown::Markdown) && self.size as usize <= MAX_SAVE
    }

    pub fn lines(&self) -> usize {
        self.starts.len()
    }

    /// Chunk `i`'s byte range in the text, and its first line (from 0).
    pub fn chunk(&self, i: usize) -> (Range<usize>, usize) {
        let len = self.text.as_deref().map_or(0, str::len);
        let first = i * CHUNK;
        let start = self.starts.get(first).copied().unwrap_or(len);
        let end = self
            .starts
            .get(first + CHUNK)
            .map_or(len, |next| next.saturating_sub(1).max(start));
        (start..end, first)
    }

    /// Spans for chunk bytes `range`, from the tokens, coloured by `theme`.
    pub fn spans(&self, range: &Range<usize>, theme: &SyntaxTheme) -> Vec<Span> {
        let Some(tokens) = &self.tokens else {
            return Vec::new();
        };
        let from = tokens.partition_point(|t| (t.1 as usize) <= range.start);
        tokens[from..]
            .iter()
            .take_while(|t| (t.0 as usize) < range.end)
            .map(|&(a, b, kind)| {
                let a = (a as usize).max(range.start) - range.start;
                let b = (b as usize).min(range.end) - range.start;
                let mut span = Span::new(a, b);
                span.color = Some(theme.color(kind));
                span
            })
            .collect()
    }
}

/// Highlights finished on their thread, waiting for the UI: `(file, version, tokens)`.
type Done = Arc<Mutex<Vec<(u64, u64, Arc<Vec<Token>>)>>>;

/// The viewer's work off the UI thread: highlighting and image decodes.
#[derive(Default)]
pub struct Work {
    waker: Option<rune::Waker>,
    done: Done,
    pub(crate) images: Option<ImageCache>,
    /// Lex on the UI thread, for headless snapshots that must show colour in their one frame.
    pub inline: bool,
}

impl Work {
    pub fn set_waker(&mut self, waker: rune::Waker) {
        self.images = Some(ImageCache::new(waker.clone()));
        self.waker = Some(waker);
    }

    /// Lexes `text` as `lang` on a thread of its own.
    fn highlight(&mut self, file: u64, version: u64, lang: &'static str, text: Arc<str>) {
        let (done, waker) = (self.done.clone(), self.waker.clone());
        let run = move || {
            let tokens = Arc::new(tokens_of(lang, &text));
            done.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push((file, version, tokens));
            if let Some(waker) = waker {
                waker();
            }
        };
        if self.inline {
            run();
        } else {
            let _ = std::thread::Builder::new()
                .name("ftll-highlight".into())
                .spawn(run);
        }
    }

    /// Starts decoding the viewer's image, once there is a decoder.
    fn decode(&self, viewer: &mut Viewer) {
        if let Some(cache) = &self.images
            && let Some(bytes) = viewer.image_bytes.take()
        {
            viewer.image = Some(cache.load(bytes));
        }
    }

    /// Takes finished highlights for the open file's current version; drops the rest. True
    /// when the viewer changed.
    pub fn poll(&mut self, viewer: Option<&mut Viewer>) -> bool {
        let finished = std::mem::take(&mut *self.done.lock().unwrap_or_else(PoisonError::into_inner));
        let Some(viewer) = viewer else { return false };
        if viewer.image_bytes.is_some() {
            self.decode(viewer);
        }
        let mut changed = false;
        for (file, version, tokens) in finished {
            if file == viewer.file && version == viewer.version {
                viewer.tokens = Some(tokens);
                changed = true;
            }
        }
        if changed {
            viewer.version += 1;
        }
        // A decode that finished redraws once; a shown image asks for no more frames.
        let decoded = !viewer.image_announced && viewer.image.as_ref().is_some_and(|i| i.is_ready());
        if decoded {
            viewer.image_announced = true;
        }
        changed || decoded
    }
}

/// The whole file's tokens, as Rune's highlighter lexes them.
pub fn tokens_of(lang: &str, text: &str) -> Vec<Token> {
    let Some(lang) = rune_highlights::Lang::from_name(lang) else {
        return Vec::new();
    };
    let mut highlighter = rune_highlights::Highlighter::new();
    highlighter
        .highlight(lang, text)
        .into_iter()
        .filter_map(|(range, token)| {
            let kind = rune_kit::syntax::kind(token)?;
            Some((range.start as u32, range.end as u32, kind))
        })
        .collect()
}

/// The code: every chunk a virtual row (its line numbers, then its lines unwrapped), all in one
/// viewport that scrolls both ways, so chunks move sideways together as an editor's lines do.
/// The content is as wide as the longest line, measured once when the file was read.
fn code(th: &Theme, v: &Viewer, width: f32) -> El {
    let count = v.lines().div_ceil(CHUNK).max(1);
    let digits = v.lines().max(1).to_string().len().max(2);
    let style = th.text(SOURCE);
    let advance = rune::text::measure("0", &[], style, None).0;
    let gutter = (digits as f32 * advance + 2.0 * space::X3).ceil();
    let columns = v.columns.min(MAX_COLUMNS);
    let content = (gutter + space::X3 * 2.0 + columns as f32 * advance)
        .ceil()
        .max(width);
    let line_h = style.line_height;
    let file = v.file;
    let version = (file, v.version, theme::key(th));
    let theme = *th;
    let lines = v.lines();
    col()
        .key("files-code-scroll")
        .on_mount(move |s: &mut State, tx: &mut rune::Tx| {
            if let Some(v) = s.files.viewer.as_mut().filter(|v| v.file == file) {
                v.reveal_line(tx, line_h);
            }
        })
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .scroll_xy()
        .child(
            col()
                .key("files-code")
                .w(content)
                .py(space::X2)
                .growth(GrowthSpec::default())
                .virtual_rows(
                    count,
                    line_h * CHUNK as f32,
                    |_: &State, i| std::borrow::Cow::Owned(format!("chunk-{i}")),
                    move |s: &State, i| {
                        let Some(v) = &s.files.viewer else { return el() };
                        memo(
                            format!("code-{}-{i}", v.file),
                            (v.version, theme::key(&theme)),
                            || chunk(&theme, v, i, digits, gutter),
                        )
                    },
                )
                .virtual_row_heights(move |_: &State, i| {
                    let rows = lines.saturating_sub(i * CHUNK).clamp(1, CHUNK);
                    rows as f32 * line_h
                })
                .virtual_rows_version(version),
        )
}

/// Chunk `i`: its line numbers in a column `gutter` wide, then its lines, coloured once the
/// highlighter's tokens are in.
fn chunk(th: &Theme, v: &Viewer, i: usize, digits: usize, gutter: f32) -> El {
    let Some(text) = v.text.as_deref() else {
        return el();
    };
    let (range, first) = v.chunk(i);
    let p = brand::palette(th);
    let syntax = kit::syntax_theme(th, &kit::kit(th))
        .with(Syntax::Keyword, p.chart_3)
        .with(Syntax::Comment, p.muted_foreground);
    let spans = v.spans(&range, &syntax);
    let lines = v.lines().saturating_sub(first).min(CHUNK);
    let mut numbers = String::with_capacity(lines * (digits + 1));
    for n in first + 1..=first + lines {
        use std::fmt::Write as _;
        let _ = writeln!(numbers, "{n:>digits$}");
    }
    numbers.pop();
    row()
        .key(format!("chunk-{i}"))
        .items_start()
        .child(
            text::line(th, numbers, GUTTER)
                .color(p.muted_foreground)
                .w(gutter)
                .px(space::X3)
                .selectable(false),
        )
        .child(
            text::line(th, &text[range], SOURCE)
                .color(p.foreground)
                .spans(spans)
                .px(space::X3)
                .selectable(true),
        )
}

/// The viewer's body for what the file is.
pub fn body(s: &State, th: &Theme, width: f32) -> El {
    let Some(v) = &s.files.viewer else { return el() };
    let note = |fact: &str, sentence: String| {
        col()
            .key("files-note")
            .w_full()
            .padding(space::X5)
            .gap(space::X2)
            .child(text::line(th, fact, text::UI_STRONG).color(th.ink))
            .child(text::para(th, sentence, text::UI).color(th.ink2))
    };
    if let Some(edit) = &v.edit {
        return editor(th, v, edit);
    }
    match &v.shown {
        Shown::Loading => note(th.tr("Loading"), th.tr("Reading the file on its machine.").into()),
        Shown::Failed(message) => note(th.tr("Couldn't open this file"), message.clone()),
        Shown::Binary => note(
            th.tr("Not shown here"),
            th.tr("This file isn't text, so it can't be shown here. Open it in an editor instead.")
                .into(),
        ),
        Shown::TooLarge { size, limit } => note(
            th.tr("Too large to show here"),
            localized!(
                th,
                "This file is {}, over the {} the viewer opens. Open it in an editor instead.",
                "El archivo ocupa {} y el visor admite hasta {}. Ábrelo en un editor.",
                bytes(*size),
                bytes(*limit)
            ),
        ),
        Shown::Markdown if !v.source => {
            let Some(text) = v.text.as_deref() else {
                return el();
            };
            let theme = *th;
            col()
                .key("files-markdown-scroll")
                .w_full()
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec { stick_bottom: false })
                .child(memo(
                    format!("markdown-{}", v.file),
                    (v.version, theme::key(&theme)),
                    || {
                        col()
                            .key("files-markdown")
                            .w_full()
                            .child(crate::thread::markdown::file(&theme, text))
                    },
                ))
        }
        Shown::Text | Shown::Markdown => {
            let cut = (v.columns > MAX_COLUMNS).then(|| {
                text::para(
                    th,
                    localized!(th, "Lines past {} characters are cut here. Open the file in an editor to see them whole.", "Se recortan las líneas de más de {} caracteres. Abre el archivo en un editor para verlas completas.",
                        MAX_COLUMNS
                    ),
                    text::FIGURE,
                )
                .key("files-cut")
                .color(th.ink3)
                .px(space::X4)
                .py(space::X2)
            });
            col()
                .key("files-code-view")
                .w_full()
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .children(cut)
                .child(code(th, v, width))
        }
        Shown::Image => image(th, v),
    }
}

fn image(th: &Theme, v: &Viewer) -> El {
    let p = brand::palette(th);
    let mut body = col()
        .key("files-image-view")
        .w_full()
        .grow(1.)
        .shrink()
        .min_h(0.)
        .gap(space::X4);
    let Some(picture) = v.image.as_ref().filter(|i| i.is_ready() && i.error().is_none()) else {
        let note = if v.image.as_ref().is_some_and(|i| i.error().is_some()) {
            th.tr("This image couldn't be decoded.")
        } else {
            th.tr("Decoding")
        };
        return body.child(text::line(th, note, text::UI).color(p.muted_foreground));
    };
    let [w, h] = picture.intrinsic_size().unwrap_or_default();
    let picture = el()
        .key("files-image")
        .pixels_fit(picture.pixels(), SurfaceFit::Fit); // design: the open file, decoded by Rune
    let stage = col().w_full().grow(1.).shrink().min_h(0.).fill(p.well);
    body = body.child(if v.actual_size {
        stage
            .key("files-image-actual")
            .scroll(ScrollSpec { stick_bottom: false })
            .scroll_xy()
            .child(picture.size(w, h))
    } else {
        stage
            .key("files-image-fit")
            .padding(space::X4)
            .child(picture.w_full().h_full())
    });
    let details = format!("{w:.0} × {h:.0} · {} · {}", v.image_kind, bytes(v.size));
    body.child(
        row()
            .w_full()
            .center_y()
            .gap(space::X2)
            .child(
                text::clipped(th, details, brand::mono(12., 400., 18.))
                    .color(p.muted_foreground)
                    .grow(1.)
                    .shrink()
                    .min_w(0.),
            )
            .child(theme::parts::segmented_on(
                th,
                "files-zoom",
                &["100%", th.tr("Fit")],
                usize::from(!v.actual_size),
                |s: &mut State, n| {
                    if let Some(v) = &mut s.files.viewer {
                        v.actual_size = n == 0;
                    }
                },
            )),
    )
}

fn editor(th: &Theme, v: &Viewer, edit: &rune::TextEdit) -> El {
    let field = rune_kit::CodeEditor::new(edit)
        .language_opt(v.lang.map(str::to_owned))
        .on_edit(
            |s: &mut State| match s.files.viewer.as_mut().and_then(|v| v.edit.as_mut()) {
                Some(edit) => edit,
                None => &mut s.git.scratch,
            },
        )
        .style(th.text(brand::CODE))
        .build(&kit::kit(th))
        .key(EDITOR);
    let mut out = col().key("files-edit").w_full().grow(1.0).shrink().min_h(0.0);
    if let Some(error) = &v.save_error {
        out = out.child(
            row()
                .key("files-save-error")
                .w_full()
                .px(space::X4)
                .py(space::X2)
                .gap(space::X2)
                .border_sides(glass::BOTTOM, th.line)
                .child(crate::theme::parts::mark(th, crate::theme::Status::Failed))
                .child(
                    text::para(th, error.clone(), text::UI)
                        .color(th.ink)
                        .grow(1.0)
                        .shrink(),
                )
                .child(
                    theme::button(
                        th,
                        "files-reload",
                        th.tr("Reload"),
                        crate::theme::parts::Tone::Quiet,
                    )
                    .on_press(|s: &mut State| s.files_reload()),
                ),
        );
    }
    let p = brand::palette(th);
    let saving = v.saving.is_some();
    out.gap(space::X4)
        .child(
            col()
                .key("files-edit-well")
                .w_full()
                .grow(1.)
                .shrink()
                .min_h(0.)
                .fill(p.well)
                .border(1., p.border)
                .radius(brand::RADIUS_CARD)
                .padding(space::X3)
                .child(field),
        )
        .child(
            row()
                .w_full()
                .gap(space::X2)
                .pt(18.)
                .center_y()
                .border_sides(glass::TOP, p.border)
                .child(el().grow(1.))
                .child(
                    theme::button(th, "files-cancel", th.tr("Discard"), theme::parts::Tone::Quiet)
                        .disabled(saving)
                        .on_press(State::files_cancel_edit),
                )
                .child(
                    theme::button_keys(
                        th,
                        "files-save",
                        if saving {
                            th.tr("Saving")
                        } else {
                            th.tr("Save changes")
                        },
                        theme::parts::Tone::Primary,
                        theme::parts::Keys::Text("⌘S"),
                    )
                    .disabled(saving)
                    .on_press(State::files_save),
                ),
        )
}

/// A size in the units people read: 512 bytes, 12 KB, 4.0 MB.
pub fn bytes(n: u64) -> String {
    const KB: u64 = 1024;
    const MB: u64 = 1024 * 1024;
    if n >= MB {
        format!("{:.1} MB", n as f64 / MB as f64)
    } else if n >= KB {
        format!("{} KB", n.div_ceil(KB))
    } else {
        format!("{n} bytes")
    }
}
