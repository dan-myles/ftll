//! Images in the transcript: a tool's image parts as thumbnails that open full size.
//!
//! Images arrive inline as `data:` URIs, so the UI never reads the daemon's disk. Nothing is
//! decoded until its row is drawn: a thumbnail decodes then, off the UI thread and at thumbnail
//! size, and the least recently drawn are evicted past [`THUMB_BUDGET`]. Only the image open full
//! size decodes at full resolution. A row's memo includes whether its images are ready, and
//! [`Images::poll`] tells the app when a decode finishes so the row redraws.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use base64::Engine;
use ftll_protocol::{ImagePart, TurnItemBody};
use rune::{El, Image, ImageCache, SurfaceFit, col, el, row};

use super::tools::DETAIL_INDENT;
use crate::app::State;
use crate::theme::{Theme, glass, radius, size, space, text};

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
    budget: usize,
    draws: Cell<u64>,
    /// Tests: thumbnails asked for while held, not yet decoding ([`Images::hold`]).
    #[cfg(test)]
    held: RefCell<Option<Vec<String>>>,
}

impl Default for Images {
    fn default() -> Self {
        Self {
            cache: None,
            thumbs: RefCell::default(),
            full: None,
            budget: THUMB_BUDGET,
            draws: Cell::new(0),
            #[cfg(test)]
            held: RefCell::default(),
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
        let (cache, bytes) = (self.cache.as_ref()?, decode_data_uri(uri)?);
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
        let mut changed = false;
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
        self.full = uri.and_then(|uri| {
            let image = self.cache.as_ref()?.load(decode_data_uri(uri)?);
            Some((id(uri), image, false))
        });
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
        let uri = image.uri.clone();
        let label = image.name.clone().unwrap_or_else(|| image.mime.clone());
        let mut thumb = el()
            .key(format!("thumb-{owner}-{index}"))
            .role("button")
            .label(format!("Open {label}"))
            .focusable(true)
            .hit()
            .size(THUMB, THUMB)
            .radius(radius::CONTROL)
            .clip_rounded(radius::CONTROL)
            .border(1.0, th.line)
            .fill(th.well)
            .on_press(move |s: &mut State| s.transcript.zoom(Some(uri.clone())));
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

/// The zoomed image over the transcript, on the scrim; a press anywhere closes it.
pub fn zoomed(s: &State, th: &Theme) -> Option<El> {
    let uri = s.transcript.zoomed.as_ref()?;
    let picture = s
        .transcript
        .images
        .full(uri)
        .cloned()
        .or_else(|| s.transcript.images.thumbnail(uri).filter(|i| i.is_ready()));
    let content = match picture {
        Some(picture) => {
            let [w, h] = picture.intrinsic_size().unwrap_or([480.0, 360.0]);
            let scale = (size::MEASURE / w).min(520.0 / h).min(4.0);
            el().key("zoomed-image")
                .size(w * scale, h * scale)
                .radius(radius::CARD)
                .clip_rounded(radius::CARD)
                .border(1.0, th.line_strong)
                .pixels_fit(picture.pixels(), SurfaceFit::Fit) // design: an attached picture, not texture
        }
        None => text::line(th, "This image could not be shown.", text::UI).color(th.ink2),
    };
    Some(
        col()
            .key("image-zoom")
            .role("dialog")
            .label("Image")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .center()
            .gap(space::X3)
            .fill(th.scrim)
            .on_press(|s: &mut State| s.transcript.zoom(None))
            .child(content)
            .child(
                glass::card(th, row().px(space::X3).h(size::CHIP).center())
                    .child(text::line(th, "Click anywhere to close", text::UI).color(th.ink2)),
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
