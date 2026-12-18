//! WCAG 2.1 contrast of the text roles on every ground, composited in sRGB as the renderer
//! blends.

use rune::Color;

use rune::theme::{srgb_decode as decode, srgb_encode as encode};

/// WCAG contrast ratio of two opaque colours.
pub fn ratio(a: Color, b: Color) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Relative luminance, from the colour's 8-bit sRGB channels as WCAG defines it. Colours hold
/// linear sRGB, so each channel is encoded and quantised first.
pub fn luminance(c: Color) -> f32 {
    let lin = |v: f32| decode((encode(v) * 255.0).round() / 255.0);
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}
