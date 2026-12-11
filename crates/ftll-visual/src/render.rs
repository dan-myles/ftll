//! Blitz, off the async threads: a document to an RGBA buffer and a PNG, with FTLL's fonts only,
//! no network provider (nothing loads), and caps on width, height, pixels and time.
//!
//! Rendering runs on a [`Renderer`]'s own threads. A caller waits at most [`DEADLINE`]; a render
//! that takes longer is reported as failed and its thread finishes on its own, so a slow
//! document can hold at most the renderer's threads, never a Tokio worker. The queue in front of
//! them is bounded, and a full one fails fast.

use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use anyrender::render_to_buffer;
use anyrender_vello_cpu::VelloCpuImageRenderer;
use blitz_dom::{DocumentConfig, FontContext};
use blitz_html::HtmlDocument;
use blitz_paint::paint_scene;
use blitz_traits::shell::{ColorScheme, Viewport};
use parley::fontique::{Blob, FamilyId, GenericFamily};

use crate::page::Theme;

/// Device pixels per point.
pub const SCALE: f32 = 2.0;
/// The tallest render, in points; a taller page is cut, saying so.
pub const MAX_HEIGHT: u32 = 4000;
/// The most device pixels in one render (about 64 MB of RGBA while it's drawn).
pub const MAX_PIXELS: u64 = 16_000_000;
/// How long a caller waits for one render.
pub const DEADLINE: Duration = Duration::from_secs(10);
/// Renders waiting at once beyond those running.
const QUEUE: usize = 16;

use crate::page::{GEIST, GEIST_MONO};

/// FTLL's two faces, registered once; each document gets a clone. Every generic family maps to
/// them, so a page names no font that isn't here, and the system's fonts are never read.
static FONTS: LazyLock<FontContext> = LazyLock::new(|| {
    let mut cx = FontContext::default();
    let mut ids = |bytes: &'static [u8]| -> Vec<FamilyId> {
        cx.collection
            .register_fonts(Blob::new(Arc::new(bytes)), None)
            .into_iter()
            .map(|(id, _)| id)
            .collect()
    };
    let (sans, mono) = (ids(GEIST), ids(GEIST_MONO));
    for g in [
        GenericFamily::SansSerif,
        GenericFamily::Serif,
        GenericFamily::SystemUi,
        GenericFamily::UiSansSerif,
        GenericFamily::UiSerif,
        GenericFamily::Cursive,
        GenericFamily::Fantasy,
    ] {
        cx.collection.set_generic_families(g, sans.iter().copied());
    }
    for g in [GenericFamily::Monospace, GenericFamily::UiMonospace] {
        cx.collection.set_generic_families(g, mono.iter().copied());
    }
    cx
});

/// A render: a PNG `width` by `height` device pixels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Png {
    pub bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
    /// The page was taller than the cap and was cut.
    pub cut: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenderError {
    /// The renderer's queue is full.
    Busy,
    /// It took longer than [`DEADLINE`].
    TooSlow,
    /// The width is outside what a client may ask for.
    Width(u32),
    /// Something in Blitz or the encoder failed.
    Failed(String),
}

impl std::fmt::Display for RenderError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RenderError::Busy => write!(f, "FTLL is rendering too many visuals at once; try again"),
            RenderError::TooSlow => write!(
                f,
                "it took longer than {} s to render; make it simpler or shorter",
                DEADLINE.as_secs()
            ),
            RenderError::Width(w) => write!(f, "a width of {w} pt is outside 240 to 1600"),
            RenderError::Failed(why) => write!(f, "it could not be rendered: {why}"),
        }
    }
}

/// `document` (a whole HTML document) drawn `width` points wide in `theme`. Blocking: call it
/// from a [`Renderer`] thread, never from an async task.
pub fn render_blocking(document: &str, theme: Theme, width: u32) -> Result<Png, RenderError> {
    let scale = SCALE;
    let document = crate::svgtext::in_ftll_faces(document);
    let mut doc = HtmlDocument::from_html(
        &document,
        DocumentConfig {
            viewport: Some(Viewport::new(
                (width as f32 * scale) as u32,
                (64.0 * scale) as u32,
                scale,
                if theme.dark() {
                    ColorScheme::Dark
                } else {
                    ColorScheme::Light
                },
            )),
            font_ctx: Some(FONTS.clone()),
            ..Default::default()
        },
    );
    doc.resolve(0.0);
    let content = doc.root_element().final_layout().size.height.max(1.0);
    let pw = (width as f32 * scale) as u32;
    let by_pixels = (MAX_PIXELS / pw.max(1) as u64) as f32 / scale;
    let cap = (MAX_HEIGHT as f32).min(by_pixels);
    let cut = content > cap;
    let height = content.min(cap).ceil();
    let ph = (height * scale) as u32;
    let rgba = render_to_buffer::<VelloCpuImageRenderer, _>(
        |scene| paint_scene(scene, &mut doc, scale as f64, pw, ph, 0, 0),
        pw,
        ph,
    );
    let bytes = encode(&rgba, pw, ph).map_err(|e| RenderError::Failed(e.to_string()))?;
    Ok(Png {
        bytes,
        width: pw,
        height: ph,
        cut,
    })
}

/// RGBA as a PNG.
pub fn encode(rgba: &[u8], width: u32, height: u32) -> Result<Vec<u8>, png::EncodingError> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(rgba)?;
    writer.finish()?;
    Ok(out)
}

type Job = Box<dyn FnOnce() + Send>;

/// Threads that render, and the bounded queue in front of them.
pub struct Renderer {
    jobs: SyncSender<Job>,
    deadline: Duration,
}

impl Renderer {
    /// A renderer with `threads` threads (at least one).
    pub fn new(threads: usize) -> Self {
        let (jobs, rx) = sync_channel::<Job>(QUEUE);
        let rx = Arc::new(Mutex::new(rx));
        for i in 0..threads.max(1) {
            let rx: Arc<Mutex<Receiver<Job>>> = rx.clone();
            let _ = std::thread::Builder::new()
                .name(format!("ftll-visual-{i}"))
                .spawn(move || {
                    loop {
                        let job = match rx.lock() {
                            Ok(rx) => rx.recv(),
                            Err(_) => return,
                        };
                        match job {
                            Ok(job) => job(),
                            Err(_) => return,
                        }
                    }
                });
        }
        Self {
            jobs,
            deadline: DEADLINE,
        }
    }

    /// The same renderer with callers waiting at most `deadline`.
    pub fn with_deadline(mut self, deadline: Duration) -> Self {
        self.deadline = deadline;
        self
    }

    /// Runs `work` on a render thread and waits for it, at most [`DEADLINE`] from now.
    pub async fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T, RenderError> + Send + 'static,
    ) -> Result<T, RenderError> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let job: Job = Box::new(move || {
            let _ = tx.send(work());
        });
        match self.jobs.try_send(job) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => return Err(RenderError::Busy),
            Err(TrySendError::Disconnected(_)) => {
                return Err(RenderError::Failed("the renderer stopped".into()));
            }
        }
        let started = Instant::now();
        match tokio::time::timeout(self.deadline, rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err(RenderError::Failed("the render thread stopped".into())),
            Err(_) => {
                tracing::warn!(after = ?started.elapsed(), "a visual took too long to render");
                Err(RenderError::TooSlow)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_slow_render_fails_its_caller_and_frees_the_thread_when_it_ends() {
        let renderer = Renderer::new(1).with_deadline(Duration::from_millis(50));
        let (release, held) = std::sync::mpsc::channel::<()>();
        let slow = renderer.run(move || {
            let _ = held.recv();
            Ok(())
        });
        assert_eq!(slow.await, Err(RenderError::TooSlow));
        release.send(()).unwrap();
        // The thread is free again once the slow one ends, and a document renders.
        let theme = Theme::Light;
        let doc = crate::html_document("<h1>Hello</h1><p>One</p>", theme).unwrap();
        let png = Renderer::new(1)
            .run(move || render_blocking(&doc, theme, 400))
            .await
            .unwrap();
        assert_eq!(png.width, 800);
        assert!(png.height > 40 && !png.cut, "{}", png.height);
        assert_eq!(&png.bytes[1..4], b"PNG");
        let again = renderer.run(|| Ok(7)).await;
        assert_eq!(again, Ok(7));
    }
}
