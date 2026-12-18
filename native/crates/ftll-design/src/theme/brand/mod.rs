//! FTLL / Desktop, 00 Brand guide. The launch and both app icons keep their night colours.

mod palette;
pub(super) use palette::{LIGHT, NIGHT};
pub use palette::{Palette, palette};

use std::sync::OnceLock;

use rune::{El, Family, ImageFilter, Pixels, TextStyle, el};

use super::{Theme, dither};

/// Paper project marks. Light grounds need darker swatches to retain the same contrast.
pub fn project_colors(th: &Theme) -> [rune::Color; 6] {
    if th.dark {
        ["#6AC3A3", "#8BAAE7", "#DA917F", "#E9C877", "#C29EBD", "#949AA1"]
    } else {
        ["#20745E", "#365C9D", "#9D4639", "#805E10", "#824C7B", "#525D68"]
    }
    .map(super::swatch)
}

pub const RADIUS_KEY: f32 = 2.;
pub const RADIUS_CARD: f32 = 6.;
pub const RADIUS_FIELD: f32 = 7.;
pub const RADIUS_PROJECT: f32 = 9.;
pub const RADIUS_PHRASE: f32 = 10.;
pub const RADIUS_SHEET: f32 = 12.;

pub const FLEET_TITLE: TextStyle = geist(30., 480., 45.).tracking(-1.05);
pub const PAGE_TITLE: TextStyle = geist(32., 450., 40.).tracking(-1.12);
pub const SECTION: TextStyle = geist(16., 550., 24.);
pub const PANEL_TITLE: TextStyle = geist(21., 500., 32.);
pub const PROJECT_NAME: TextStyle = geist(19., 480., 29.).tracking(-0.532);
pub const TITLE: TextStyle = geist(20., 500., 28.);
pub const BODY: TextStyle = geist(15., 400., 24.);
pub const CODE: TextStyle = mono(13., 400., 20.);

pub const fn geist(size: f32, weight: f32, line_height: f32) -> TextStyle {
    TextStyle::new(size, weight).lh(line_height)
}

pub const fn mono(size: f32, weight: f32, line_height: f32) -> TextStyle {
    geist(size, weight, line_height).mono()
}

pub const fn pixel(size: f32, weight: f32, line_height: f32) -> TextStyle {
    geist(size, weight, line_height)
        .family(Family::Named("Geist Pixel"))
        .variations("'ELSH' 100")
}

/// Decode the checked-in, 8-bit RGBA layers shared with onboarding.
pub(super) fn decode(bytes: &'static [u8]) -> Pixels {
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes))
        .read_info()
        .expect("brand PNG");
    let mut rgba = vec![0; reader.output_buffer_size().expect("bounded artwork")];
    let info = reader.next_frame(&mut rgba).expect("complete artwork");
    assert_eq!(info.color_type, png::ColorType::Rgba);
    assert_eq!(info.bit_depth, png::BitDepth::Eight);
    Pixels::from_rgba(info.width, info.height, rgba)
}

macro_rules! artwork {
    ($file:literal) => {{
        static IMAGE: OnceLock<Pixels> = OnceLock::new();
        IMAGE.get_or_init(|| decode(include_bytes!(concat!("../../../assets/brand/", $file, ".png"))))
    }};
}

fn wordmark_art() -> &'static Pixels {
    artwork!("wordmark")
}

fn image(p: &Pixels) -> El {
    el().role("img")
        .label("FTLL")
        .pixels(p)
        .image_filter(ImageFilter::Nearest)
}

/// Paper's chrome horizon moves down four pixels and back once on connection.
pub const HORIZON: &[usize] = &[1, 2, 3, 4, 3, 2, 1];
const DEPTH: usize = 4;
const SHADOW: [u8; 4] = [54, 58, 66, 255];

// scripts/brand.py doubles a 4 × 4 Bayer tile. Sample each phase from the
// preceding rows of ink, wherever the mask has it. The edges and shadow stay put.
fn shift_horizon(pixels: &mut [[u8; 4]], width: usize, offset: usize) {
    const PERIOD: usize = 8;
    let ink = |p: &[u8; 4]| p[3] != 0 && *p != SHADOW;
    for y in (offset * 2..pixels.len() / width).rev() {
        let (above, row) = pixels.split_at_mut(y * width);
        let start = above.len() - offset * 2 * width;
        let source = &above[start..start + width];
        let tile: [_; PERIOD] =
            std::array::from_fn(|x| source.iter().skip(x).step_by(PERIOD).copied().find(ink));
        for (x, pixel) in row[..width].iter_mut().enumerate() {
            if ink(pixel)
                && let Some(color) = tile[x % PERIOD]
            {
                *pixel = color;
            }
        }
    }
}

// At sidebar size the white cap disappears on paper and the offset shadow joins the
// strokes. Keep the Bayer pattern but give its highlights and sunset the light palette.
fn compact_mark(th: &Theme, horizon: usize) -> &'static Pixels {
    let original = artwork!("wordmark-small");
    let offset = if th.reduced_motion { 0 } else { horizon.min(DEPTH) };
    if th.dark && offset == 0 {
        return original;
    }
    static INK: [[OnceLock<Pixels>; DEPTH + 1]; 2] = [const { [const { OnceLock::new() }; DEPTH + 1] }; 2];
    INK[usize::from(th.dark)][offset].get_or_init(|| {
        let p = palette(th);
        let (w, h, mut rgba) = original.to_rgba().expect("embedded wordmark");
        if offset > 0 {
            shift_horizon(rgba.as_chunks_mut::<4>().0, w as usize, offset);
            if th.dark {
                return Pixels::from_rgba(w, h, rgba);
            }
        }
        for pixel in rgba.as_chunks_mut::<4>().0 {
            let ink = match *pixel {
                [255, 255, 255, 255] => p.foreground,
                [143, 184, 255, 255] => p.chart_3,
                [255, 95, 162, 255] => p.pink,
                [255, 178, 36, 255] => p.signal,
                SHADOW => rune::Color::TRANSPARENT,
                _ => continue,
            };
            *pixel = ink.premul_srgb(1.).map(|c| (c * 255.).round() as u8);
        }
        Pixels::from_rgba(w, h, rgba)
    })
}

pub fn wordmark(th: &Theme, width: f32) -> El {
    let p = if width <= 112. {
        compact_mark(th, 0)
    } else {
        wordmark_art()
    };
    fitted(p, width)
}

fn fitted(p: &Pixels, width: f32) -> El {
    let (w, h) = p.size();
    image(p).size(width, width * h as f32 / w as f32)
}

pub(crate) fn chrome_mark(th: &Theme, horizon: usize) -> El {
    // Each pose is a whole Bayer tile phase. Blending would soften the ink.
    fitted(compact_mark(th, horizon), 60.).motion_intent(rune::MotionIntent::STEP)
}

pub fn symbol(_th: &Theme, size: f32) -> El {
    let p = if size <= 16. {
        artwork!("lorenz-16")
    } else if size <= 32. {
        artwork!("lorenz-32")
    } else if size <= 64. {
        artwork!("lorenz-64")
    } else {
        artwork!("lorenz-112")
    };
    image(p).size(size, size)
}

pub fn fleet_field() -> El {
    el().role("presentation").pixels(artwork!("fleet-field"))
}

/// Paper's MachineIcon, NetworkNode and RouteIcon share one decoded image per device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MachineIcon {
    Mac,
    Server,
    Studio,
    Terminal,
    Vm,
}

impl MachineIcon {
    pub fn icon(self, size: f32) -> El {
        let pixels = match self {
            Self::Mac => artwork!("../onboarding/particle-mac"),
            Self::Server => artwork!("../onboarding/particle-server"),
            Self::Studio => artwork!("../onboarding/particle-studio"),
            Self::Terminal => artwork!("../onboarding/particle-terminal"),
            Self::Vm => artwork!("../onboarding/particle-vm"),
        };
        el().role("presentation").pixels(pixels).size(size, size)
    }

    /// NetworkNode sizes its artwork within a larger layout box. A viewer gets
    /// a slightly larger Mac than a Mac running work.
    pub fn node(self, size: f32) -> El {
        self.icon(size * 0.55)
    }

    pub fn viewer(size: f32) -> El {
        Self::Mac.icon(size * 0.58)
    }
}

/// Paper uses a separate pixel drawing for compact avatars. The larger wisp
/// has a denser version for diagrams and the original particles for full-size art.
pub fn construct(_th: &Theme, size: f32) -> El {
    let art = el().role("presentation").size(size, size);
    if size <= 64. {
        // The boundaries are the midpoints between Paper's pixel drawings.
        let p = match size {
            ..19. => artwork!("construct-16"),
            ..23. => artwork!("construct-22"),
            ..28. => artwork!("construct-24"),
            ..40. => artwork!("construct-32"),
            ..56. => artwork!("construct-48"),
            _ => artwork!("construct-64"),
        };
        return art.pixels(p).image_filter(ImageFilter::Nearest);
    }
    let p = if size <= 220. {
        artwork!("construct-small")
    } else {
        artwork!("construct")
    };
    art.pixels(p)
}

/// The second construct in the shared-work illustration.
pub fn maya(_th: &Theme, size: f32) -> El {
    let p = if size <= 220. {
        artwork!("maya-small")
    } else {
        artwork!("maya")
    };
    el().role("presentation").pixels(p).size(size, size)
}

pub fn app_icon(size: f32, beta: bool) -> El {
    let p = match (beta, size) {
        (false, _) => artwork!("app"),
        (true, ..=16.) => artwork!("beta-16"),
        (true, ..=32.) => artwork!("beta-32"),
        (true, ..=64.) => artwork!("beta-64"),
        (true, _) => artwork!("beta"),
    };
    image(p)
        .size(size, size)
        .label(if beta { "FTLL Beta" } else { "FTLL" })
}

pub const LAUNCH_SECONDS: f64 = 1.6;

/// The host supplies normalized progress and stops its clock at 1. The artwork keeps the
/// guide's 1440 by 900 composition. The system draws the window controls above this layer.
pub fn launch(th: &Theme, progress: f32, reduced: bool) -> El {
    let t = if reduced || th.reduced_motion {
        1.
    } else {
        progress.clamp(0., 1.)
    };
    let word = ((t - 0.75) * 4.).clamp(0., 1.);
    let mark = el()
        .role("img")
        .label("FTLL")
        .pixels_fit(wordmark_art(), rune::SurfaceFit::Fit)
        .image_filter(ImageFilter::Nearest)
        .key("brand-launch-wordmark")
        .w_frac(438. / 1440.)
        .h_frac(162. / 900.)
        // The launch clock already eases the ink. A second spring here would
        // keep the last frame dim when the title bar takes over.
        .opacity(word * word * (3. - 2. * word))
        .opacity_motion(rune::Anim::INSTANT);
    rune::col()
        .key("brand-launch")
        .w_full()
        .h_full()
        .items_center()
        .fill(palette::NIGHT.background)
        .child(
            dither::slot(th, dither::id::SAND, dither::Spec::sand(t))
                .absolute(0., 0.)
                .w_full()
                .h_full(),
        )
        .child(el().h_frac(96. / 900.))
        // Skipping the wind before the name appears shouldn't fly an invisible mark.
        .child(if word > 0. {
            mark.matched("launch-to-setup")
        } else {
            mark
        })
}
