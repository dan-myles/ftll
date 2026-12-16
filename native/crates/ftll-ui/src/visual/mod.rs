//! Agents' visuals (V1) in the transcript. An agent's `ftll_visual` call is drawn as a card:
//! its title, its actions (expand, copy the source, save as PNG, open in the browser), and the
//! visual itself.
//!
//! - A **chart** is drawn natively from its spec (`ftll-chart`), in the theme's colours.
//! - **HTML** is rendered by the commander (`visual.render`) to a PNG at the card's width and
//!   theme, fetched as a blob and decoded off the UI thread. A render is keyed by the item, the
//!   theme and the width, so a theme flip or a resize asks for a new one; until it lands the
//!   card holds a quiet placeholder of the height the agent hinted, and a render that fails says
//!   why and offers its source.
//!
//! The view never sends: it notes the renders it wants ([`VisualUi::want`]) and [`poll`] asks
//! for them. Results are bound to their key, so a late reply for an old width or theme is kept
//! for if it comes back and never drawn in the wrong place.

use crate::i18n::Translate;
pub mod chart;
pub mod scenes;
#[cfg(test)]
mod tests;

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use ftll_client::Update;
use ftll_design::theme::brand::{self, palette};
use ftll_protocol::visual::{Command as VisualCommand, Reply as VisualReply, Source, TOOL};
use ftll_protocol::{Command, ItemStatus, Reply, RequestId, TurnItem, TurnItemBody, TurnItemId};
use rune::{El, FileDialogOptions, Image, ImageCache, SurfaceFit, Tx, col, el, row};

use crate::app::State;
use crate::theme::{Status, Theme, glass, icon, motion, parts, radius, size, space, text};

/// Widths are asked for in steps of this many points, so a window being resized asks for a few
/// renders, not one a frame. The image is drawn at the card's width either way.
const WIDTH_STEP: f32 = 40.0;
/// The tallest a visual draws inline; taller ones show the top and expand to the rest.
const INLINE_MAX: f32 = 720.0;
/// The placeholder's height when the agent gave no hint.
const PLACEHOLDER: f32 = 160.0;
/// The source a failed visual shows, at most.
const SOURCE_SHOWN: usize = 4_000;
/// Renders kept decoded at once; the least recently drawn go first.
const KEPT: usize = 48;

/// Whether `body` is a visual: an `ftll_visual` call whose arguments are a visual's.
pub fn is_visual(body: &TurnItemBody) -> bool {
    source(body).is_some()
}

fn source(body: &TurnItemBody) -> Option<Source> {
    match body {
        TurnItemBody::Tool { name, input, .. } if name == TOOL => Source::of_tool(name, input),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Key {
    pub item: TurnItemId,
    pub dark: bool,
    pub width: u32,
}

enum Render {
    /// Asked for; the reply hasn't come.
    Asked,
    /// The reply came; its blob is on its way.
    Fetching {
        width: u32,
        height: u32,
        cut: bool,
    },
    /// The PNG, decoding or decoded.
    Shown {
        image: Image,
        bytes: Arc<[u8]>,
        width: u32,
        height: u32,
        cut: bool,
        drawn: u64,
        /// Whether the app has been told the decode finished.
        announced: bool,
    },
    Failed(String),
}

/// A blob fetched for a render: its bytes, or why not.
type Fetched = (Key, Result<Vec<u8>, String>);

enum Asked {
    Render(Key),
    Open,
}

/// What a save is waiting for: the bytes of this key.
struct Saving {
    key: Key,
    name: String,
}

#[derive(Default)]
pub struct VisualUi {
    renders: HashMap<Key, Render>,
    asked: HashMap<RequestId, Asked>,
    /// Renders a view wanted that nobody has asked for yet, with their sources.
    wanted: RefCell<Vec<(Key, Source)>>,
    /// The width visual cards were last laid out at.
    pub width: f32,
    cache: Option<ImageCache>,
    waker: Option<rune::Waker>,
    /// Blobs fetched off the UI thread, for [`poll`] to decode.
    fetched: Arc<Mutex<Vec<Fetched>>>,
    /// The visual open full size.
    pub(crate) expanded: Option<(TurnItemId, Arc<Source>)>,
    show_source: bool,
    copying: Option<Key>,
    copy_error: Option<String>,
    saving: Option<Saving>,
    /// A link to open in the browser, for [`poll`], which has the `Tx` to open it.
    opening: Option<String>,
    /// How the last save or open went, when it failed.
    pub note: Option<String>,
    /// A save's outcome from its writer thread.
    saved: Arc<Mutex<Option<Result<(), String>>>>,
    draws: std::cell::Cell<u64>,
}

impl VisualUi {
    pub fn set_cache(&mut self, cache: ImageCache, waker: rune::Waker) {
        self.cache = Some(cache);
        self.waker = Some(waker);
    }

    fn inline_width(&self) -> f32 {
        if self.width > 0. {
            self.width
        } else {
            size::MEASURE
        }
    }

    /// The width to render at for a card `width` points wide.
    pub fn bucket(width: f32) -> u32 {
        let w = (width / WIDTH_STEP).floor() * WIDTH_STEP;
        (w as u32).clamp(ftll_protocol::visual::WIDTH.0, ftll_protocol::visual::WIDTH.1)
    }

    /// Notes that a view wants `key` drawn: [`poll`] asks for it unless it is known already.
    fn want(&self, key: &Key, source: &Source) {
        if self.renders.contains_key(key) {
            return;
        }
        let mut wanted = self.wanted.borrow_mut();
        if !wanted.iter().any(|(k, _)| k == key) {
            wanted.push((key.clone(), source.clone()));
        }
    }

    fn shown(&self, key: &Key) -> Option<(&Image, u32, u32, bool)> {
        match self.renders.get(key)? {
            Render::Shown {
                image,
                width,
                height,
                cut,
                ..
            } if image.is_ready() && image.error().is_none() => {
                self.draws.set(self.draws.get() + 1);
                Some((image, *width, *height, *cut))
            }
            _ => None,
        }
    }

    fn failed(&self, th: &Theme, key: &Key) -> Option<String> {
        match self.renders.get(key)? {
            Render::Failed(why) => Some(why.clone()),
            Render::Shown { image, .. } => image.error().map(|e| {
                localized!(
                    th,
                    "the picture couldn't be decoded: {e}",
                    "no se pudo decodificar la imagen: {e}"
                )
            }),
            _ => None,
        }
    }

    /// What the memo of a card showing `key` must change with.
    fn state_of(&self, key: &Key) -> u8 {
        match self.renders.get(key) {
            None => 0,
            Some(Render::Asked) => 1,
            Some(Render::Fetching { .. }) => 2,
            Some(Render::Shown { image, .. }) if image.is_ready() => 4,
            Some(Render::Shown { .. }) => 3,
            Some(Render::Failed(_)) => 5,
        }
    }

    /// Scenes: `bytes` (a PNG) shown for `item` in a theme at the measure, decoded before this
    /// returns, as if the commander had rendered it.
    pub fn preload(&mut self, cache: &ImageCache, item: &TurnItemId, dark: bool, bytes: &[u8]) {
        let bytes: Arc<[u8]> = bytes.into();
        let image = cache.load(bytes.clone());
        let _ = image.wait();
        let be = |at: usize| {
            bytes
                .get(at..at + 4)
                .map_or(0, |b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
        };
        let key = Key {
            item: item.clone(),
            dark,
            width: Self::bucket(size::MEASURE),
        };
        let render = Render::Shown {
            image,
            bytes: bytes.clone(),
            width: be(16),
            height: be(20),
            cut: false,
            drawn: 0,
            announced: true,
        };
        self.renders.insert(key, render);
    }

    /// Forgets every render, as after a restart; the cache and waker stay.
    pub fn forget(&mut self) {
        self.renders.clear();
        self.asked.clear();
    }

    /// Scenes: the render of `item` in a theme at the measure failed, saying `why`.
    pub fn fail(&mut self, item: &TurnItemId, dark: bool, why: &str) {
        let key = Key {
            item: item.clone(),
            dark,
            width: Self::bucket(size::MEASURE),
        };
        self.renders.insert(key, Render::Failed(why.to_owned()));
    }

    /// Drops decoded renders past [`KEPT`], the least recently drawn first.
    fn evict(&mut self) {
        let mut shown: Vec<(u64, Key)> = self
            .renders
            .iter()
            .filter_map(|(k, r)| match r {
                Render::Shown { drawn, .. } => Some((*drawn, k.clone())),
                _ => None,
            })
            .collect();
        if shown.len() <= KEPT {
            return;
        }
        shown.sort_by_key(|(d, _)| *d);
        for (_, key) in shown.into_iter().take(self.renders.len().saturating_sub(KEPT)) {
            self.renders.remove(&key);
        }
    }
}

impl State {
    fn visual_key(&self, item: &TurnItemId, width: u32, dark: bool) -> Key {
        Key {
            item: item.clone(),
            dark,
            width,
        }
    }

    pub(crate) fn shows_visual_render(&self, request: &RequestId) -> bool {
        matches!(self.visuals.asked.get(request), Some(Asked::Render(_)))
    }

    /// Replies to `visual.*`.
    pub(crate) fn visual_update(&mut self, update: &Update) {
        let language = self.keys.remembered.language;
        let (request, outcome) = match update {
            Update::Replied { request, reply } => (request, Ok(reply)),
            Update::Failed { request, error, .. } => (request, Err(error)),
            _ => return,
        };
        let Some(asked) = self.visuals.asked.remove(request) else {
            return;
        };
        match (asked, outcome) {
            (
                Asked::Render(key),
                Ok(Reply::Visual(VisualReply::Rendered {
                    blob,
                    width,
                    height,
                    cut,
                    ..
                })),
            ) => {
                let receiver = self.outbox.as_ref().and_then(|o| o.get_blob(blob.clone()));
                let Some(receiver) = receiver else {
                    self.visuals.renders.insert(
                        key,
                        Render::Failed(language.tr("this connection can't fetch pictures").into()),
                    );
                    return;
                };
                self.visuals.renders.insert(
                    key.clone(),
                    Render::Fetching {
                        width: *width,
                        height: *height,
                        cut: *cut,
                    },
                );
                let slot = self.visuals.fetched.clone();
                let waker = self.visuals.waker.clone();
                // Waits off the UI thread; `poll` picks it up.
                let _ = std::thread::Builder::new()
                    .name("ftll-visual-blob".into())
                    .spawn(move || {
                        let bytes = match receiver.blocking_recv() {
                            Ok(Ok(bytes)) => Ok(bytes),
                            Ok(Err(error)) => Err(error.message),
                            Err(_) => Err(language.tr("the connection closed").into()),
                        };
                        slot.lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .push((key, bytes));
                        if let Some(waker) = waker {
                            waker();
                        }
                    });
            }
            (Asked::Render(key), Ok(_)) => {
                self.visuals.renders.insert(
                    key,
                    Render::Failed(language.tr("the construct answered something else").into()),
                );
            }
            (Asked::Render(key), Err(error)) => {
                self.visuals
                    .renders
                    .insert(key, Render::Failed(error.message.clone()));
            }
            (Asked::Open, Ok(Reply::Visual(VisualReply::Link { url, .. }))) => {
                self.visuals.opening = Some(url.clone());
            }
            (Asked::Open, Ok(_)) => {}
            (Asked::Open, Err(error)) => {
                self.visuals.note = Some(localized!(
                    language,
                    "Couldn't open it in the browser: {}",
                    "No se pudo abrir en el navegador: {}",
                    error.message
                ));
            }
        }
    }

    fn visual_source(&self, item: &TurnItemId) -> Option<Source> {
        let view = self.thread()?;
        let found = view.items.iter().find(|i| &i.id == item)?;
        source(&found.body)
    }

    fn request_render(&mut self, key: Key, source: Source, retry: bool) -> bool {
        match self.visuals.renders.get(&key) {
            None => {}
            Some(Render::Failed(_)) if retry => {}
            Some(Render::Shown { image, .. }) if retry && image.error().is_some() => {}
            _ => return false,
        }
        let command = Command::Visual(VisualCommand::Render {
            source,
            dark: key.dark,
            width: key.width,
            retry,
        });
        let Some(id) = self.send(command) else {
            return false;
        };
        self.visuals.asked.insert(id, Asked::Render(key.clone()));
        self.visuals.renders.insert(key, Render::Asked);
        true
    }

    /// Opens the visual full size, or closes it.
    pub fn expand_visual(&mut self, item: Option<TurnItemId>) {
        self.visuals.expanded = item.and_then(|id| {
            let source = self.visual_source(&id)?;
            Some((id, Arc::new(source)))
        });
        self.visuals.show_source = false;
        self.visuals.copying = None;
        self.visuals.copy_error = None;
    }

    /// Opens the visual in the system browser, from a short-lived commander link.
    pub fn open_visual(&mut self, item: TurnItemId, dark: bool) {
        let Some(source) = self.visual_source(&item) else {
            return;
        };
        if let Some(id) = self.send(Command::Visual(VisualCommand::Open { source, dark })) {
            self.visuals.asked.insert(id, Asked::Open);
        }
    }

    /// Saves the visual as a PNG, in the theme it shows in: the render the card has, or one asked
    /// for now (a chart has none until then).
    pub fn save_visual(&mut self, item: TurnItemId, dark: bool) {
        let Some(source) = self.visual_source(&item) else {
            return;
        };
        let width = VisualUi::bucket(self.visuals.inline_width());
        let key = self.visual_key(&item, width, dark);
        let name = file_name(source.title());
        self.visuals.saving = Some(Saving {
            key: key.clone(),
            name,
        });
        self.visuals.note = None;
        if !self.visuals.renders.contains_key(&key) {
            self.visuals.want(&key, &source);
        }
    }
}

/// `title` as a file name: letters, digits and dashes, `.png`.
fn file_name(title: &str) -> String {
    let mut name: String = title
        .chars()
        .map(|c| {
            if c.is_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    while name.contains("--") {
        name = name.replace("--", "-");
    }
    let name = name.trim_matches('-');
    format!("{}.png", if name.is_empty() { "visual" } else { name })
}

/// The app's poll: asks for wanted renders, decodes fetched ones, and runs saves and opens.
pub fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let mut changed = false;
    let wanted: Vec<(Key, Source)> = s.visuals.wanted.borrow_mut().drain(..).collect();
    for (key, source) in wanted {
        changed |= s.request_render(key, source, false);
    }
    let fetched: Vec<_> =
        std::mem::take(&mut *s.visuals.fetched.lock().unwrap_or_else(PoisonError::into_inner));
    for (key, bytes) in fetched {
        let Some(Render::Fetching { width, height, cut }) = s.visuals.renders.get(&key) else {
            continue;
        };
        let (width, height, cut) = (*width, *height, *cut);
        let render = match (bytes, s.visuals.cache.as_ref()) {
            (Ok(bytes), Some(cache)) => {
                let bytes: Arc<[u8]> = bytes.into();
                Render::Shown {
                    image: cache.load(bytes.clone()),
                    bytes,
                    width,
                    height,
                    cut,
                    drawn: s.visuals.draws.get(),
                    announced: false,
                }
            }
            (Ok(_), None) => Render::Failed(s.tr("pictures can't be shown here").into()),
            (Err(why), _) => Render::Failed(why),
        };
        s.visuals.renders.insert(key, render);
        changed = true;
    }
    for render in s.visuals.renders.values_mut() {
        if let Render::Shown { image, announced, .. } = render
            && !*announced
            && image.is_ready()
        {
            *announced = true;
            changed = true;
        }
    }
    s.visuals.evict();
    if let Some(key) = &s.visuals.copying {
        match s.visuals.renders.get(key) {
            Some(Render::Shown { bytes, .. }) => {
                let id = key.item.clone();
                if let Some(image) = rune::ClipboardImage::from_png(bytes.clone()) {
                    tx.copy_rich_then(
                        rune::ClipboardContent::new("").with_image(image),
                        move |s: &mut State, result, _| {
                            if s.visuals.expanded.as_ref().is_some_and(|(item, _)| item == &id)
                                && result.is_err()
                            {
                                s.visuals.copy_error = Some(s.tr("Couldn't copy the image.").into());
                            }
                        },
                    );
                } else {
                    s.visuals.copy_error = Some(s.tr("Couldn't copy the image.").into());
                }
                s.visuals.copying = None;
                changed = true;
            }
            Some(Render::Failed(why)) => {
                s.visuals.copy_error = Some(why.clone());
                s.visuals.copying = None;
                changed = true;
            }
            _ => {}
        }
    }
    // A save whose bytes are here asks where to put them.
    let ready = s
        .visuals
        .saving
        .as_ref()
        .and_then(|saving| match s.visuals.renders.get(&saving.key) {
            Some(Render::Shown { bytes, .. }) => Some(Ok(bytes.clone())),
            Some(Render::Failed(why)) => Some(Err(why.clone())),
            _ => None,
        });
    if let Some(ready) = ready
        && let Some(saving) = s.visuals.saving.take()
    {
        match ready {
            Ok(bytes) => {
                let options = FileDialogOptions {
                    title: s.tr("Save visual").into(),
                    file_name: Some(saving.name),
                    filters: vec![("PNG image".into(), vec!["png".into()])],
                    ..FileDialogOptions::default()
                };
                save_image(s, tx, options, bytes);
            }
            Err(why) => {
                s.visuals.note = Some(localized!(
                    s,
                    "Couldn't save it: {why}",
                    "No se pudo guardar: {why}"
                ))
            }
        }
        changed = true;
    }
    if let Some(Err(why)) = s
        .visuals
        .saved
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take()
    {
        s.visuals.note = Some(localized!(
            s,
            "Couldn't save it: {why}",
            "No se pudo guardar: {why}"
        ));
        changed = true;
    }
    if let Some(url) = s.visuals.opening.take() {
        if tx.open_url(&url).is_err() {
            s.visuals.note = Some(s.tr("Couldn't open the browser.").into());
        }
        changed = true;
    }
    // A decode finishing redraws its card: the card's memo carries its state.
    changed
}

/// Use Rune’s save panel for both rendered visuals and original image artifacts.
pub(crate) fn save_image(s: &mut State, tx: &mut Tx, options: FileDialogOptions, bytes: Arc<[u8]>) {
    s.visuals.note = None;
    let slot = s.visuals.saved.clone();
    let waker = s.visuals.waker.clone();
    tx.pick_save_file(options, move |_: &mut State, picked, _| {
        let Ok(Some(handle)) = picked else { return };
        // The platform's save panel gave a handle the user chose; writing it is a
        // blocking call, so it happens on its own thread.
        let _ = std::thread::Builder::new()
            .name("ftll-visual-save".into())
            .spawn(move || {
                let outcome = handle.write_bytes(&bytes).map_err(|e| e.to_string());
                *slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(outcome);
                if let Some(waker) = waker {
                    waker();
                }
            });
    });
}

/// Escape closes the expanded visual.
pub fn on_key(s: &mut State, key: &rune::KeyEvent) -> bool {
    if key.key == rune::Key::Escape && s.visuals.expanded.is_some() {
        s.expand_visual(None);
        return true;
    }
    false
}

fn action(th: &Theme, key: String, i: &'static rune::Icon, label: &str) -> El {
    parts::icon_button_at(th, i, label, size::CHIP).key(key)
}

/// A card's action: there when the card is under the pointer, quiet otherwise (§19).
fn card_action(th: &Theme, key: String, i: &'static rune::Icon, label: &str) -> El {
    action(th, key, i, label).group_opacity(0.0, 1.0)
}

fn source_text(source: &Source) -> String {
    match source {
        Source::Html { html, .. } => html.clone(),
        Source::Chart { spec, .. } => serde_json::to_string_pretty(spec).unwrap_or_default(),
    }
}

fn source_button(th: &Theme, key: &str, open: bool) -> El {
    let label = if open {
        th.tr("Hide source")
    } else {
        th.tr("View source")
    };
    crate::theme::button(th, key, label, parts::Tone::Secondary)
}

fn code(th: &Theme, key: String, source: &Source) -> El {
    let p = palette(th);
    let raw = source_text(source);
    let mut chars = raw.chars();
    let mut shown: String = chars.by_ref().take(SOURCE_SHOWN).collect();
    if chars.next().is_some() {
        shown.push('…');
    }
    motion::folded(
        col()
            .key(key)
            .w_full()
            .max_h(240.)
            .px(16.)
            .py(14.)
            .fill(p.well)
            .border(1., p.border)
            .radius(radius::CHOICE)
            .scroll(rune::ScrollSpec { stick_bottom: false })
            .child(
                text::para(th, shown, brand::CODE)
                    .color(p.foreground)
                    .wrap_anywhere()
                    .selectable(true),
            ),
    )
}

fn copy_source(th: &Theme, id: &TurnItemId, source: &Source) -> El {
    let copy = source_text(source);
    card_action(th, format!("visual-copy-{id}"), &icon::COPY, th.tr("Copy source"))
        .on_press_tx(move |_: &mut State, tx: &mut Tx| tx.copy(copy.clone()))
}

fn controls(s: &State, th: &Theme, id: &TurnItemId, source: &Source, table: bool) -> El {
    let dark = th.dark;
    let (expand, save, browser) = (id.clone(), id.clone(), id.clone());
    let mut bar = row().gap(10.).center_y();
    if matches!(source, Source::Html { .. }) {
        bar = bar.w_full();
    }
    if table {
        bar = bar
            .child(
                crate::theme::button(
                    th,
                    &format!("visual-open-{id}"),
                    th.tr("Open in browser"),
                    parts::Tone::Secondary,
                )
                .on_press(move |s: &mut State| s.open_visual(browser.clone(), dark)),
            )
            .child(el().grow(1.));
    } else {
        if let Source::Html { title, .. } = source {
            bar = bar.child(
                text::clipped(th, title, text::ACTIVITY)
                    .color(palette(th).muted_foreground)
                    .grow(1.)
                    .shrink(),
            );
        }
        bar = bar.child(
            card_action(
                th,
                format!("visual-open-{id}"),
                &icon::EXTERNAL_LINK,
                th.tr("Open in browser"),
            )
            .on_press(move |s: &mut State| s.open_visual(browser.clone(), dark)),
        );
    }
    bar = bar.child(copy_source(th, id, source)).child(
        card_action(
            th,
            format!("visual-save-{id}"),
            &icon::DOWNLOAD,
            th.tr("Save as PNG"),
        )
        .on_press(move |s: &mut State| s.save_visual(save.clone(), dark)),
    );
    let key = format!("visual-source-{id}");
    if matches!(source, Source::Html { .. }) && (!table || s.transcript.is_expanded(&key)) {
        bar = bar.child(
            source_button(th, &key, s.transcript.is_expanded(&key))
                .on_press(move |s: &mut State| s.toggle(&key)),
        );
    }
    bar.child(
        action(
            th,
            format!("visual-expand-{id}"),
            &icon::MAXIMIZE_2,
            th.tr("Expand"),
        )
        .on_press(move |s: &mut State| s.expand_visual(Some(expand.clone()))),
    )
}

/// A visual replaces its tool row in the transcript.
pub fn item(item: &TurnItem, s: &State, th: &Theme) -> Option<El> {
    let source = source(&item.body)?;
    let TurnItemBody::Tool { output, .. } = &item.body else {
        return None;
    };
    let id = &item.id;
    let width = s.visuals.inline_width();
    let figure = col()
        .key(format!("visual-{id}"))
        .role("figure")
        .label(source.title().trim().to_owned())
        .w_full()
        .gap(24.)
        .hover_group()
        .on_layout(|s: &mut State, rect: [f32; 4]| {
            if (rect[2] - s.visuals.width).abs() >= 1. {
                s.visuals.width = rect[2];
            }
        });
    let key = s.visual_key(id, VisualUi::bucket(width), th.dark);
    let content = match item.status {
        ItemStatus::Running => placeholder(th, &source, th.tr("Posting")),
        // A failed tool call has no local render until the reader requests one.
        // Its recorded outcome stays intact even if the preview later succeeds.
        ItemStatus::Failed if s.visuals.shown(&key).is_none() => {
            if let Some(why) = s.visuals.failed(th, &key) {
                failed(s, th, id, &why, &source)
            } else if s.visuals.renders.contains_key(&key) {
                placeholder(th, &source, th.tr("Rendering"))
            } else {
                failed(
                    s,
                    th,
                    id,
                    output.as_deref().unwrap_or(th.tr("The agent's call failed.")),
                    &source,
                )
            }
        }
        ItemStatus::Failed | ItemStatus::Completed => match &source {
            Source::Chart { spec, title } => match ftll_chart::Spec::checked(spec) {
                Err(why) => failed(s, th, id, &why, &source),
                Ok(spec) => {
                    let p = palette(th);
                    let counts = chart::counts(th, id.as_str(), &spec, width);
                    let head = row()
                        .w_full()
                        .gap(12.)
                        .center_y()
                        .child(
                            text::clipped(th, title, brand::SECTION)
                                .color(p.foreground)
                                .grow(1.)
                                .shrink(),
                        )
                        .child(controls(s, th, id, &source, false))
                        .children(counts.as_ref().and(spec.x.label.as_ref()).map(|label| {
                            text::clipped(th, label, text::TURN_META)
                                .color(p.muted_foreground)
                                .shrink()
                        }));
                    col()
                        .key(format!("visual-chart-{id}"))
                        .w_full()
                        .gap(24.)
                        .child(head)
                        .child(counts.unwrap_or_else(|| {
                            chart::view(th, id.as_str(), &ftll_chart::layout(&spec, width))
                        }))
                }
            },
            Source::Html { html, .. } => {
                if let Some(why) = s.visuals.failed(th, &key) {
                    failed(s, th, id, &why, &source)
                } else {
                    s.visuals.want(&key, &source);
                    let table = html
                        .as_bytes()
                        .windows(6)
                        .any(|tag| tag.eq_ignore_ascii_case(b"<table"));
                    let width = width.min(if table { 692. } else { 755. });
                    let picture = s.visuals.shown(&key).map_or_else(
                        || placeholder(th, &source, th.tr("Rendering")),
                        |(image, w, h, cut)| {
                            inline_picture(th, id, image, width, h as f32 * width / w as f32, cut)
                        },
                    );
                    col()
                        .w(width)
                        .gap(24.)
                        .child(picture)
                        .child(controls(s, th, id, &source, table))
                        .children(
                            s.transcript
                                .is_expanded(&format!("visual-source-{id}"))
                                .then(|| code(th, format!("visual-code-{id}"), &source)),
                        )
                }
            }
        },
    };
    Some(
        col()
            .key(format!("item-{id}"))
            .w_full()
            .child(figure.child(content)),
    )
}

fn inline_picture(th: &Theme, id: &TurnItemId, image: &Image, width: f32, height: f32, cut: bool) -> El {
    let picture = col()
        .key(format!("visual-picture-{id}"))
        .w_full()
        .h(height.min(INLINE_MAX))
        .clip_rounded(0.)
        .child(
            el().w(width)
                .h(height)
                .pixels_fit(image.pixels(), SurfaceFit::Fit), // design: a rendered visual
        );
    if !cut && height <= INLINE_MAX {
        return picture;
    }
    let more = if cut {
        th.tr("Cut at the tallest FTLL renders. Open it in the browser to see the rest.")
    } else {
        th.tr("Expand to see all of it.")
    };
    col()
        .w_full()
        .child(picture)
        .child(text::para(th, more, text::UI).color(th.ink3))
}

fn placeholder(th: &Theme, source: &Source, what: &str) -> El {
    let height = match source {
        Source::Html { height: Some(h), .. } => (*h as f32).clamp(64.0, INLINE_MAX),
        Source::Chart { spec, .. } => ftll_chart::Spec::deserialize_height(spec),
        _ => PLACEHOLDER,
    };
    col()
        .key("visual-placeholder")
        .w_full()
        .h(height)
        .center()
        .child(text::line(th, format!("{what}…"), text::UI).color(th.ink3))
}

fn failed(s: &State, th: &Theme, id: &TurnItemId, why: &str, source: &Source) -> El {
    let p = palette(th);
    let key = format!("visual-source-{id}");
    let open = s.transcript.is_expanded(&key);
    let mut message = row()
        .w_full()
        .gap(14.)
        .py(18.)
        .center_y()
        .border_sides(glass::HORIZONTAL, p.border)
        .child(parts::lamp(th, parts::Lamp::Signal, 7.))
        .child(
            col()
                .grow(1.)
                .shrink()
                .gap(3.)
                .child(text::line(th, th.tr("Preview unavailable"), text::SCRIPT_TITLE).color(p.foreground))
                .child(
                    text::para(th, why, text::ACTIVITY)
                        .color(p.muted_foreground)
                        .wrap_anywhere(),
                ),
        );
    if !open {
        message = message.child(copy_source(th, id, source));
    }
    col()
        .key(format!("visual-failed-{id}"))
        .w_full()
        .gap(24.)
        .child(message.child(source_button(th, &key, open).on_press(move |s: &mut State| s.toggle(&key))))
        .children(open.then(|| {
            let raw = source_text(source);
            let retry = s.visual_key(id, VisualUi::bucket(s.visuals.inline_width()), th.dark);
            col()
                .w_full()
                .gap(24.)
                .child(code(th, format!("visual-code-{id}"), source))
                .child(
                    row()
                        .gap(10.)
                        .child(
                            crate::theme::button(
                                th,
                                &format!("visual-copy-{id}"),
                                th.tr("Copy source"),
                                parts::Tone::Secondary,
                            )
                            .on_press_tx(move |_: &mut State, tx: &mut Tx| tx.copy(raw.clone())),
                        )
                        .child(
                            crate::theme::button(
                                th,
                                &format!("visual-retry-{id}"),
                                th.tr("Try again"),
                                parts::Tone::Secondary,
                            )
                            .on_press(move |s: &mut State| {
                                if let Some(source) = s.visual_source(&retry.item) {
                                    s.request_render(retry.clone(), source, true);
                                }
                            }),
                        ),
                )
        }))
}

/// What a visual card's memo must change with: its render's state and the card's width.
pub fn memo_key(s: &State, item: &TurnItem, dark: bool) -> Option<(u8, u32, u32)> {
    source(&item.body)?;
    let width = s.visuals.inline_width();
    let state = s
        .visuals
        .state_of(&s.visual_key(&item.id, VisualUi::bucket(width), dark));
    Some((state, VisualUi::bucket(width), width.round() as u32))
}

pub fn expanded(s: &State, th: &Theme, window: (f32, f32)) -> El {
    let panel =
        viewer(s, th, window).map(|panel| crate::widgets::below_picker(th, panel.motion(motion::GLIDE)));
    crate::widgets::modal_layer(th, "visual-zoom", panel)
}

fn viewer(s: &State, th: &Theme, window: (f32, f32)) -> Option<El> {
    let (id, source) = s.visuals.expanded.as_ref()?;
    let p = palette(th);
    let width = (window.0 - 48.).clamp(240., 1110.);
    let inner = width - 56.;
    let max_height = (window.1 - 216.).max(100.);
    let mut key = s.visual_key(id, VisualUi::bucket(inner), th.dark);
    let (content, height) = match source.as_ref() {
        Source::Chart { spec, .. } => {
            let spec = ftll_chart::Spec::checked(spec).ok()?;
            let plot = ftll_chart::layout(&spec, inner);
            (chart::view(th, &format!("{id}-expanded"), &plot), plot.height)
        }
        Source::Html { .. } => {
            let small = s.visual_key(id, VisualUi::bucket(s.visuals.inline_width()), th.dark);
            if s.outbox.is_some() {
                s.visuals.want(&key, source);
            } else if s.visuals.shown(&key).is_none() {
                key = small.clone();
            }
            if let Some((image, w, h, cut)) = s.visuals.shown(&key).or_else(|| s.visuals.shown(&small)) {
                let height = h as f32 * inner / w as f32;
                let picture = el()
                    .key("visual-wide-picture")
                    .w(inner)
                    .h(height)
                    .pixels_fit(image.pixels(), SurfaceFit::Fit); // design: a rendered visual
                let warning = cut.then(|| {
                    let message =
                        th.tr("Cut at the tallest FTLL renders. Open it in the browser to see the rest.");
                    text::para(th, message, text::UI).color(p.muted_foreground)
                });
                (
                    col().w_full().child(picture).children(warning),
                    if cut { max_height } else { height },
                )
            } else if let Some(why) = s.visuals.failed(th, &key) {
                (text::para(th, why, brand::BODY).color(p.destructive), max_height)
            } else {
                (placeholder(th, source, th.tr("Rendering")), max_height)
            }
        }
    };
    let show = s.visuals.show_source;
    let title = source.title().trim().to_owned();
    // A wide image plus its source can cover most of a small display.
    let body = if show || s.visuals.copy_error.is_some() {
        max_height
    } else {
        height.min(max_height)
    };
    let chrome =
        2. * (28. + 21. + 1.) + th.text(text::IMAGE_TITLE).line_height.max(size::ICON_BUTTON) + size::CONTROL;
    let solid = width * (body + chrome) >= ftll_design::audit::render::MAX_BLUR_SPAN * window.0 * window.1;
    let close = |s: &mut State| s.expand_visual(None);
    Some(
        glass::dialog(
            &th.solid(solid),
            col()
                .key("visual-expanded")
                .role("dialog")
                .label(title.clone())
                .w(width)
                .padding(28.)
                .gap(21.)
                .modal(true, close),
        )
        .child(
            row()
                .key("visual-heading")
                .w_full()
                .center_y()
                .gap(12.)
                .child(
                    text::clipped(th, title, text::IMAGE_TITLE)
                        .color(p.foreground)
                        .grow(1.)
                        .shrink(),
                )
                .child(
                    parts::icon_button(th, &icon::X, th.tr("Close"))
                        .key("visual-close")
                        .on_press(close),
                ),
        )
        .child(
            col()
                .key("visual-expanded-body")
                .w_full()
                .gap(21.)
                .max_h(max_height)
                .scroll(rune::ScrollSpec { stick_bottom: false })
                .children(show.then(|| code(th, "visual-wide-code".into(), source)))
                .child(content),
        )
        .child(viewer_actions(s, th, key, source.clone()))
        .children(
            s.visuals
                .copy_error
                .as_ref()
                .map(|why| text::para(th, why, text::UI).color(p.destructive)),
        ),
    )
}

fn viewer_actions(s: &State, th: &Theme, key: Key, source: Arc<Source>) -> El {
    let show = s.visuals.show_source;
    let raw = show.then(|| source_text(&source));
    row()
        .key("visual-viewer-actions")
        .w_full()
        .gap(10.)
        .center_y()
        .child(
            source_button(th, "visual-wide-source", show)
                .on_press(|s: &mut State| s.visuals.show_source = !s.visuals.show_source),
        )
        .children(raw.map(|raw| {
            crate::theme::button(
                th,
                "visual-wide-copy",
                th.tr("Copy source"),
                parts::Tone::Secondary,
            )
            .on_press_tx(move |_: &mut State, tx: &mut Tx| tx.copy(raw.clone()))
        }))
        .child(el().grow(1.))
        .child(
            crate::theme::button(
                th,
                "visual-copy-image",
                th.tr("Copy image"),
                parts::Tone::Secondary,
            )
            .disabled(
                s.visuals.copying.is_some() || (s.outbox.is_none() && !s.visuals.renders.contains_key(&key)),
            )
            .on_press(move |s: &mut State| {
                s.visuals.copy_error = None;
                s.visuals.copying = Some(key.clone());
                s.visuals.want(&key, &source);
            }),
        )
}

/// A note under the transcript when a save or an open failed.
pub fn note(s: &State, th: &Theme) -> Option<El> {
    let note = s.visuals.note.as_ref()?;
    Some(
        row()
            .key("visual-note")
            .gap(space::X2)
            .center_y()
            .child(parts::mark(th, Status::Failed))
            .child(text::line(th, note.clone(), text::UI).color(th.ink2)),
    )
}
