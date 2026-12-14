//! The terminal's tokens: its type and cell, its ground, cursor and selection, the 16 ANSI
//! colours for each appearance, and how a program's own colours (the 256-colour palette and
//! truecolor) become colours. The ANSI hues sit at the lightness and chroma of the status
//! colours, with red and green taken from `fail` and `ok`, so a terminal's output belongs on
//! the same ground as everything else. Amber stays `signal`'s: the terminal's yellow leans
//! toward green-yellow.

use rune::{Color, TextStyle, oklch};

use super::{Theme, mix};

/// Terminal text: JetBrains Mono at the code size, on a line just tall enough for box drawing to
/// join up.
pub const TEXT: TextStyle = TextStyle::new(12.0, 400.0).mono().lh(17.0);
/// Bold terminal text.
pub const TEXT_BOLD: TextStyle = TextStyle::new(12.0, 600.0).mono().lh(17.0);
/// JetBrains Mono's advance, in ems: every glyph is 600 units of 1000 wide.
pub const ADVANCE: f32 = 0.6;
/// What the rendered lint knows terminal output by: its colours are the program's, so they are
/// checked against no role.
pub const TRACE: &str = "terminal";

/// Terminal text in a cell's style, at the theme's text scale.
pub fn style(th: &Theme, bold: bool, italic: bool) -> TextStyle {
    let style = th.text(if bold { TEXT_BOLD } else { TEXT });
    TextStyle { italic, ..style }
}

/// One cell's width and height, in points, at the theme's text scale.
pub fn cell(th: &Theme) -> (f32, f32) {
    let style = th.text(TEXT);
    (style.size * ADVANCE, style.line_height)
}

/// The colours a terminal draws with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub ground: Color,
    pub fg: Color,
    pub cursor: Color,
    /// Text under a block cursor.
    pub on_cursor: Color,
    /// Drawn over the selected cells.
    pub selection: Color,
    /// Colours 0 to 15: black, red, green, yellow, blue, magenta, cyan, white, then bright.
    pub ansi: [Color; 16],
}

pub fn palette(th: &Theme) -> Palette {
    let ansi = if th.dark {
        [
            oklch(0.32, 0.0, 0.0),
            th.fail,
            th.ok,
            oklch(0.84, 0.13, 105.0),
            oklch(0.72, 0.11, 252.0),
            oklch(0.73, 0.13, 330.0),
            oklch(0.80, 0.09, 200.0),
            oklch(0.84, 0.0, 0.0),
            oklch(0.52, 0.0, 0.0),
            oklch(0.76, 0.15, 25.0),
            oklch(0.86, 0.12, 152.0),
            oklch(0.91, 0.12, 105.0),
            oklch(0.80, 0.10, 252.0),
            oklch(0.81, 0.11, 330.0),
            oklch(0.88, 0.08, 200.0),
            oklch(0.97, 0.0, 0.0),
        ]
    } else {
        [
            oklch(0.24, 0.0, 0.0),
            th.fail,
            th.ok,
            oklch(0.56, 0.12, 105.0),
            oklch(0.50, 0.14, 255.0),
            oklch(0.52, 0.16, 330.0),
            oklch(0.54, 0.10, 205.0),
            oklch(0.72, 0.0, 0.0),
            oklch(0.46, 0.0, 0.0),
            oklch(0.60, 0.17, 25.0),
            oklch(0.58, 0.13, 152.0),
            oklch(0.64, 0.12, 105.0),
            oklch(0.58, 0.13, 255.0),
            oklch(0.60, 0.15, 330.0),
            oklch(0.62, 0.10, 205.0),
            oklch(0.86, 0.0, 0.0),
        ]
    };
    Palette {
        ground: th.well,
        fg: th.ink,
        cursor: th.ink,
        on_cursor: th.well,
        selection: th.live.alpha(0.30),
        ansi,
    }
}

/// A colour a program chose as 8-bit sRGB (truecolor).
pub fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color {
        r: DECODE[r as usize],
        g: DECODE[g as usize],
        b: DECODE[b as usize],
        a: 1.0,
    }
}

/// Colour `index` of the 256-colour palette: the 16 ANSI colours, the 6×6×6 cube, then 24 greys.
pub fn indexed(palette: &Palette, index: u8) -> Color {
    match index {
        0..=15 => palette.ansi[index as usize],
        16..=231 => {
            let i = index - 16;
            let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            rgb(level(i / 36), level(i / 6 % 6), level(i % 6))
        }
        232..=255 => {
            let v = 8 + (index - 232) * 10;
            rgb(v, v, v)
        }
    }
}

/// Faint text (SGR 2): the colour, halfway to the ground.
pub fn dim(palette: &Palette, color: Color) -> Color {
    mix(color, palette.ground, 0.45)
}

/// 8-bit sRGB to linear, as `Color` keeps it.
static DECODE: [f32; 256] = {
    let mut table = [0.0f32; 256];
    let mut i = 0;
    while i < 256 {
        table[i] = decode(i as f32 / 255.0);
        i += 1;
    }
    table
};

const fn decode(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        // ((c + 0.055) / 1.055) ^ 2.4, by exp and ln in a const context.
        pow(((c + 0.055) / 1.055) as f64, 2.4) as f32
    }
}

const fn pow(x: f64, y: f64) -> f64 {
    exp(y * ln(x))
}

const fn ln(x: f64) -> f64 {
    // x is in (0, 1]: ln(x) = 2 atanh((x - 1) / (x + 1)), a fast-converging series.
    let z = (x - 1.0) / (x + 1.0);
    let z2 = z * z;
    let mut term = z;
    let mut sum = 0.0;
    let mut k = 1.0;
    let mut n = 0;
    while n < 60 {
        sum += term / k;
        term *= z2;
        k += 2.0;
        n += 1;
    }
    2.0 * sum
}

const fn exp(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let mut n = 1;
    while n < 60 {
        term *= x / n as f64;
        sum += term;
        n += 1;
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_colours_match_the_srgb_curve() {
        for v in [0u8, 1, 10, 64, 128, 200, 255] {
            let want = rune::theme::srgb_decode(v as f32 / 255.0);
            let got = rgb(v, v, v).r;
            assert!((want - got).abs() < 1e-4, "{v}: {want} vs {got}");
        }
    }

    #[test]
    fn the_256_palette_has_its_cube_and_greys() {
        let p = palette(&Theme::new(true));
        assert_eq!(indexed(&p, 1), p.ansi[1]);
        assert_eq!(indexed(&p, 16), rgb(0, 0, 0));
        assert_eq!(indexed(&p, 231), rgb(255, 255, 255));
        assert_eq!(indexed(&p, 196), rgb(255, 0, 0));
        assert_eq!(indexed(&p, 232), rgb(8, 8, 8));
        assert_eq!(indexed(&p, 255), rgb(238, 238, 238));
    }

    #[test]
    fn cells_follow_the_text_scale() {
        let (w, h) = cell(&Theme::new(true));
        assert!((w - 7.2).abs() < 1e-4 && (h - 17.0).abs() < 1e-4);
        let (w, h) = cell(&Theme::new(true).text_scale(2.0));
        assert!((w - 14.4).abs() < 1e-4 && (h - 34.0).abs() < 1e-4);
    }
}
