//! Connection artwork. The sidebar dots keep their phase across all five
//! density bands, as in Paper's shared Sidebar component.
use super::{Texture, Theme, brand, mark, text};
use rune::{El, ImageFilter, Pixels, el};
use std::sync::OnceLock;

pub const CHIP_ALPHA: f32 = 0.55;
pub const CARD_TITLE: rune::TextStyle = brand::geist(18., 520., 27.).tracking(-0.36);

pub const DIAGRAM_NAME: rune::TextStyle = brand::geist(13., 500., 18.);
pub const DIAGRAM_DETAIL: rune::TextStyle = brand::geist(12., 400., 16.);
pub const CAPTION_GAP: f32 = 1.;
pub(crate) const DIAGRAM_CAPTION: &str = "diagram.caption";

pub fn diagram_caption(th: &Theme, name: &str, width: f32, ink: rune::Color) -> El {
    rune::col()
        .trace_name(DIAGRAM_CAPTION)
        .w(width)
        .items_center()
        .gap(CAPTION_GAP)
        .child(text::clipped(th, name, DIAGRAM_NAME).max_w(width).color(ink))
}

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

pub fn field(th: &Theme, flow: Option<&Mercury>, sweep: bool, waker: Option<&rune::Waker>) -> Option<El> {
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
            .children(flow.map(|flow| {
                let animate = sweep && !th.reduced_motion;
                // The still is the loop boundary. Replace only the texture
                // there so the field never fades through empty ground.
                let key = if animate && flow.playing() {
                    "header-sweep"
                } else {
                    "header-still"
                };
                let strand = el()
                    .key(key)
                    .pixels(flow.pixels(animate, waker))
                    .w_full()
                    .h_full();
                el().role("presentation")
                    .key("connection-flow")
                    .absolute(0., 12.)
                    .w_full()
                    .h(70.)
                    .opacity(0.55 * strength)
                    .child(super::motion::replace(strand))
            })),
    )
}

/// A WebP and its exact still from Paper's Data flow component.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Link {
    Welcome,
    Fleet,
    Radial,
    Shared,
    Direct,
    Swarms,
    Chief,
    Routing,
    Maya,
    Local,
    Sync,
    Map,
    Header,
}

impl Link {
    pub fn load(self) -> Mercury {
        macro_rules! pair {
            ($name:literal) => {
                Mercury::new(
                    include_bytes!(concat!("../../assets/links/", $name, ".webp")),
                    include_bytes!(concat!("../../assets/links/", $name, ".png")),
                )
            };
        }
        match self {
            Self::Welcome => Mercury::default(),
            Self::Fleet => pair!("fleet"),
            Self::Radial => pair!("radial"),
            Self::Shared => pair!("shared"),
            Self::Direct => pair!("direct"),
            Self::Swarms => pair!("swarms"),
            Self::Chief => pair!("chief"),
            Self::Routing => pair!("routing"),
            Self::Maya => pair!("maya"),
            Self::Local => pair!("local"),
            Self::Sync => pair!("sync"),
            Self::Map => pair!("map"),
            Self::Header => pair!("header"),
        }
    }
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
        let pixels = self.pixels(!th.reduced_motion, waker);
        let key = if self.playing && !th.reduced_motion {
            "mercury"
        } else {
            "mercury-still"
        };
        el().role("presentation").key(key).pixels(pixels)
    }

    /// The live map samples several regions of one texture. A quiet route
    /// always uses its still, even when another route is carrying traffic.
    fn pixels(&self, animate: bool, waker: Option<&rune::Waker>) -> &Pixels {
        if animate {
            let image = self.image.get_or_init(|| {
                let wake = waker.cloned().unwrap_or_else(|| std::sync::Arc::new(|| {}));
                // A full 910 × 900 loop would retain 187 MiB before mipmaps.
                // Keep small strips eager and stream the large canvases.
                let limits = rune::ImageLimits::new().with_stream_animations_over(8 * 1024 * 1024);
                rune::ImageCache::new(wake).load_with_limits(self.animation, limits)
            });
            if self.playing {
                return image.pixels();
            }
        }
        self.poster.get_or_init(|| brand::decode(self.still))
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

    pub fn playing(&self) -> bool {
        self.playing
    }

    /// The decoder handle while the diagram is mounted and motion has been requested.
    pub fn image(&self) -> Option<&rune::Image> {
        self.image.get()
    }
}

/// A single arm of Paper's 1100 × 730 map, measured from hub to peer.
/// The live map can have any number of peers, in any order. Sample only
/// this arm and turn it to meet the machine, keeping relay dashes intact.
#[derive(Clone, Copy)]
pub struct MapArm {
    start: [f32; 2],
    end: [f32; 2],
    // Centreline offsets at tenths of the chord, as fractions of its length.
    offsets: [f32; 11],
}

impl MapArm {
    pub fn toward([dx, dy]: [f32; 2], relay: bool) -> Self {
        if relay {
            Self {
                start: [607., 306.],
                end: [758., 174.],
                offsets: [
                    0., 0.012, 0.006, -0.002, -0.035, -0.086, -0.118, -0.128, -0.119, -0.076, 0.,
                ],
            }
        } else if dx < 0. && dy <= 0. {
            Self {
                start: [458., 304.],
                end: [287., 175.],
                offsets: [
                    0., 0.015, 0.037, 0.055, 0.078, 0.101, 0.108, 0.110, 0.102, 0.065, 0.,
                ],
            }
        } else if dx < 0. {
            Self {
                start: [461., 369.],
                end: [253., 516.],
                offsets: [
                    0., 0.028, 0.053, 0.070, 0.085, 0.104, 0.105, 0.083, 0.054, 0.030, 0.,
                ],
            }
        } else {
            Self {
                start: [613., 371.],
                end: [814., 495.],
                offsets: [
                    0., -0.015, -0.042, -0.065, -0.079, -0.089, -0.090, -0.074, -0.055, -0.039, 0.,
                ],
            }
        }
    }

    /// Fit each axis independently on the diagonal. Near the axes, keep
    /// the strand thick enough to read and rotate the remaining angle.
    pub fn fit(self, from: [f32; 2], to: [f32; 2]) -> FittedArm {
        let (dx, dy) = (self.end[0] - self.start[0], self.end[1] - self.start[1]);
        let (u, v) = (to[0] - from[0], to[1] - from[1]);
        let length = u.hypot(v);
        // Keep the original bend on horizontal runs. On diagonals the
        // dashed route fits the axes to keep its gaps evenly separated.
        let (x, y) = if dx > 0. && dy < 0. {
            (
                u.abs().max(length * 0.42).copysign(dx),
                v.abs().max(length * 0.42).copysign(dy),
            )
        } else {
            (dx, dy)
        };
        let factor = length / x.hypot(y);
        let (sx, sy) = (factor * x / dx, factor * y / dy);
        let turn = v.atan2(u) - y.atan2(x);
        let (sin, cos) = turn.sin_cos();
        // Apply the same transform to the source chord's normal, so the
        // animated dots stay centred even while the inspector resizes.
        let normal = [-dy * sx * cos - dx * sy * sin, dx * sy * cos - dy * sx * sin];
        FittedArm {
            arm: self,
            from,
            to,
            sx,
            sy,
            turn,
            normal,
        }
    }
}

pub struct FittedArm {
    arm: MapArm,
    from: [f32; 2],
    to: [f32; 2],
    sx: f32,
    sy: f32,
    turn: f32,
    normal: [f32; 2],
}

impl FittedArm {
    pub fn point(&self, t: f32) -> [f32; 2] {
        let at = t.clamp(0., 1.) * 10.;
        let i = (at as usize).min(9);
        let offsets = self.arm.offsets;
        let offset = offsets[i] + (offsets[i + 1] - offsets[i]) * (at - i as f32);
        std::array::from_fn(|axis| {
            self.from[axis] + (self.to[axis] - self.from[axis]) * t + self.normal[axis] * offset
        })
    }

    pub fn draw(&self, map: &Mercury, active: bool, waker: Option<&rune::Waker>) -> El {
        let [x, y] = self.arm.start;
        let (dx, dy) = (self.arm.end[0] - x, self.arm.end[1] - y);
        let (w, h) = ((dx.abs() + 24.) * self.sx, (dy.abs() + 24.) * self.sy);
        let left = (x + dx * 0.5) * self.sx - w * 0.5;
        let top = (y + dy * 0.5) * self.sy - h * 0.5;
        el().role("presentation")
            .pixels_wrap(
                map.pixels(active, waker),
                [-left, -top, 1100. * self.sx, 730. * self.sy],
                rune::PixelsWrap::Extend,
            )
            .size(w, h)
            .absolute(
                (self.from[0] + self.to[0] - w) * 0.5,
                (self.from[1] + self.to[1] - h) * 0.5,
            )
            .rotate(self.turn)
            // The camera and ring already interpolate both endpoints.
            .instant_changes()
    }
}
