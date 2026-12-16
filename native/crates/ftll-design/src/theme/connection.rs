//! Connection artwork. The sidebar dots keep their phase across all five
//! density bands, as in Paper's shared Sidebar component.
use super::{Texture, Theme, brand, mark};
use rune::{El, ImageFilter, Pixels, el};
use std::sync::OnceLock;

pub const CHIP_ALPHA: f32 = 0.55;
pub const CARD_TITLE: rune::TextStyle = brand::geist(18., 520., 27.).tracking(-0.36);

fn dots(th: &Theme) -> &'static Pixels {
    static FIELD: [OnceLock<Pixels>; 2] = [const { OnceLock::new() }; 2];
    FIELD[usize::from(th.dark)].get_or_init(|| {
        const W: usize = 288;
        const H: usize = 220;
        let ink = brand::palette(th)
            .foreground
            .premul_srgb(1.)
            .map(|channel| (channel * 255.).round() as u8);
        let mut rgba = vec![0; W * H * 4];
        for y in (0..H).step_by(2) {
            let density = (5 - y * 6 / H) as f32 / 16.;
            for x in (0..W).step_by(2) {
                if mark::bayer(y / 2, x / 2) < density {
                    let offset = (y * W + x) * 4;
                    rgba[offset..offset + 4].copy_from_slice(&ink);
                }
            }
        }
        Pixels::from_rgba(W as u32, H as u32, rgba)
    })
}

pub fn field(th: &Theme, connected: bool) -> Option<El> {
    static FLOW: OnceLock<Pixels> = OnceLock::new();
    let strength = match th.texture {
        Texture::Off => return None,
        Texture::Quiet => 0.45,
        Texture::Full => 1.,
    };
    Some(
        el().role("presentation")
            .absolute(0., 0.)
            .w_full()
            .h(220.)
            .child(
                el().pixels(dots(th))
                    .image_filter(ImageFilter::Nearest)
                    .absolute(0., 0.)
                    .w_full()
                    .h_full()
                    .opacity(0.045 * strength),
            )
            .children(connected.then(|| {
                let flow = FLOW
                    .get_or_init(|| brand::decode(include_bytes!("../../assets/brand/connection-flow.png")));
                el().key("connection-flow")
                    .pixels(flow)
                    .absolute(0., 12.)
                    .w_full()
                    .h(70.)
                    .opacity(0.42 * strength)
            })),
    )
}

/// One liquid-metal loop per diagram, shared by all of its links. Rune reads
/// frame deadlines from the WebP and wakes only while a link is on screen.
pub struct Mercury {
    animation: &'static [u8],
    still: &'static [u8],
    poster: OnceLock<Pixels>,
    image: OnceLock<rune::Image>,
    playing: bool,
}

impl Default for Mercury {
    fn default() -> Self {
        Self::new(
            include_bytes!("../../assets/onboarding/mercury.webp"),
            include_bytes!("../../assets/onboarding/flow-00.png"),
        )
    }
}

impl Mercury {
    /// Pair a diagram's animated WebP with its matching RGBA PNG.
    pub fn new(animation: &'static [u8], still: &'static [u8]) -> Self {
        Self {
            animation,
            still,
            poster: OnceLock::new(),
            image: OnceLock::new(),
            playing: false,
        }
    }

    /// The first visible link starts the decode. Reduce Motion always uses
    /// the poster, including when the preference changes during playback.
    pub fn strand(&self, th: &Theme, waker: Option<&rune::Waker>) -> El {
        if !th.reduced_motion {
            let image = self.image.get_or_init(|| {
                let wake = waker.cloned().unwrap_or_else(|| std::sync::Arc::new(|| {}));
                rune::ImageCache::new(wake).load(self.animation)
            });
            if self.playing {
                return el().role("presentation").key("mercury").pixels(image.pixels());
            }
        }
        let pixels = self.poster.get_or_init(|| brand::decode(self.still));
        el().role("presentation").key("mercury-still").pixels(pixels)
    }

    /// Commit once when the decoder finishes. Release the frames when the
    /// diagram closes, but keep them through a temporary window occlusion.
    pub fn poll(&mut self, mounted: bool, tx: &rune::Tx) -> bool {
        if self.poster.get().is_none() {
            return false;
        }
        if !mounted {
            self.poster.take();
            self.image.take();
            self.playing = false;
        } else if !self.playing
            && tx.window_visible()
            && self.image.get().is_some_and(rune::Image::is_animated)
        {
            self.playing = true;
            return true;
        }
        false
    }

    /// The decoder handle while the diagram is mounted and motion has been requested.
    pub fn image(&self) -> Option<&rune::Image> {
        self.image.get()
    }
}
