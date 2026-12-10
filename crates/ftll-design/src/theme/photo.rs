//! A photograph as the sidebar's backdrop, printed the way Monocode prints its chat backgrounds
//! (github.com/hardbeat920/monocode, MIT; the algorithm is theirs, ported here natively; see
//! `assets/ATTRIBUTION.md`).
//!
//! The picture is rebuilt in 2 by 2 blocks through a 4 by 4 Bayer matrix: each block is either
//! its source colour pushed to full brightness or the floor (near-black on the dark ground; on
//! paper, the colour at 60%), so a vivid picture becomes a glowing pixel print of itself. Then
//! Monocode's Haze: the picture under an overlay of the ground colour and masked out by 90% of
//! its height, baked into the alpha so the ground shows through.

/// A photograph at block resolution: one pixel per 2 by 2 block, sRGB.
pub struct Photo {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>,
}

/// Decodes an embedded PNG to block-resolution RGB, or an empty picture if it can't.
pub fn decode(bytes: &[u8]) -> Photo {
    let empty = Photo {
        w: 0,
        h: 0,
        rgb: Vec::new(),
    };
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let Ok(mut reader) = decoder.read_info() else {
        return empty;
    };
    let Some(size) = reader.output_buffer_size() else {
        return empty;
    };
    let mut buf = vec![0; size];
    let Ok(info) = reader.next_frame(&mut buf) else {
        return empty;
    };
    let (w, h) = (info.width as usize, info.height as usize);
    let channels = info.color_type.samples();
    let mut rgb = Vec::with_capacity(w * h * 3);
    for px in buf[..info.buffer_size()].chunks(channels) {
        match channels {
            1 | 2 => rgb.extend_from_slice(&[px[0], px[0], px[0]]),
            _ => rgb.extend_from_slice(&px[..3]),
        }
    }
    Photo { w, h, rgb }
}

const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
/// How much of the picture shows, top to bottom: Monocode's Haze mask.
const MASK: ([f32; 8], [f32; 8]) = (
    [1.0, 1.0, 0.94, 0.72, 0.42, 0.16, 0.04, 0.0],
    [0.0, 0.19, 0.3, 0.42, 0.54, 0.66, 0.78, 0.9],
);
/// How much of the ground lies over it, top to bottom: Monocode's Haze overlay, about 30% lighter
/// (their stops are 0.26, 0.55 and 0.78), so the picture carries further down a sidebar than
/// down their chat before the mask takes it.
const OVERLAY: ([f32; 4], [f32; 4]) = ([0.0, 0.18, 0.38, 0.55], [0.16, 0.38, 0.55, 0.75]);
/// How much of the picture shows at `t` (0 at the top, 1 at the foot): the Haze's mask under
/// its overlay.
fn fade(t: f32) -> f32 {
    (1.0 - at(OVERLAY, t)) * at(MASK, t)
}

fn at<const N: usize>((values, stops): ([f32; N], [f32; N]), t: f32) -> f32 {
    if t <= stops[0] {
        return values[0];
    }
    for i in 1..N {
        if t <= stops[i] {
            let span = (t - stops[i - 1]) / (stops[i] - stops[i - 1]);
            return values[i - 1] + (values[i] - values[i - 1]) * span;
        }
    }
    values[N - 1]
}

/// Every dot [`print`] can lay for `p` at any size, as straight-alpha sRGB RGBA: each pixel lit
/// and unlit wherever some cell of the Bayer matrix would leave it so, at its row's fade. The
/// row wash is solved against the hardest of these.
pub fn dots(p: &Photo, dark: bool) -> Vec<[u8; 4]> {
    let mut out = Vec::with_capacity(p.w * p.h * 2);
    for sy in 0..p.h {
        let t = (sy as f32 + 0.5) / p.h as f32;
        let a = (fade(t) * 255.0).round() as u8;
        for sx in 0..p.w {
            let i = (sy * p.w + sx) * 3;
            let rgb = [p.rgb[i], p.rgb[i + 1], p.rgb[i + 2]].map(f32::from);
            let peak = rgb[0].max(rgb[1]).max(rgb[2]);
            let floor = if dark { 0.08 } else { 0.6 };
            let lit = peak / 255.0 > 0.5 / 16.0;
            let unlit = peak / 255.0 <= 15.5 / 16.0;
            for gain in [lit.then(|| 255.0 / peak.max(1.0)), unlit.then_some(floor)]
                .into_iter()
                .flatten()
            {
                let c = rgb.map(|v| (v * gain).round().min(255.0) as u8);
                out.push([c[0], c[1], c[2], a]);
            }
        }
    }
    out
}

/// `p` printed at 2 texture pixels per block, `w` by `h` texture pixels (the picture covers the
/// width, its top at the top), as straight-alpha sRGB RGBA: the Haze fade in the alpha. `dark`
/// picks the floor.
pub fn print(p: &Photo, dark: bool, w: usize, h: usize) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 4];
    if p.w == 0 || p.h == 0 {
        return out;
    }
    // Blocks across the texture, and how the picture's blocks map onto them (cover the width).
    let (bw, bh) = (w.div_ceil(2), h.div_ceil(2));
    let scale = p.w as f32 / bw as f32;
    let drawn = (p.h as f32 / scale).min(bh as f32);
    for by in 0..bh {
        let t = (by as f32 + 0.5) / drawn;
        if t >= 1.0 {
            break;
        }
        let alpha = fade(t);
        for bx in 0..bw {
            let sx = ((bx as f32 + 0.5) * scale).min((p.w - 1) as f32) as usize;
            let sy = ((by as f32 + 0.5) * scale).min((p.h - 1) as f32) as usize;
            let i = (sy * p.w + sx) * 3;
            let (r, g, b) = (
                f32::from(p.rgb[i]),
                f32::from(p.rgb[i + 1]),
                f32::from(p.rgb[i + 2]),
            );
            let peak = r.max(g).max(b);
            let threshold = (f32::from(BAYER[by % 4][bx % 4]) + 0.5) / 16.0;
            let gain = if peak / 255.0 > threshold {
                255.0 / peak.max(1.0)
            } else if dark {
                0.08
            } else {
                0.6
            };
            let c = [r, g, b].map(|v| (v * gain).round().min(255.0) as u8);
            let a = (alpha * 255.0).round() as u8;
            for dy in 0..2 {
                for dx in 0..2 {
                    let (x, y) = (bx * 2 + dx, by * 2 + dy);
                    if x < w && y < h {
                        let o = (y * w + x) * 4;
                        out[o..o + 4].copy_from_slice(&[c[0], c[1], c[2], a]);
                    }
                }
            }
        }
    }
    out
}
