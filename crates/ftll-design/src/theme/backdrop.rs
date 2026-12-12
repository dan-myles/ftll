//! The backdrop: a deep-space picture behind the sidebar, seen through FTLL's own frosted
//! material: the picture ordered-dithered, then blurred heavily, so the dither turns into a fine
//! frost; then tinted, and given a faint grain.
//!
//! Photographs ship as PNGs. The skies are procedural. [`pixels`] renders a picture
//! once for a theme, a frost and a size (heights round up to [`HEIGHT_STEP`], so a window resize
//! regenerates rarely), runs the material's passes over it on the CPU and caches the result as a
//! texture. The window shows that texture: one textured quad, nothing at all at rest.
//!
//! [`Backdrop`] and [`Frost`] are the tokens. The app ships [`WINNER`] under [`FROST`]; a setting
//! can swap either.

use std::cell::RefCell;
use std::collections::HashMap;

use rune::{El, Pixels, el};

use super::{Theme, mark, photo};

/// A backdrop picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Backdrop {
    /// The theme's own: [`DARK_DEFAULT`] in dark, [`LIGHT_DEFAULT`] in light.
    Default,
    /// The observatory strip sits above the list instead of behind it.
    Lookout,
    /// Clouds of violet, rose and teal gas over a sparse starfield.
    Nebula,
    /// A planet's night side along the bottom, its atmosphere lit at the rim, under stars.
    Horizon,
    /// Stars stretched into streaks from a point ahead: the jump to light speed.
    Streaks,
    /// The horizon risen: the limb high in the panel, its glow filling the lower half, and stars
    /// faint through the frost above. Generated: "Space" in Settings.
    Rise,
    /// A photograph, printed in colour dots (`theme::photo`).
    Photo(Picture),
}

/// The photographs the sidebar can show (sources in `assets/ATTRIBUTION.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Picture {
    /// The Pillars of Creation, JWST: the dark theme's.
    Pillars,
    /// The Temple of Poseidon at Sounion, at sunset: the light theme's.
    SounionSunset,
}

impl Picture {
    pub const ALL: [Picture; 2] = [Picture::Pillars, Picture::SounionSunset];

    /// Its name in Settings.
    pub fn title(self) -> &'static str {
        match self {
            Picture::Pillars => "Pillars of Creation",
            Picture::SounionSunset => "Sounion at sunset",
        }
    }

    /// Encoded artwork, also used to invalidate saved sidebar prints.
    pub fn png(self) -> &'static [u8] {
        match self {
            Picture::Pillars => include_bytes!("../../assets/backdrop/pillars.png"),
            Picture::SounionSunset => include_bytes!("../../assets/backdrop/sounion-sunset.png"),
        }
    }

    /// A print hangs from the top at its original aspect ratio. The embedded
    /// PNG's IHDR gives us its size without a decode on a disk cache hit.
    pub fn print_size(self, width: f32) -> (u32, u32) {
        let png = self.png();
        let source_w = u32::from_be_bytes(png[16..20].try_into().unwrap());
        let source_h = u32::from_be_bytes(png[20..24].try_into().unwrap());
        let w = (width / 0.5).ceil().max(1.0) as u32;
        let h = (source_h as f32 * (w as f32 / 2.0) / source_w as f32).ceil() as u32 * 2;
        (w, h)
    }

    /// The hardest ground the picture can print over `ground`, of every dot at any size
    /// ([`photo::dots`]): the brightest on dark, where the inks are light, the darkest on light.
    fn extreme(self, dark: bool, ground: rune::Color) -> rune::Color {
        // Every dot of the picture, decoded: tens of milliseconds, so once per picture, theme and
        // ground. A view that isn't memoised (onboarding's panel) asks on every rebuild.
        type Key = (Picture, bool, [u32; 4]);
        thread_local! {
            static EXTREMES: RefCell<HashMap<Key, rune::Color>> = RefCell::new(HashMap::new());
        }
        let key = (
            self,
            dark,
            [ground.r, ground.g, ground.b, ground.a].map(f32::to_bits),
        );
        if let Some(found) = EXTREMES.with(|cache| cache.borrow().get(&key).copied()) {
            return found;
        }
        let found = self.extreme_now(dark, ground);
        EXTREMES.with(|cache| cache.borrow_mut().insert(key, found));
        found
    }

    fn extreme_now(self, dark: bool, ground: rune::Color) -> rune::Color {
        use crate::audit::contrast::luminance;
        let decode = rune::theme::srgb_decode;
        photo::dots(self.photo(), dark)
            .into_iter()
            .map(|d| {
                let c = |k: usize| decode(f32::from(d[k]) / 255.0);
                let top = rune::Color {
                    r: c(0),
                    g: c(1),
                    b: c(2),
                    a: f32::from(d[3]) / 255.0,
                };
                super::over(top, ground)
            })
            .min_by(|a, b| {
                let order = luminance(*a).total_cmp(&luminance(*b));
                if dark { order.reverse() } else { order }
            })
            .unwrap_or(ground)
    }

    /// The picture at block resolution, decoded once.
    fn photo(self) -> &'static photo::Photo {
        use std::sync::OnceLock;
        static DECODED: [OnceLock<photo::Photo>; 2] = [const { OnceLock::new() }; 2];
        let i = Picture::ALL.iter().position(|p| *p == self).unwrap_or(0);
        DECODED[i].get_or_init(|| photo::decode(self.png()))
    }
}

impl Backdrop {
    pub const ALL: [Backdrop; 6] = [
        Backdrop::Nebula,
        Backdrop::Horizon,
        Backdrop::Streaks,
        Backdrop::Rise,
        Backdrop::Photo(Picture::Pillars),
        Backdrop::Photo(Picture::SounionSunset),
    ];

    /// What this backdrop draws in a theme: `Default` takes the theme's own.
    pub fn resolve(self, dark: bool) -> Backdrop {
        match self {
            Backdrop::Default if dark => DARK_DEFAULT,
            Backdrop::Default => LIGHT_DEFAULT,
            b => b,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Backdrop::Default => "default",
            Backdrop::Lookout => "lookout",
            Backdrop::Nebula => "nebula",
            Backdrop::Horizon => "horizon",
            Backdrop::Streaks => "streaks",
            Backdrop::Rise => "rise",
            Backdrop::Photo(Picture::Pillars) => "pillars",
            Backdrop::Photo(Picture::SounionSunset) => "sounion-sunset",
        }
    }
}

/// What the dark theme shows by default: the user's pick from the colour contact sheet of six.
pub const DARK_DEFAULT: Backdrop = Backdrop::Photo(Picture::Pillars);
/// What the light theme shows by default: the user's pick from the colour contact sheet of six.
pub const LIGHT_DEFAULT: Backdrop = Backdrop::Photo(Picture::SounionSunset);

/// What the app ships: each theme's own.
pub const WINNER: Backdrop = Backdrop::Default;

/// Points per picture pixel for `b`: a photograph is printed at 2 px a point (its dither blocks
/// are a point); the generated skies at 1.
fn px_of(b: Backdrop) -> f32 {
    if matches!(b, Backdrop::Photo(_)) { 0.5 } else { PX }
}

/// How the material frosts the picture: how coarse the dither before the blur, how far the
/// blur, how strong the crisp dither laid over it on the 2 pt grid, and how much grain.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Frost {
    /// Soft: the dither melts into the blur; only a faint grain is left.
    Soft,
    /// Grain: a lighter blur, the ordered dither showing through it as a fine texture.
    Grain,
    /// Pixel: a light blur, the dither plain on the 2 pt grid, in brightness only.
    #[default]
    Pixel,
}

impl Frost {
    pub const ALL: [Frost; 3] = [Frost::Soft, Frost::Grain, Frost::Pixel];

    pub fn key(self) -> &'static str {
        match self {
            Frost::Soft => "soft",
            Frost::Grain => "grain",
            Frost::Pixel => "pixel",
        }
    }

    /// Steps per channel of the dither before the blur: fewer, coarser.
    fn levels(self) -> f32 {
        match self {
            Frost::Soft => 6.0,
            Frost::Grain => 6.0,
            Frost::Pixel => 5.0,
        }
    }

    /// The blur, as Gaussian sigma in points.
    fn sigma(self) -> f32 {
        match self {
            Frost::Soft => 14.0,
            Frost::Grain => 9.0,
            Frost::Pixel => 6.0,
        }
    }

    /// The crisp ordered dither over the blur: its share, and its steps per channel.
    fn crisp(self) -> (f32, f32) {
        match self {
            Frost::Soft => (0.0, 1.0),
            Frost::Grain => (0.5, 22.0),
            Frost::Pixel => (0.62, 14.0),
        }
    }

    /// The grain after it, in 8-bit steps either way.
    fn grain(self) -> f32 {
        match self {
            Frost::Soft => 1.6,
            Frost::Grain => 1.2,
            Frost::Pixel => 0.8,
        }
    }
}

/// The frost FTLL ships: the tournament's winner.
pub const FROST: Frost = Frost::Pixel;

/// Heights round up to a multiple of this, in points, so a live resize regenerates rarely: the
/// picture is anchored at the bottom (where the horizon is) and a little of its top is cut off.
pub const HEIGHT_STEP: f32 = 128.0;

/// One picture pixel, in points: fine enough that the grain reads as grain.
pub const PX: f32 = 1.0;

/// How strongly the material covers the picture: the tint's share.
fn cover(dark: bool) -> f32 {
    if dark { 0.42 } else { 0.76 }
}

/// The material's tint.
fn tint(th: &Theme) -> [f32; 3] {
    let c = if th.dark { th.base } else { th.panel };
    [c.r, c.g, c.b]
}

/// The brightest a dark material may get (relative luminance), and the darkest a light one may:
/// what keeps `ink3` on it at 4.5:1 over any part of the picture.
fn luminance_bound(th: &Theme) -> f32 {
    // Solve WCAG's ratio for the ground with a margin over 4.5 that the grain can't eat.
    let ink3 = crate::audit::contrast::luminance(th.on_glass().ink3);
    let ink2 = crate::audit::contrast::luminance(th.on_glass().ink2);
    if th.dark {
        (ink3 + 0.05) / 4.75 - 0.05
    } else {
        (ink2.min(ink3) + 0.05) * 4.75 - 0.05
    }
}

type Key = (Backdrop, Frost, bool, u32, u32);

thread_local! {
    static CACHE: RefCell<HashMap<Key, Pixels>> = RefCell::new(HashMap::new());
}

/// The picture under its material for `th`, `width` by `height` points, from the cache.
pub fn pixels(b: Backdrop, frost: Frost, th: &Theme, width: f32, height: f32) -> Pixels {
    let (w, h) = match b {
        // A photograph is as tall as it is drawn across the width, its Haze fading it out.
        Backdrop::Photo(p) => p.print_size(width),
        _ => grid(width, height, px_of(b)),
    };
    CACHE.with(|cache| {
        cache
            .borrow_mut()
            .entry((b, frost, th.dark, w, h))
            .or_insert_with(|| Pixels::from_rgba(w, h, render(b, frost, th, w, h)))
            .clone()
    })
}

/// The picture's size in picture pixels for a box `width` by `height` points.
fn grid(width: f32, height: f32, px: f32) -> (u32, u32) {
    let height = (height / HEIGHT_STEP).ceil().max(1.0) * HEIGHT_STEP;
    ((width / px).ceil().max(1.0) as u32, (height / px) as u32)
}

/// The backdrop filling a box `width` by `height` points, out of flow, its foot on the box's
/// foot: what a sidebar puts under its content.
pub fn view(b: Backdrop, frost: Frost, th: &Theme, width: f32, height: f32) -> El {
    let b = b.resolve(th.dark);
    let p = pixels(b, frost, th, width, height);
    view_pixels(b, th, height, &p)
}

/// Mount an already prepared print with the same key and placement as a snapshot.
pub fn view_pixels(b: Backdrop, th: &Theme, height: f32, p: &Pixels) -> El {
    let px = px_of(b);
    let (w, h) = p.size();
    // A photograph hangs from the top, as Monocode's Haze does; a generated sky stands on the
    // foot.
    let top = if matches!(b, Backdrop::Photo(_)) {
        0.0
    } else {
        height - h as f32 * px
    };
    let print = el()
        .key("backdrop")
        .role("presentation")
        .absolute(0.0, top)
        .size(w as f32 * px, h as f32 * px)
        .mark(super::frost::print_mark(p))
        .pixels(p)
        .opacity(if th.texture == super::Texture::Quiet {
            super::dither::QUIET
        } else {
            1.0
        });
    match b {
        Backdrop::Photo(picture) => super::dither::resolve_print(th, picture, print),
        _ => print,
    }
}

/// The picture with its material, as 8-bit sRGB RGBA, `w` by `h` picture pixels.
pub fn render(b: Backdrop, frost: Frost, th: &Theme, w: u32, h: u32) -> Vec<u8> {
    if let Backdrop::Photo(p) = b {
        let mut dots = photo::print(p.photo(), th.dark, w as usize, h as usize);
        frost_print(&mut dots, w as usize, h as usize, frost);
        return dots;
    }
    let (wu, hu) = (w as usize, h as usize);
    let aspect = h as f32 / w as f32;
    // 1. The picture, dithered coarsely in encoded sRGB, kept linear.
    let levels = frost.levels();
    let mut img = vec![[0.0f32; 3]; wu * hu];
    for y in 0..h {
        for x in 0..w {
            // Coordinates in widths: x 0..1 across, y 0..aspect down.
            let (u, v) = ((x as f32 + 0.5) / w as f32, (y as f32 + 0.5) / w as f32);
            let sky = match b {
                Backdrop::Nebula => nebula(u, v, x, y),
                Backdrop::Horizon => horizon(u, v, aspect, x, y, 0.32, 0.08),
                Backdrop::Streaks => streaks(u, v, aspect, x, y),
                Backdrop::Rise => horizon(u, v, aspect, x, y, 0.95, 0.16),
                Backdrop::Default | Backdrop::Lookout | Backdrop::Photo(_) => [0.0; 3],
            };
            let t = mark::bayer(y as usize, x as usize);
            img[y as usize * wu + x as usize] =
                sky.map(|c| decode(((encode(c) * levels + t - 0.5).round() / levels).clamp(0.0, 1.0)));
        }
    }
    // 2. Blurred: three box passes each way, about a Gaussian of the frost's sigma.
    let sigma = frost.sigma() / PX;
    let radius = (((12.0 * sigma * sigma / 3.0) + 1.0).sqrt() / 2.0)
        .floor()
        .max(1.0) as usize;
    for _ in 0..3 {
        box_blur(&mut img, wu, hu, radius, true);
        box_blur(&mut img, wu, hu, radius, false);
    }
    // Stars faint through the frost: points laid over the blur, fading out toward the limb.
    if b == Backdrop::Rise {
        for (i, px) in img.iter_mut().enumerate() {
            let (x, y) = ((i % wu) as u32, (i / wu) as u32);
            let fade = 1.0 - smooth(0.25, 0.6, y as f32 / hu as f32);
            let star = stars(x, y, 0.0035) * fade * 0.55;
            *px = px.map(|c| c + star * 0.95);
        }
    }
    // 3. The tint, the luminance bound, and a faint grain.
    let tint = tint(th);
    let cover = cover(th.dark);
    let bound = luminance_bound(th);
    let grain = frost.grain();
    let (crisp, steps) = frost.crisp();
    // On a light ground the dots carry further: half the share.
    let crisp = if th.dark { crisp } else { crisp * 0.5 };
    let fit = |mixed: [f32; 3]| {
        let lum = 0.2126 * mixed[0] + 0.7152 * mixed[1] + 0.0722 * mixed[2];
        if th.dark && lum > bound {
            mixed.map(|c| c * bound / lum)
        } else if !th.dark && lum < bound {
            // Lift toward white until the floor holds.
            let t = (bound - lum) / (1.0 - lum).max(1e-4);
            mixed.map(|c| c + (1.0 - c) * t)
        } else {
            mixed
        }
    };
    let mut out = Vec::with_capacity(wu * hu * 4);
    for (i, sky) in img.iter().enumerate() {
        // Dark: the tint over the picture. Light: the picture's colour multiplied into the
        // tint, as much as the picture is bright there, so gas reads as pastel and empty space
        // as the tint.
        let mixed = if th.dark {
            [0, 1, 2].map(|k| sky[k] * (1.0 - cover) + tint[k] * cover)
        } else {
            let peak = sky[0].max(sky[1]).max(sky[2]).max(1e-4);
            // Gentler than the dark side: on a light ground colour carries further, and the
            // glow behind the middle rows read heavy at 2.0.
            let strength = (peak * 2.2).min(1.0) * (1.0 - cover) * 0.8;
            [0, 1, 2].map(|k| tint[k] * (1.0 - strength * (1.0 - sky[k] / peak)))
        };
        let (x, y) = ((i % wu) as i32, (i / wu) as i32);
        // The crisp dither: each 2 pt cell's brightness snaps to one of `steps`, Bayer choosing
        // which way, and every channel moves by the same amount, so the dots are light, not
        // colour; mixed over the smooth frost at its share. Then the bound again, since a snap
        // can step up.
        let fitted = fit(mixed);
        let fitted = if crisp > 0.0 {
            let t = mark::bayer((y / 2) as usize, (x / 2) as usize);
            let luma = encode(0.2126 * fitted[0] + 0.7152 * fitted[1] + 0.0722 * fitted[2]);
            let q = ((luma * steps + t - 0.5).round() / steps).clamp(0.0, 1.0);
            let shift = (q - luma) * crisp;
            fit(fitted.map(|c| decode((encode(c) + shift).clamp(0.0, 1.0))))
        } else {
            fitted
        };
        // One grain for all three channels, so it is light, not colour.
        let n = (hash(x, y, 91) - 0.5) * 2.0 * grain;
        for c in fitted {
            out.push((encode(c) * 255.0 + n).round().clamp(0.0, 255.0) as u8);
        }
        out.push(255);
    }
    out
}

/// The wash a sidebar row lays under itself over `b` in `th`: a photograph's dots run at full
/// brightness (dark) or deep (light), and the rows read through this. Its opacity is solved so
/// text in every ink over the wash on the most extreme dot clears 4.6:1. `None` where the
/// backdrop already keeps text at 4.5:1 everywhere.
pub fn row_wash(b: Backdrop, th: &Theme) -> Option<rune::Color> {
    use crate::audit::contrast::ratio;
    let Backdrop::Photo(picture) = b.resolve(th.dark) else {
        return None;
    };
    let ground = th.panel;
    let glass = th.on_glass();
    // The hardest ground the picture can print: its brightest dot on dark, its darkest on light.
    let extreme = picture.extreme(th.dark, ground);
    let wash = |a: f32| ground.alpha(a);
    let reads = |a: f32| {
        let under = super::over(wash(a), extreme);
        [glass.ink, glass.ink2, glass.ink3]
            .iter()
            .all(|&ink| ratio(ink, under) >= 4.6)
    };
    let (mut lo, mut hi) = (0.0f32, 1.0f32);
    for _ in 0..24 {
        let mid = (lo + hi) / 2.0;
        if reads(mid) { hi = mid } else { lo = mid }
    }
    // Round up to a step of 0.05 (more wash only reads better), and past the float tint's alpha:
    // a wash is not glass, and the render audit flags the float tint drawn without a blur.
    let mut a = (hi * 20.0).ceil() / 20.0;
    if (a - th.float.a).abs() < 0.02 {
        a = (a + 0.05).min(1.0);
    }
    Some(wash(a))
}

/// Each 4 pt tile contains a complete Bayer cell. Resolve its mean before
/// blurring so downsampling never aliases the print into stripes. Keep the
/// original dots in focus at the crown and let the frost rise behind the list.
/// This runs on a texture cache miss, never on a scroll or a thread update.
fn frost_print(dots: &mut [u8], w: usize, h: usize, frost: Frost) {
    const TILE: usize = 8;
    if w == 0 || h == 0 {
        return;
    }
    let (tw, th) = (w.div_ceil(TILE), h.div_ceil(TILE));
    let mut image = vec![[0.; 3]; tw * th];
    for ty in 0..th {
        for tx in 0..tw {
            let mut sum = [0.; 3];
            let mut count = 0.;
            for y in (ty * TILE..((ty + 1) * TILE).min(h)).step_by(2) {
                for x in (tx * TILE..((tx + 1) * TILE).min(w)).step_by(2) {
                    let i = (y * w + x) * 4;
                    for k in 0..3 {
                        sum[k] += f32::from(dots[i + k]);
                    }
                    count += 1.;
                }
            }
            image[ty * tw + tx] = sum.map(|v| v / count);
        }
    }
    let radius = (frost.sigma() / 4.).round() as usize;
    for _ in 0..3 {
        box_blur(&mut image, tw, th, radius, true);
        box_blur(&mut image, tw, th, radius, false);
    }
    for y in (48..h).step_by(2) {
        let t = smooth(48., 240., y as f32) * (1.0 - frost.crisp().0);
        for x in (0..w).step_by(2) {
            let blur = image[(y / TILE) * tw + x / TILE];
            let i = (y * w + x) * 4;
            let colour = [0, 1, 2].map(|k| {
                let dot = f32::from(dots[i + k]);
                (dot + t * (blur[k] - dot)).round() as u8
            });
            for row in y..(y + 2).min(h) {
                let j = (row * w + x) * 4;
                dots[j..j + 3].copy_from_slice(&colour);
                if x + 1 < w {
                    dots[j + 4..j + 7].copy_from_slice(&colour);
                }
            }
        }
    }
}

/// One box-blur pass of radius `r` over `img`, across (`horizontal`) or down; edges clamp.
fn box_blur(img: &mut [[f32; 3]], w: usize, h: usize, r: usize, horizontal: bool) {
    let (lines, len) = if horizontal { (h, w) } else { (w, h) };
    let at = |line: usize, i: usize| if horizontal { line * w + i } else { i * w + line };
    let mut row = vec![[0.0f32; 3]; len];
    let span = (2 * r + 1) as f32;
    for line in 0..lines {
        for (i, px) in row.iter_mut().enumerate() {
            *px = img[at(line, i)];
        }
        let get = |i: isize| row[i.clamp(0, len as isize - 1) as usize];
        let mut sum = [0.0f32; 3];
        for i in -(r as isize)..=(r as isize) {
            let p = get(i);
            for k in 0..3 {
                sum[k] += p[k];
            }
        }
        for i in 0..len {
            img[at(line, i)] = sum.map(|v| v / span);
            let (add, drop) = (get(i as isize + r as isize + 1), get(i as isize - r as isize));
            for k in 0..3 {
                sum[k] += add[k] - drop[k];
            }
        }
    }
}

fn encode(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    }
}

fn decode(v: f32) -> f32 {
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// A colour given in sRGB 0..255, as linear.
fn srgb(r: u8, g: u8, b: u8) -> [f32; 3] {
    [r, g, b].map(|c| decode(f32::from(c) / 255.0))
}

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

fn add(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + b[i] * t)
}

fn smooth(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A hash of two integers into 0..1.
fn hash(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ seed.wrapping_mul(0xcb1a_b31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x5bd1_e995);
    h ^= h >> 15;
    (h & 0x00ff_ffff) as f32 / 16_777_216.0
}

/// Value noise, smoothly interpolated.
fn noise(x: f32, y: f32, seed: u32) -> f32 {
    let (ix, iy) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - x.floor(), y - y.floor());
    let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let a = hash(ix, iy, seed);
    let b = hash(ix + 1, iy, seed);
    let c = hash(ix, iy + 1, seed);
    let d = hash(ix + 1, iy + 1, seed);
    let top = a + (b - a) * sx;
    let bottom = c + (d - c) * sx;
    top + (bottom - top) * sy
}

/// Fractal noise: `octaves` of [`noise`], each twice as fine and half as strong.
fn fbm(x: f32, y: f32, octaves: u32, seed: u32) -> f32 {
    let (mut sum, mut amp, mut f, mut norm) = (0.0, 0.5, 1.0, 0.0);
    for o in 0..octaves {
        sum += noise(x * f, y * f, seed + o * 17) * amp;
        norm += amp;
        amp *= 0.5;
        f *= 2.03;
    }
    sum / norm
}

/// Stars: a sparse scatter, a few bright, the rest faint, each one picture pixel.
fn stars(x: u32, y: u32, density: f32) -> f32 {
    let r = hash(x as i32, y as i32, 7);
    if r > 1.0 - density {
        let k = (r - (1.0 - density)) / density;
        0.25 + 0.75 * k * k
    } else {
        0.0
    }
}

const SPACE: [u8; 3] = [6, 7, 16];

fn nebula(u: f32, v: f32, x: u32, y: u32) -> [f32; 3] {
    let space = srgb(SPACE[0], SPACE[1], SPACE[2]);
    let violet = srgb(92, 52, 170);
    let rose = srgb(196, 72, 140);
    let teal = srgb(40, 150, 170);
    // Domain-warped clouds: the warp gives the gas its folds.
    let (wx, wy) = (
        fbm(u * 2.2, v * 2.2, 4, 3),
        fbm(u * 2.2 + 5.2, v * 2.2 + 1.3, 4, 4),
    );
    let density = fbm(u * 2.6 + wx * 1.6, v * 2.6 + wy * 1.6, 5, 11);
    let gas = smooth(0.42, 0.78, density);
    let hue = fbm(u * 1.3 + 9.0, v * 1.3, 3, 21);
    let colour = if hue < 0.5 {
        mix(violet, rose, smooth(0.25, 0.5, hue))
    } else {
        mix(violet, teal, smooth(0.5, 0.75, hue))
    };
    // Brighter knots inside the gas.
    let core = smooth(0.66, 0.9, density);
    let mut c = mix(space, colour, gas * 0.85);
    c = add(c, mix(colour, [1.0, 0.9, 0.95], 0.4), core * 0.5);
    // Dark lanes of dust across it.
    let dust = smooth(0.55, 0.75, fbm(u * 5.0 + 2.0, v * 5.0, 4, 31));
    c = mix(c, space, dust * gas * 0.55);
    add(c, [0.9, 0.92, 1.0], stars(x, y, 0.012) * (1.0 - gas * 0.7))
}

/// A planet's limb `rise` widths above the foot at its highest, its glow reaching `reach` widths.
fn horizon(u: f32, v: f32, aspect: f32, x: u32, y: u32, rise: f32, reach: f32) -> [f32; 3] {
    let space = srgb(SPACE[0], SPACE[1], SPACE[2]);
    let air = srgb(70, 140, 255);
    let warm = srgb(255, 170, 110);
    let ground = srgb(10, 12, 22);
    // A planet far wider than the box, its limb arcing across the whole width under the
    // sidebar's last rows: highest at the middle, a third of a width above the foot.
    let (cx, r) = (0.5, 3.0);
    let cy = aspect - rise + r;
    let d = ((u - cx).powi(2) + (v - cy).powi(2)).sqrt() - r;
    let mut c = space;
    // A faint band of the galaxy behind it, high up.
    let band = (-(v - aspect * 0.3 - (u - 0.5) * 0.6).powi(2) * 18.0).exp();
    c = add(c, srgb(60, 50, 90), band * fbm(u * 6.0, v * 6.0, 4, 5) * 0.9);
    c = add(c, [0.9, 0.92, 1.0], stars(x, y, 0.012) * (1.0 - band * 0.3));
    if d < 0.0 {
        // The night side: nearly black, lighter toward the limb, where the atmosphere's light
        // scatters a long way down before it fades.
        let rim = (1.0 + d / (reach * 4.0)).clamp(0.0, 1.0);
        c = mix(ground, srgb(24, 36, 72), rim * rim);
    }
    // The atmosphere, lit from behind: a thin bright line at the limb and a soft glow above it,
    // a little warmer toward the left, where the sun is about to rise.
    let line = (-(d / 0.006).powi(2)).exp();
    // Above the limb the glow fades over `reach`; below it, over two and a half times that.
    let glow = if d >= 0.0 {
        (-(d / reach)).exp()
    } else {
        (d / (reach * 2.5)).exp() * 0.6
    };
    let sun = (-((u - 0.18).powi(2) / 0.03)).exp();
    let lit = mix(air, warm, sun * 0.35);
    add(c, lit, glow * 0.24 + line * (0.45 + sun * 0.16))
}

fn streaks(u: f32, v: f32, aspect: f32, x: u32, y: u32) -> [f32; 3] {
    let space = srgb(4, 6, 16);
    let blue = srgb(110, 150, 255);
    let white = [1.0, 1.0, 1.0];
    let red = srgb(255, 120, 150);
    // The point ahead: up and to the right, so the streaks run down the sidebar.
    let (px, py) = (0.78, aspect * 0.16);
    let (dx, dy) = (u - px, v - py);
    let dist = (dx * dx + dy * dy).sqrt();
    let angle = dy.atan2(dx);
    let bins = 520.0;
    let a = (angle / std::f32::consts::TAU + 0.5) * bins;
    let bin = a.floor() as i32;
    let across = (a - a.floor() - 0.5).abs() * 2.0;
    // Each streak starts somewhere along its ray and runs outward, brightening, then fades.
    let start = 0.05 + hash(bin, 0, 41) * 0.9;
    let length = 0.15 + hash(bin, 1, 43) * 0.8;
    let lit = hash(bin, 2, 47);
    let along = (dist - start) / length;
    let on = if lit > 0.55 && (0.0..1.0).contains(&along) {
        along.powf(0.8) * (1.0 - along).powf(0.3) * (1.0 - across).powf(3.0)
    } else {
        0.0
    };
    // Blue near the point (ahead), red-shifted toward the edges (behind).
    let shift = smooth(0.2, 1.4, dist);
    let colour = mix(mix(white, blue, 0.6), red, shift * 0.5);
    let mut c = space;
    // The glow of what's ahead.
    c = add(c, mix(blue, white, 0.3), (-dist / 0.08).exp() * 0.5);
    c = add(c, colour, on * (0.4 + lit * 0.8));
    add(c, white, stars(x, y, 0.004) * 0.6)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audit::contrast::ratio;
    use rune::Color;

    /// Pixel `i` as drawn: its colour over the panel by its alpha.
    fn pixel(rgba: &[u8], i: usize, panel: Color) -> Color {
        let c = |k: usize| decode(f32::from(rgba[i * 4 + k]) / 255.0);
        let top = Color {
            r: c(0),
            g: c(1),
            b: c(2),
            a: f32::from(rgba[i * 4 + 3]) / 255.0,
        };
        crate::theme::over(top, panel)
    }

    /// Text in `ink`, `ink2` and `ink3` reads at 4.5:1 or better on every pixel of every backdrop
    /// under every frost in both themes, as drawn (after the grain, over the panel); over a
    /// photograph, through the row wash every sidebar row lays under itself.
    #[test]
    fn text_reads_on_every_pixel_of_every_backdrop() {
        let mut failures = Vec::new();
        for dark in [true, false] {
            let th = Theme::new(dark).on_glass();
            for (b, frost) in Backdrop::ALL.into_iter().flat_map(|b| Frost::ALL.map(|f| (b, f))) {
                let (w, h) = (304, 512);
                let rgba = render(b, frost, &Theme::new(dark), w, h);
                let mut worst = f32::INFINITY;
                let wash = row_wash(b, &Theme::new(dark));
                for i in 0..(w * h) as usize {
                    // Over a photograph the rows read through their wash; elsewhere, bare.
                    let drawn = pixel(&rgba, i, Theme::new(dark).panel);
                    let ground = match wash {
                        Some(wash) => crate::theme::over(wash, drawn),
                        None => drawn,
                    };
                    for ink in [th.ink, th.ink2, th.ink3] {
                        worst = worst.min(ratio(ink, ground));
                    }
                }
                if worst < 4.5 {
                    failures.push(format!(
                        "{b:?} ({}): {worst:.2}",
                        if dark { "dark" } else { "light" }
                    ));
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn a_backdrop_is_cached_per_theme_and_height_step() {
        let th = Theme::new(true);
        let a = pixels(Backdrop::Nebula, Frost::Soft, &th, 304.0, 900.0);
        let b = pixels(Backdrop::Nebula, Frost::Soft, &th, 304.0, 1000.0);
        assert_eq!(a.signature(), b.signature(), "900 and 1000 share a 1024 step");
        assert_eq!(a.size(), (304, 1024));

        // A photo hangs from the top. Resizing vertically never reprints it.
        let photo = |h| pixels(DARK_DEFAULT, FROST, &th, super::super::size::SIDEBAR, h);
        assert_eq!(photo(680.).signature(), photo(960.).signature());
    }
}
