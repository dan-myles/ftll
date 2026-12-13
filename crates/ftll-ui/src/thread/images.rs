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
use ftll_protocol::{ErrorCode, ImagePart, TurnItemBody};
use rune::{El, Image, ImageCache, SurfaceFit, col, el, row};

use super::tools::DETAIL_INDENT;
use crate::app::State;
use crate::theme::{Theme, glass, icon, radius, size, space, text};

const THUMB: f32 = 112.0;
/// Device pixels per point thumbnails decode for.
const THUMB_SCALE: f32 = 2.0;
/// Decoded thumbnails kept at once, in bytes.
pub const THUMB_BUDGET: usize = 32 * 1024 * 1024;

struct Thumb {
    image: Image,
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
        // Images in messages (U6): bytes that arrived redraw the rows that want them.
        let mut changed = std::mem::take(&mut self.sent.arrived);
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
                changed = true;
            }
        }
        if changed {
            Self::evict(&mut thumbs, self.budget, 0);
        }
        changed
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
        self.full_bytes = None;
        self.full_size = None;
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
        let part = image.clone();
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
            .on_press(move |s: &mut State| s.transcript.zoom_part(&part));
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
        strip = strip.child(thumb);
    }
    strip
}

// Images in messages (U6)
/// A sent message's images as thumbnails, each asked for from the machine as it is first drawn; a
/// press opens one full size. `None` when it has none.
pub fn sent_strip(
    s: &State,
    th: &Theme,
    item: &ftll_protocol::TurnItemId,
    attachments: &[ftll_protocol::AttachmentMeta],
) -> Option<El> {
    let images: Vec<(u32, &ftll_protocol::AttachmentMeta)> = attachments
        .iter()
        .enumerate()
        .filter(|(_, a)| a.kind == ftll_protocol::AttachmentKind::Image && a.size.is_some())
        .map(|(at, a)| (u32::try_from(at).unwrap_or(u32::MAX), a))
        .collect();
    if images.is_empty() {
        return None;
    }
    let mut strip = row()
        .key(format!("sent-images-{item}"))
        .gap(space::X2)
        .flex_wrap();
    for (position, attachment) in images {
        let uri = sent_uri(item, position);
        let picture = s.transcript.images.thumbnail(&uri);
        if picture.is_none() {
            s.transcript.images.want(item, position);
        }
        let thumb = col()
            .key(format!("thumb-{item}-{position}"))
            .size(THUMB, THUMB)
            .radius(radius::CONTROL)
            .clip_rounded(radius::CONTROL)
            .border(1.0, th.line)
            .fill(th.well);
        let thumb = match picture {
            Some(picture) if picture.is_ready() && picture.error().is_none() => thumb
                .role("button")
                .label(localized!(th, "Open {}", "Abrir {}", attachment.name))
                .focusable(true)
                .hit()
                .on_press(move |s: &mut State| s.transcript.zoom(Some(uri.clone())))
                .child(
                    el().w_full()
                        .h_full()
                        .pixels_fit(picture.pixels(), SurfaceFit::Fill), // design: an attached picture, not texture
                ),
            _ => {
                let reason = match s.transcript.images.sent.failed.get(&uri) {
                    Some(ErrorCode::NotFound) => Some(localized!(th, "File not found", "Falta el archivo")),
                    Some(ErrorCode::Unreachable) => Some(localized!(th, "Machine offline", "Sin conexión")),
                    Some(ErrorCode::Forbidden) => Some(localized!(th, "Access denied", "Sin permiso")),
                    Some(_) => Some(localized!(th, "Can’t read file", "Error de lectura")),
                    None if picture.as_ref().is_some_and(|i| i.error().is_some()) => {
                        Some(localized!(th, "Invalid image", "Imagen dañada"))
                    }
                    None => None,
                };
                let (mark, status) = if let Some(reason) = reason {
                    (icon::icon(&icon::INFO, th.ink2), reason)
                } else {
                    (
                        icon::icon(&icon::CLOCK, th.ink2),
                        localized!(th, "Loading…", "Cargando…"),
                    )
                };
                thumb
                    .center()
                    .px(space::X1)
                    .gap(space::X1)
                    .label(format!("{}, {status}", attachment.name))
                    .child(mark)
                    .child(
                        text::clipped(th, &attachment.name, text::FIGURE)
                            .key(format!("thumb-name-{item}-{position}"))
                            .max_w(THUMB - space::X2)
                            .color(th.ink),
                    )
                    .child(
                        text::para(th, status, text::FIGURE)
                            .key(format!("thumb-status-{item}-{position}"))
                            .align(rune::Align::Center)
                            .color(th.ink2),
                    )
            }
        };
        strip = strip.child(thumb);
    }
    Some(strip)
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

/// The zoomed image's box: its size, scaled to fit the transcript's measure and 520 pt tall,
/// at most four times over.
fn zoom_box([w, h]: [f32; 2]) -> (f32, f32) {
    let scale = (size::MEASURE / w).min(520.0 / h).min(4.0);
    (w * scale, h * scale)
}

/// The zoomed image over the transcript, on the scrim; a press anywhere closes it.
pub fn zoomed(s: &State, th: &Theme) -> Option<El> {
    let uri = s.transcript.zoomed.as_ref()?;
    let picture = s
        .transcript
        .images
        .full(uri)
        .cloned()
        .or_else(|| s.transcript.images.thumbnail(uri).filter(|i| i.is_ready()));
    let images = &s.transcript.images;
    let known = images.full_size.map(|[w, h]| [w as f32, h as f32]);
    let content = match picture {
        Some(picture) => {
            let (w, h) = zoom_box(picture.intrinsic_size().or(known).unwrap_or([480.0, 360.0]));
            let mut shown = el()
                .key("zoomed-image")
                .size(w, h)
                .radius(radius::CARD)
                .clip_rounded(radius::CARD)
                .border(1.0, th.line_strong)
                .pixels_fit(picture.pixels(), SurfaceFit::Fit); // design: an attached picture, not texture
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
            let (w, h) = zoom_box(known.unwrap_or([480.0, 360.0]));
            el().key("zoomed-image")
                .size(w, h)
                .radius(radius::CARD)
                .fill(th.well)
                .border(1.0, th.line_strong)
        }
        None => text::line(th, th.tr("This image could not be shown."), text::UI).color(th.ink2),
    };
    Some(
        col()
            .key("image-zoom")
            .role("dialog")
            .label(th.tr("Image"))
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .center()
            .gap(space::X3)
            .fill(th.scrim)
            .on_press(|s: &mut State| s.transcript.zoom(None))
            .child(content)
            .child(
                glass::card(th, row().px(space::X3).h(size::CHIP).center()).child(
                    text::line(
                        th,
                        th.tr("Click to close. Right-click to save or copy."),
                        text::UI,
                    )
                    .color(th.ink2),
                ),
            ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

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
