//! Images in the transcript: a tool's image parts as thumbnails that open full size.
//!
//! Images arrive inline as `data:` URIs, so the UI never reads the daemon's disk. Nothing is
//! decoded until its row is drawn: a thumbnail decodes then, off the UI thread and at thumbnail
//! size, and the least recently drawn are evicted past [`THUMB_BUDGET`]. Only the image open full
//! size decodes at full resolution. A row's memo includes whether its images are ready, and
//! [`Images::poll`] tells the app when a decode finishes so the row redraws.
//!
//! Images in messages (U6): a sent message carries only what was attached, so its images go by
//! a `sent:` name ([`sent_uri`]) whose bytes come from the machine with `attachment.read`, asked
//! for only when a row draws one ([`Images::want`], sent from the app's poll), and kept within
//! [`SENT_BUDGET`].

use crate::i18n::Translate;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use base64::Engine;
use ftll_protocol::{AttachmentKind, AttachmentMeta, ErrorCode, ImagePart, TurnItemBody, TurnItemId};
use rune::{El, Image, ImageCache, ImageFilter, SurfaceFit, col, el, row};

use super::tools::DETAIL_INDENT;
use crate::app::State;
use crate::theme::{Theme, glass, icon, motion, parts, radius, size, space, text};
use ftll_design::theme::brand;

const THUMB: f32 = 112.0;
/// Device pixels per point thumbnails decode for.
const THUMB_SCALE: f32 = 2.0;
/// Decoded thumbnails kept at once, in bytes.
pub const THUMB_BUDGET: usize = 32 * 1024 * 1024;

struct Thumb {
    image: Image,
    sent: bool,
    last_drawn: u64,
    /// Whether the app has been told it is ready.
    announced: bool,
}

pub struct Images {
    cache: Option<ImageCache>,
    thumbs: RefCell<HashMap<u64, Thumb>>,
    /// The image open full size: its id, its full-resolution decode, and whether the app has been
    /// told the decode finished.
    full: Option<(u64, Image, bool)>,
    // Thread extras (U4)
    /// The open image's bytes, for Save, and its size from its header, for the layout before
    /// it decodes.
    full_bytes: Option<std::sync::Arc<[u8]>>,
    full_size: Option<[u32; 2]>,
    /// Index in the source message, not in the filtered list of pictures.
    selection: Option<(TurnItemId, usize)>,
    title: Option<String>,
    /// None starts each picture at fit without magnifying small images.
    magnification: Option<f32>,
    budget: usize,
    draws: Cell<u64>,
    /// Tests: thumbnails asked for while held, not yet decoding ([`Images::hold`]).
    #[cfg(test)]
    held: RefCell<Option<Vec<String>>>,
    // Images in messages (U6)
    sent: Sent,
}

// Images in messages (U6)
/// Sent images' bytes kept at once, in bytes. Their thumbnails stay in [`THUMB_BUDGET`].
pub const SENT_BUDGET: usize = 64 * 1024 * 1024;

/// A sent image's name, by its message and its place among the message's attachments.
pub fn sent_uri(item: &ftll_protocol::TurnItemId, position: u32) -> String {
    format!("sent:{item}:{position}")
}

/// Sent images: their bytes as they arrive, oldest first, and what rows want read.
#[derive(Default)]
struct Sent {
    bytes: std::collections::VecDeque<(String, std::sync::Arc<[u8]>)>,
    /// Asked for, or failed: not asked again until evicted.
    asked: std::collections::HashSet<String>,
    failed: HashMap<String, ErrorCode>,
    wanted: RefCell<Vec<(ftll_protocol::TurnItemId, u32)>>,
    /// Bytes arrived since the last poll.
    arrived: bool,
}

impl Default for Images {
    fn default() -> Self {
        Self {
            cache: None,
            thumbs: RefCell::default(),
            full: None,
            full_bytes: None,
            full_size: None,
            selection: None,
            title: None,
            magnification: None,
            budget: THUMB_BUDGET,
            draws: Cell::new(0),
            #[cfg(test)]
            held: RefCell::default(),
            sent: Sent::default(),
        }
    }
}

fn id(uri: &str) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    uri.hash(&mut hasher);
    hasher.finish()
}

/// The bytes of a base64 `data:` URI.
pub fn decode_data_uri(uri: &str) -> Option<Vec<u8>> {
    let (meta, data) = uri.strip_prefix("data:")?.split_once(',')?;
    if !meta.ends_with(";base64") {
        return None;
    }
    base64::engine::general_purpose::STANDARD.decode(data).ok()
}

/// The images an item shows.
pub fn of(body: &TurnItemBody) -> &[ImagePart] {
    match body {
        TurnItemBody::Tool { images, .. } => images,
        _ => &[],
    }
}

impl Images {
    pub fn set_cache(&mut self, cache: Option<ImageCache>) {
        self.cache = cache;
    }

    pub fn take_cache(&mut self) -> Option<ImageCache> {
        self.thumbs.borrow_mut().clear();
        self.full = None;
        self.cache.take()
    }

    pub fn set_budget(&mut self, bytes: usize) {
        self.budget = bytes;
    }

    /// The thumbnail for `uri`, starting its decode the first time a row draws it.
    pub fn thumbnail(&self, uri: &str) -> Option<Image> {
        let key = id(uri);
        let draw = self.draws.get() + 1;
        self.draws.set(draw);
        let mut thumbs = self.thumbs.borrow_mut();
        if let Some(thumb) = thumbs.get_mut(&key) {
            thumb.last_drawn = draw;
            return Some(thumb.image.clone());
        }
        #[cfg(test)]
        if let Some(held) = self.held.borrow_mut().as_mut() {
            held.push(uri.to_owned());
            return None;
        }
        let (cache, bytes) = (self.cache.as_ref()?, self.bytes_of(uri)?);
        let image = cache.load_scaled(bytes, THUMB, THUMB_SCALE);
        thumbs.insert(
            key,
            Thumb {
                image: image.clone(),
                sent: uri.starts_with("sent:"),
                last_drawn: draw,
                announced: false,
            },
        );
        Self::evict(&mut thumbs, self.budget, key);
        Some(image)
    }

    /// Drops the least recently drawn thumbnails until the decoded ones fit `budget`.
    fn evict(thumbs: &mut HashMap<u64, Thumb>, budget: usize, keep: u64) {
        let mut used: usize = thumbs.values().map(|t| t.image.decoded_bytes()).sum();
        while used > budget {
            let Some((&oldest, thumb)) = thumbs
                .iter()
                .filter(|(k, _)| **k != keep)
                .min_by_key(|(_, t)| t.last_drawn)
            else {
                break;
            };
            used -= thumb.image.decoded_bytes();
            thumbs.remove(&oldest);
        }
    }

    /// How many of `images` have a thumbnail ready to draw, for the memo of the row showing them.
    pub fn ready(&self, images: &[ImagePart]) -> usize {
        if images.is_empty() {
            return 0;
        }
        // Rows call this every time they draw, memoised or not, so it marks them recently drawn.
        let draw = self.draws.get() + 1;
        self.draws.set(draw);
        let mut thumbs = self.thumbs.borrow_mut();
        for image in images {
            if let Some(thumb) = thumbs.get_mut(&id(&image.uri)) {
                thumb.last_drawn = draw;
            }
        }
        images
            .iter()
            .filter(|i| thumbs.get(&id(&i.uri)).is_some_and(|t| t.image.is_ready()))
            .count()
    }

    /// True once since each thumbnail finished decoding, so the app redraws the rows waiting on
    /// it. Also keeps the budget once sizes are known.
    pub fn poll(&mut self) -> bool {
        self.poll_changes().0
    }

    /// Sent images replace a loading or error row. A tool thumbnail and a
    /// higher resolution decode only repaint pixels inside the same box.
    pub(super) fn poll_changes(&mut self) -> (bool, bool) {
        let mut sent = std::mem::take(&mut self.sent.arrived);
        let mut changed = sent;
        if let Some((_, image, announced)) = &mut self.full
            && !*announced
            && image.is_ready()
        {
            *announced = true;
            changed = true;
        }
        let mut thumbs = self.thumbs.borrow_mut();
        for thumb in thumbs.values_mut() {
            if !thumb.announced && thumb.image.is_ready() {
                thumb.announced = true;
                sent |= thumb.sent;
                changed = true;
            }
        }
        if changed {
            Self::evict(&mut thumbs, self.budget, 0);
        }
        (changed, sent)
    }

    /// Bytes the decoded thumbnails hold.
    pub fn decoded_bytes(&self) -> usize {
        self.thumbs
            .borrow()
            .values()
            .map(|t| t.image.decoded_bytes())
            .sum()
    }

    pub fn thumbnails(&self) -> usize {
        self.thumbs.borrow().len()
    }

    /// Starts a full-resolution decode of the image opened full size, or drops it.
    pub fn open(&mut self, uri: Option<&str>) {
        self.selection = None;
        self.title = None;
        self.magnification = None;
        self.full_bytes = None;
        self.full_size = None;
        self.decode_full(uri);
    }

    fn decode_full(&mut self, uri: Option<&str>) {
        self.full = uri.and_then(|uri| {
            let bytes = self.bytes_of(uri)?;
            // Thread extras (U4): kept once for Save, never decoded again per frame.
            self.full_bytes = Some(bytes.clone());
            let image = self.cache.as_ref()?.load(bytes);
            Some((id(uri), image, false))
        });
    }

    // Thread extras (U4)
    /// Opens `part` full size, laid out at its header's size until it decodes.
    pub fn open_part(&mut self, part: &ImagePart) {
        self.open(Some(&part.uri));
        self.full_size = part.size;
        self.title.clone_from(&part.name);
    }

    fn full(&self, uri: &str) -> Option<&Image> {
        self.full
            .as_ref()
            .filter(|(key, image, _)| *key == id(uri) && image.is_ready() && image.error().is_none())
            .map(|(_, image, _)| image)
    }

    /// Tests: thumbnails asked for from now on start decoding only at [`Images::release`], so a
    /// frame is drawn before their decode finishes, whatever the machine's speed.
    #[cfg(test)]
    pub fn hold(&self) {
        *self.held.borrow_mut() = Some(Vec::new());
    }

    /// Tests: starts the decodes [`Images::hold`] kept back.
    #[cfg(test)]
    pub fn release(&self) {
        let held = self.held.borrow_mut().take().unwrap_or_default();
        for uri in held {
            self.thumbnail(&uri);
        }
    }

    // Images in messages (U6)
    /// The bytes behind `uri`: a `data:` URI's own, or a sent image's once read.
    fn bytes_of(&self, uri: &str) -> Option<std::sync::Arc<[u8]>> {
        if uri.starts_with("sent:") {
            return self
                .sent
                .bytes
                .iter()
                .find(|(u, _)| u == uri)
                .map(|(_, b)| b.clone());
        }
        decode_data_uri(uri).map(Into::into)
    }

    /// A row draws sent image `position` of `item`: unless its thumbnail or bytes are here, or
    /// it was asked for, the app's next poll asks the machine for it.
    pub fn want(&self, item: &ftll_protocol::TurnItemId, position: u32) {
        let uri = sent_uri(item, position);
        let here = self.thumbs.borrow().contains_key(&id(&uri))
            || self.sent.asked.contains(&uri)
            || self.sent.failed.contains_key(&uri)
            || self.sent.bytes.iter().any(|(u, _)| *u == uri);
        if !here {
            let mut wanted = self.sent.wanted.borrow_mut();
            if !wanted.iter().any(|(i, p)| i == item && *p == position) {
                wanted.push((item.clone(), position));
            }
        }
    }

    /// Only an explicit retry clears a failed read. A decode failure also
    /// needs to discard the previous bytes and thumbnail before asking again.
    fn retry(&mut self, item: &TurnItemId, position: u32) {
        let uri = sent_uri(item, position);
        self.sent.failed.remove(&uri);
        self.sent.asked.remove(&uri);
        self.sent.bytes.retain(|(key, _)| *key != uri);
        self.thumbs.get_mut().remove(&id(&uri));
        self.want(item, position);
    }

    /// What rows want read since the last call; each counts as asked for.
    pub fn take_wanted(&mut self) -> Vec<(ftll_protocol::TurnItemId, u32)> {
        let wanted = std::mem::take(&mut *self.sent.wanted.borrow_mut());
        for (item, position) in &wanted {
            self.sent.asked.insert(sent_uri(item, *position));
        }
        wanted
    }

    /// The result of reading a sent image, including the reason it could not be read.
    pub fn sent_arrived(
        &mut self,
        item: &ftll_protocol::TurnItemId,
        position: u32,
        result: Result<std::sync::Arc<[u8]>, ErrorCode>,
    ) {
        let uri = sent_uri(item, position);
        self.sent.arrived = true;
        let bytes = match result {
            Ok(bytes) => bytes,
            Err(code) => {
                self.sent.failed.insert(uri, code);
                return;
            }
        };
        self.sent.failed.remove(&uri);
        self.sent.bytes.retain(|(u, _)| *u != uri);
        self.sent.bytes.push_back((uri.clone(), bytes));
        // A preview can outlive its original. Only upgrade the picture that is
        // still open. A late read must not reopen a dismissed or changed sheet.
        if self
            .selection
            .as_ref()
            .is_some_and(|(owner, index)| owner == item && *index == position as usize)
        {
            self.decode_full(Some(&uri));
        }
        // A memoized row only rebuilds once its thumbnail is ready. Start the
        // asynchronous decode here, or that row can wait forever for itself.
        self.thumbnail(&uri);
        let mut used: usize = self.sent.bytes.iter().map(|(_, b)| b.len()).sum();
        while used > SENT_BUDGET && self.sent.bytes.len() > 1 {
            let Some((gone, bytes)) = self.sent.bytes.pop_front() else {
                break;
            };
            used -= bytes.len();
            // Drawn again with no thumbnail kept, it is read again.
            self.sent.asked.remove(&gone);
        }
    }

    /// Whether `uri`'s thumbnail is ready to draw, for the memo of the row showing it; marks it
    /// recently drawn.
    pub fn ready_uri(&self, uri: &str) -> bool {
        let draw = self.draws.get() + 1;
        self.draws.set(draw);
        let mut thumbs = self.thumbs.borrow_mut();
        thumbs.get_mut(&id(uri)).is_some_and(|t| {
            t.last_drawn = draw;
            t.image.is_ready()
        })
    }

    /// Sent images' bytes kept now.
    pub fn sent_bytes(&self) -> usize {
        self.sent.bytes.iter().map(|(_, b)| b.len()).sum()
    }

    /// Blocks until every image started has decoded, for headless snapshots.
    pub fn wait(&self) {
        for thumb in self.thumbs.borrow().values() {
            let _ = thumb.image.wait();
        }
        if let Some((_, image, _)) = &self.full {
            let _ = image.wait();
        }
    }
}

/// A strip of thumbnails; a press opens one full size.
pub fn strip(s: &State, th: &Theme, owner: &str, images: &[ImagePart]) -> El {
    let mut strip = row()
        .key(format!("images-{owner}"))
        .gap(space::X2)
        .pt(space::X2)
        .pl(DETAIL_INDENT);
    for (index, image) in images.iter().enumerate() {
        let owner = TurnItemId::from(owner);
        let label = image.name.clone().unwrap_or_else(|| image.mime.clone());
        // Thread extras (U4): the box takes the image's shape from its header, so nothing moves
        // when it decodes.
        let (w, h) = thumb_box(image.size);
        let mut thumb = el()
            .key(format!("thumb-{owner}-{index}"))
            .role("button")
            .label(localized!(th, "Open {label}", "Abrir {label}"))
            .focusable(true)
            .hit()
            .size(w, h)
            .radius(radius::CONTROL)
            .clip_rounded(radius::CONTROL)
            .border(1.0, th.line)
            .fill(th.well)
            .on_press(move |s: &mut State| open_at(s, &owner, index));
        let picture = s
            .transcript
            .images
            .thumbnail(&image.uri)
            .filter(|i| i.is_ready() && i.error().is_none());
        thumb = match picture {
            Some(picture) => thumb.child(
                el().w_full()
                    .h_full()
                    .pixels_fit(picture.pixels(), SurfaceFit::Fit), // design: an attached picture, not texture
            ),
            None => thumb
                .center()
                .px(space::X2)
                .child(text::clipped(th, label, text::FIGURE).color(th.ink3)),
        };
        strip = strip.child(motion::press_only(thumb));
    }
    strip
}

// Images in messages (U6)
/// Sent attachments sit above the message. A pending or failed image takes
/// a full row so the user can see which machine has the file and try again.
pub fn sent_strip(s: &State, th: &Theme, item: &TurnItemId, attachments: &[AttachmentMeta]) -> Option<El> {
    if attachments.is_empty() {
        return None;
    }
    let mut strip = row()
        .key(format!("sent-images-{item}"))
        .w_full()
        .center_y()
        .gap(7.)
        .flex_wrap()
        .mb(space::X6);
    // The virtual row animates its own height. Reserve the thumbnail's
    // footprint so the message inside the row stays put through a retry.
    if attachments
        .iter()
        .any(|a| a.kind == AttachmentKind::Image && a.size.is_some())
    {
        strip = strip.min_h(THUMB).animate_layout();
    }
    for (at, attachment) in attachments.iter().enumerate() {
        if attachment.kind != AttachmentKind::Image || attachment.size.is_none() {
            // Keep files on the same baseline when a full-width notice
            // gives way to a thumbnail on their line.
            strip = strip.child(file_chip(th, attachment).self_start());
            continue;
        }
        let position = u32::try_from(at).ok()?;
        let uri = sent_uri(item, position);
        let images = &s.transcript.images;
        let picture = images.thumbnail(&uri);
        if picture.is_none() {
            images.want(item, position);
        }
        let thumb = match picture {
            Some(picture) if picture.is_ready() && picture.error().is_none() => {
                let owner = item.clone();
                motion::screen(motion::press_only(
                    el().key(format!("thumb-{item}-{position}"))
                        .size(THUMB, THUMB)
                        .role("button")
                        .label(localized!(th, "Open {}", "Abrir {}", attachment.name))
                        .focusable(true)
                        .hit()
                        .on_press(move |s: &mut State| open_at(s, &owner, at))
                        .pixels_fit(picture.pixels(), SurfaceFit::Fit), // design: show the whole attachment
                ))
            }
            _ => {
                let machine = s
                    .thread()
                    .and_then(|v| v.thread.machine.as_ref())
                    .map(|id| crate::machines::name_of(s, id));
                let reason = match images.sent.failed.get(&uri) {
                    Some(ErrorCode::NotFound) => Some(match &machine {
                        Some(name) => localized!(
                            th,
                            "{name} no longer has this image.",
                            "{name} ya no tiene esta imagen."
                        ),
                        None => localized!(th, "File not found", "Falta el archivo"),
                    }),
                    Some(ErrorCode::Unreachable) => Some(localized!(th, "Machine offline", "Sin conexión")),
                    Some(ErrorCode::Forbidden) => Some(localized!(th, "Access denied", "Sin permiso")),
                    Some(_) => Some(localized!(th, "Can’t read file", "Error de lectura")),
                    None if picture.as_ref().is_some_and(|i| i.error().is_some()) => {
                        Some(localized!(th, "Invalid image", "Imagen dañada"))
                    }
                    None => None,
                };
                let failed = reason.is_some();
                let status = reason.unwrap_or_else(|| match machine {
                    Some(name) => localized!(th, "Loading from {name}…", "Cargando desde {name}…"),
                    None => localized!(th, "Loading…", "Cargando…"),
                });
                let name = if failed {
                    localized!(th, "{} is unavailable", "{} no está disponible", attachment.name)
                } else {
                    attachment.name.clone()
                };
                // Keep the caption and symbol aligned as Retry replaces
                // the size. Only a wrapped explanation needs more height.
                let mark = if failed {
                    parts::lamp(th, parts::Lamp::Signal, 7.)
                } else {
                    icon::icon(&icon::CLOCK, th.ink3)
                };
                let mut line = motion::screen(row().key(format!("thumb-placeholder-{item}-{position}")))
                    .w_full()
                    .center_y()
                    .label(format!("{name}, {status}"))
                    .min_h(70.)
                    .py(10.)
                    .gap(13.)
                    .border_sides(if failed { [1., 0., 1., 0.] } else { glass::TOP }, th.line)
                    .child(
                        row()
                            .size(icon::SIZE, icon::SIZE)
                            .center()
                            .child(motion::replace(mark.key(format!("thumb-icon-{failed}")))),
                    );
                line = line.child(motion::words(
                    th,
                    col()
                        .key(format!("thumb-caption-{failed}"))
                        .grow(1.)
                        .shrink()
                        .min_w(0.)
                        .gap(3.)
                        .child(
                            text::clipped(th, name, text::TURN_TITLE)
                                .key(format!("thumb-name-{item}-{position}"))
                                .color(th.ink),
                        )
                        .child(
                            text::para(
                                th,
                                status,
                                if failed { text::ACTIVITY } else { text::TURN_DETAIL },
                            )
                            .key(format!("thumb-status-{item}-{position}"))
                            .color(th.ink3)
                            .wrap_anywhere(),
                        ),
                ));
                if failed {
                    let owner = item.clone();
                    line.child(motion::replace(
                        parts::Button::new(th.tr("Retry"))
                            .tone(parts::Tone::Secondary)
                            .build(th)
                            .key(format!("thumb-retry-{item}-{position}"))
                            .on_press(move |s: &mut State| s.transcript.images.retry(&owner, position)),
                    ))
                } else {
                    line.children(attachment.size.map(|n| {
                        motion::replace(
                            text::line(th, crate::files::viewer::bytes(n), text::TURN_META)
                                .key(format!("thumb-bytes-{item}-{position}"))
                                .color(th.ink3),
                        )
                    }))
                }
            }
        };
        strip = strip.child(thumb);
    }
    Some(strip)
}

fn file_chip(th: &Theme, file: &AttachmentMeta) -> El {
    let (kind, name) = match file.kind {
        AttachmentKind::Skill => (th.tr("Skill"), format!("${}", file.name)),
        AttachmentKind::Path => (th.tr("Folder"), file.name.clone()),
        _ => (th.tr("File"), file.name.clone()),
    };
    row()
        .label(format!("{kind} {name}"))
        .center_y()
        .gap(space::X2)
        .max_w(280.)
        .min_w(0.)
        .shrink()
        .px(9.)
        .py(5.)
        .radius(radius::EXCERPT)
        .fill(brand::palette(th).card)
        .border(1., th.line)
        .child(icon::small(&icon::FILE_TEXT, th.ink3))
        .child(
            text::clipped(th, name, text::TURN_DETAIL)
                .color(th.ink)
                .shrink()
                .min_w(0.),
        )
}

/// What [`sent_strip`] draws of `attachments`, as a number for the row's memo.
pub fn sent_revision(
    s: &State,
    item: &ftll_protocol::TurnItemId,
    attachments: &[ftll_protocol::AttachmentMeta],
) -> u64 {
    let images = &s.transcript.images;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for (at, a) in attachments.iter().enumerate() {
        if a.kind != ftll_protocol::AttachmentKind::Image {
            continue;
        }
        let uri = sent_uri(item, u32::try_from(at).unwrap_or(u32::MAX));
        images.ready_uri(&uri).hash(&mut hasher);
        images
            .sent
            .failed
            .get(&uri)
            .map(std::mem::discriminant)
            .hash(&mut hasher);
    }
    hasher.finish()
}

// Thread extras (U4)
/// A thumbnail's box: [`THUMB`] tall, as wide as the image's shape asks within half to twice
/// that; square when the size isn't known.
pub fn thumb_box(size: Option<[u32; 2]>) -> (f32, f32) {
    match size {
        Some([w, h]) if w > 0 && h > 0 => {
            let aspect = (w as f32 / h as f32).clamp(0.5, 2.0);
            (THUMB * aspect, THUMB)
        }
        _ => (THUMB, THUMB),
    }
}

fn source<'a>(s: &'a State, owner: &TurnItemId) -> Option<&'a TurnItemBody> {
    let index = *s.transcript.timeline.index_of.get(owner)?;
    Some(&s.thread()?.items.get(index)?.body)
}

/// Resolve only the selected image. A tool result can have megabytes of inline data.
pub(crate) fn open_at(s: &mut State, owner: &TurnItemId, index: usize) {
    let Some(body) = source(s, owner) else { return };
    let part = match body {
        TurnItemBody::UserMessage { attachments, .. } => {
            let Some(file) = attachments.get(index) else {
                return;
            };
            let Ok(position) = u32::try_from(index) else {
                return;
            };
            let uri = sent_uri(owner, position);
            ImagePart {
                name: Some(file.name.clone()),
                uri,
                mime: file.mime.clone().unwrap_or_default(),
                size: None,
            }
        }
        _ => {
            let Some(part) = of(body).get(index) else { return };
            part.clone()
        }
    };
    s.transcript.zoom_part(&part);
    let images = &mut s.transcript.images;
    images.selection = Some((owner.clone(), index));
    if images.full_bytes.is_none()
        && part.uri.starts_with("sent:")
        && let Ok(position) = u32::try_from(index)
        && !images.sent.asked.contains(&part.uri)
    {
        // Keep showing the cached preview until the machine supplies the original.
        let wanted = images.sent.wanted.get_mut();
        if !wanted.iter().any(|(item, at)| item == owner && *at == position) {
            wanted.push((owner.clone(), position));
        }
    }
}

fn neighbor(s: &State, next: bool) -> Option<usize> {
    let (owner, index) = s.transcript.images.selection.as_ref()?;
    let body = source(s, owner)?;
    match body {
        TurnItemBody::UserMessage { attachments, .. } => {
            let image = |&i: &usize| {
                let file = &attachments[i];
                file.kind == AttachmentKind::Image
                    && file.size.is_some()
                    && u32::try_from(i).is_ok_and(|at| {
                        let key = id(&sent_uri(owner, at));
                        s.transcript
                            .images
                            .thumbs
                            .borrow()
                            .get(&key)
                            .is_some_and(|thumb| thumb.image.is_ready() && thumb.image.error().is_none())
                    })
            };
            if next {
                (index + 1..attachments.len()).find(image)
            } else {
                (0..*index).rev().find(image)
            }
        }
        _ if next => (index + 1 < of(body).len()).then_some(index + 1),
        _ => index.checked_sub(1),
    }
}

pub(super) fn step(s: &mut State, next: bool) {
    if let Some(index) = neighbor(s, next)
        && let Some((owner, _)) = s.transcript.images.selection.clone()
    {
        open_at(s, &owner, index);
    }
}

/// The percentage cycles through actual size and two pixel inspection levels,
/// then returns to fit. Opening a different attachment always resets it.
pub(crate) fn magnify(s: &mut State, scale: f32) {
    s.transcript.images.magnification = [1., 2., 4.].into_iter().find(|&step| step > scale);
}

/// Leave the scrim and sheet on separate layers as the viewer closes.
pub fn zoomed(s: &State, th: &Theme, window: (f32, f32)) -> El {
    let sheet =
        viewer(s, th, window).map(|panel| crate::widgets::below_picker(th, panel.motion(motion::GLIDE)));
    crate::widgets::modal_layer(th, "image-viewer", sheet)
}

/// Keep the whole image visible until the reader asks to inspect its pixels.
fn viewer(s: &State, th: &Theme, window: (f32, f32)) -> Option<El> {
    let uri = s.transcript.zoomed.as_ref()?;
    let picture = s.transcript.images.full(uri).cloned().or_else(|| {
        s.transcript
            .images
            .thumbnail(uri)
            .filter(|i| i.is_ready() && i.error().is_none())
    });
    let images = &s.transcript.images;
    let known = images.full_size.map(|[w, h]| [w as f32, h as f32]);
    let title = images.title.as_deref().unwrap_or_else(|| th.tr("Image"));
    let width = 668_f32.min(window.0 - 48.).max(240.);
    let max_height = 520_f32.min(window.1 - 224.).max(64.);
    let [w, h] = known
        .or_else(|| picture.as_ref()?.intrinsic_size())
        .unwrap_or([480., 360.]);
    let max_width = width - 56.;
    let fit = (max_width / w.max(1.)).min(max_height / h.max(1.)).min(1.);
    let scale = images.magnification.unwrap_or(fit);
    let (w, h) = ((w * scale).max(1.), (h * scale).max(1.));
    let content = match picture {
        Some(picture) => {
            let mut shown = el()
                .key("zoomed-image")
                .motion(motion::GLIDE)
                .size(w, h)
                .radius(radius::CARD)
                .clip_rounded(radius::CARD)
                .border(1.0, th.line_strong)
                .pixels_fit(picture.pixels(), SurfaceFit::Fit); // design: an attached picture, not texture
            if scale > 1. {
                shown = shown.image_filter(ImageFilter::Nearest);
            }
            // Thread extras (U4): Save Image As… and Copy Image, Rune's own menu; Rune writes the
            // file the user picks, off the UI thread.
            if let Some(bytes) = images.full_bytes.clone().filter(|_| images.full(uri).is_some()) {
                shown = shown.image_menu(
                    rune::ImageMenu::new(&picture)
                        .save_bytes(bytes)
                        .file_name("image"),
                );
            }
            shown
        }
        // Thread extras (U4): still decoding, its box already where it will be.
        None if images
            .full
            .as_ref()
            .is_some_and(|(_, image, _)| !image.is_ready()) =>
        {
            el().key("zoomed-image")
                .size(w, h)
                .radius(radius::CARD)
                .fill(th.well)
                .border(1.0, th.line_strong)
        }
        None => text::line(th, th.tr("This image could not be shown."), text::UI).color(th.ink2),
    };
    let viewport = col()
        .key("image-viewport")
        .motion(motion::GLIDE)
        .size(w.min(max_width), h.min(max_height));
    let viewport = if w > max_width || h > max_height {
        viewport.scroll_xy()
    } else {
        viewport
    };
    let content = viewport.child(content);
    let percent = format!("{:.0}%", scale * 100.);
    let hint = if scale >= 4. {
        localized!(th, "Fit image", "Ajustar imagen")
    } else {
        localized!(th, "Zoom in", "Ampliar")
    };
    let zoom = motion::press_only(motion::hover(
        row()
            .key("image-scale")
            .role("button")
            .label(format!("{percent} · {hint}"))
            .help(hint)
            .hit()
            .focusable(true)
            .px(space::X2)
            .h(size::CONTROL)
            .center()
            .child(motion::count(
                th,
                "image-percent",
                percent,
                text::TURN_META,
                th.ink3,
            )),
        th.hover,
    ))
    .on_press(move |s: &mut State| magnify(s, scale));
    let nav = |next, key: &'static str, label| {
        let enabled = neighbor(s, next).is_some();
        parts::Button::new(label)
            .build(th)
            .key(key)
            .disabled(!enabled)
            .opacity(if enabled { 1. } else { 0.5 })
            .on_press(move |s: &mut State| step(s, next))
    };
    let close = |s: &mut State| s.transcript.zoom(None);
    // Allow for the title, footer and padding at the current text scale.
    // A large picture on a small display takes the solid sheet material.
    let chrome =
        2. * (28. + 21. + 1.) + th.text(text::IMAGE_TITLE).line_height.max(size::ICON_BUTTON) + size::CONTROL;
    let solid = width * (h.min(max_height) + chrome)
        >= ftll_design::audit::render::MAX_BLUR_SPAN * window.0 * window.1;
    let sheet = glass::dialog(
        &th.solid(solid),
        col()
            .key("image-sheet")
            .role("dialog")
            .label(title.to_owned())
            .w(width)
            .padding(28.)
            .gap(21.)
            .items_center()
            .modal(true, close),
    )
    .child(
        row()
            .w_full()
            .center_y()
            .gap(space::X3)
            // Crossing the blur budget adds or removes the glass highlight.
            .key("image-heading")
            .child(
                text::clipped(th, title, text::IMAGE_TITLE)
                    .key("image-title")
                    .grow(1.)
                    .shrink()
                    .color(th.ink),
            )
            .child(
                parts::icon_button(th, &icon::X, th.tr("Close"))
                    .key("image-close")
                    .on_press(close),
            ),
    )
    .child(col().key("image-zoom").motion(motion::GLIDE).child(content))
    .child(
        row()
            .key("image-controls")
            .motion(motion::GLIDE)
            .w_full()
            .center_y()
            .gap(10.)
            .child(nav(false, "image-previous", th.tr("Previous")))
            .child(el().grow(1.))
            .child(zoom)
            .child(el().grow(1.))
            .child(nav(true, "image-next", th.tr("Next"))),
    );
    Some(sheet)
}

/// A failed read, a retry and the returned thumbnail. Only this scripted
/// fixture waits for the decode, so the frame of arrival is repeatable.
pub fn recover(s: &mut State) {
    use crate::motion::{Feed, Step};
    crate::composer::scenes::image_loading(s);
    s.transcript
        .set_image_cache(ImageCache::new(std::sync::Arc::new(|| {})));
    s.motion.play(Feed::new(vec![
        (
            0.4,
            Step::Act(|s| {
                s.transcript
                    .images
                    .sent_arrived(&"u1".into(), 1, Err(ErrorCode::NotFound))
            }),
        ),
        (1.1, Step::Act(|s| s.transcript.images.retry(&"u1".into(), 1))),
        (
            1.8,
            Step::Act(|s| {
                let bytes = super::scenes::header_png(false);
                s.transcript
                    .images
                    .sent_arrived(&"u1".into(), 1, Ok(bytes.into()));
                s.transcript.images.wait();
            }),
        ),
    ]));
}

/// Zoom, change pictures, return to fit and dismiss the sheet.
pub fn inspect(s: &mut State) {
    use crate::motion::{Feed, Step};
    super::scenes::sent_images(s);
    s.motion.play(Feed::new(vec![
        (0.4, Step::Act(|s| open_at(s, &"u1".into(), 0))),
        (1.1, Step::Act(|s| magnify(s, 1.))),
        (1.8, Step::Act(|s| step(s, true))),
        (2.5, Step::Act(|s| magnify(s, 1.))),
        (3.2, Step::Act(|s| magnify(s, 2.))),
        (3.9, Step::Act(|s| magnify(s, 4.))),
        (4.6, Step::Act(|s| s.transcript.zoom(None))),
    ]));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_preview_can_refill_its_original_without_switching_back_to_a_previous_picture() {
        let mut s = State::default();
        crate::thread::scenes::sent_images(&mut s);
        let item = TurnItemId::from("u1");
        // Both previews survived eviction of the original bytes.
        s.transcript.images.sent.bytes.clear();
        open_at(&mut s, &item, 0);
        assert!(s.transcript.images.ready_uri("sent:u1:0"));
        step(&mut s, true);
        let images = &mut s.transcript.images;
        assert_eq!(images.take_wanted(), [(item.clone(), 0), (item.clone(), 1)]);
        images.sent_arrived(&item, 0, Ok(crate::thread::scenes::header_png(false).into()));
        assert!(images.full_bytes.is_none());
        images.sent_arrived(&item, 1, Ok(crate::thread::scenes::header_png(true).into()));
        images.wait();
        assert!(images.full("sent:u1:1").is_some());
    }

    #[test]
    fn data_uris_decode_and_others_do_not() {
        assert_eq!(
            decode_data_uri("data:image/png;base64,aGk="),
            Some(b"hi".to_vec())
        );
        assert_eq!(decode_data_uri("data:text/plain,hi"), None);
        assert_eq!(decode_data_uri("file:///etc/passwd"), None);
    }
}
