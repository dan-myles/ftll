//! WCAG 2.1 contrast of the text roles on every ground, composited in sRGB as the renderer
//! blends.

use rune::Color;

use rune::theme::{srgb_decode as decode, srgb_encode as encode};

use crate::theme::{Theme, mix, over};

/// What text sits on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum On {
    /// The window ground: sidebar, bars, prose.
    Base,
    /// Cards, tables, the composer, the approval.
    Raised,
    /// Code, commands, fields.
    Well,
    /// The palette and menus, over the ground.
    Float,
    /// The palette over a transcript: what its blur sees is the ground with text in it.
    FloatOverText,
}

impl On {
    pub const ALL: [On; 5] = [On::Base, On::Raised, On::Well, On::Float, On::FloatOverText];

    /// The colour text actually sits on. A float blurs what is beneath: a block of `ink` text at
    /// 40% coverage under the scrim, at its worst.
    pub fn color(self, th: &Theme) -> Color {
        match self {
            On::Base => th.base,
            On::Raised => th.raised,
            On::Well => th.well,
            On::Float => over(th.float, over(th.scrim, th.base)),
            On::FloatOverText => over(th.float, over(th.scrim, mix(th.base, th.ink, 0.4))),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Measure {
    pub on: On,
    pub role: &'static str,
    pub ratio: f32,
    pub floor: f32,
}

impl Measure {
    pub fn passes(&self) -> bool {
        self.ratio + 0.05 >= self.floor
    }
}

/// The floors on opaque grounds.
pub const INK: f32 = 12.0;
pub const INK2: f32 = 6.5;
pub const INK3: f32 = 4.5;
/// WCAG 2.1's floors, over text under glass, and for marks.
pub const WCAG_TEXT: f32 = 4.5;
pub const WCAG_MARK: f32 = 3.0;

fn floor(role: &str, on: On) -> f32 {
    match (on, role) {
        (On::FloatOverText, "ink" | "ink2" | "ink3") => WCAG_TEXT,
        (_, "ink") => INK,
        (_, "ink2") => INK2,
        (_, "ink3") => INK3,
        // Amber is text as well as a mark: `WAITING ON YOU`.
        (On::FloatOverText, "signal") => WCAG_MARK,
        (_, "signal") => WCAG_TEXT,
        _ => WCAG_MARK,
    }
}

/// Every text role and mark colour on every ground.
pub fn table(th: &Theme) -> Vec<Measure> {
    let roles = [
        ("ink", th.ink),
        ("ink2", th.ink2),
        ("ink3", th.ink3),
        ("signal", th.signal),
        ("live", th.live),
        ("fail", th.fail),
    ];
    let mut out = Vec::new();
    for on in On::ALL {
        let bg = on.color(th);
        for (role, c) in roles {
            out.push(Measure {
                on,
                role,
                ratio: ratio(over(c, bg), bg),
                floor: floor(role, on),
            });
        }
    }
    out
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn black_on_white_is_twenty_one() {
        let (white, black) = (
            Color {
                r: 1.0,
                g: 1.0,
                b: 1.0,
                a: 1.0,
            },
            Color {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 1.0,
            },
        );
        assert!((ratio(white, black) - 21.0).abs() < 0.01);
        assert!((ratio(black, black) - 1.0).abs() < 0.01);
    }
}
