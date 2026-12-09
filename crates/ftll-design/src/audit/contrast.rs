//! WCAG 2.1 contrast of the text roles on every material, composited in sRGB as the renderer
//! blends, over the grounds a material can sit on.

use rune::Color;

use crate::theme::glass::Material;
use rune::theme::{srgb_decode as decode, srgb_encode as encode};

use crate::theme::{Theme, mix, over};

/// What a surface sits over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ground {
    /// The plain window ground.
    Base,
    /// The field at its lit corner, under the full strength of its light.
    LitCorner,
    /// A block of `ink` text at 40% coverage, as a blurring surface sees a transcript beneath it.
    InkText,
    /// The same text under the scrim: what the palette and dialogs blur.
    ScrimText,
}

impl Ground {
    pub const ALL: [Ground; 4] = [
        Ground::Base,
        Ground::LitCorner,
        Ground::InkText,
        Ground::ScrimText,
    ];

    pub fn is_text(self) -> bool {
        matches!(self, Ground::InkText | Ground::ScrimText)
    }

    pub fn color(self, th: &Theme) -> Color {
        match self {
            Ground::Base => th.base,
            Ground::LitCorner => over(th.light, th.base),
            Ground::InkText => mix(th.base, th.ink, 0.4),
            Ground::ScrimText => over(th.scrim, mix(th.base, th.ink, 0.4)),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Measure {
    pub material: Material,
    pub ground: Ground,
    pub role: &'static str,
    pub ratio: f32,
    pub floor: f32,
}

impl Measure {
    pub fn passes(&self) -> bool {
        self.ratio + 0.05 >= self.floor
    }
}

/// DESIGN.md section 8.3's floors over the field.
pub const FIELD_INK: f32 = 12.0;
pub const FIELD_INK2: f32 = 6.5;
pub const FIELD_INK3: f32 = 4.2;
/// WCAG 2.1's floors, over text under glass: the lightest thing FTLL draws beneath a bar is its
/// own text, never a white field.
pub const WCAG_TEXT: f32 = 4.5;
pub const WCAG_MARK: f32 = 3.0;

fn floor(role: &str, ground: Ground) -> f32 {
    match (ground.is_text(), role) {
        (true, "ink" | "ink2") => WCAG_TEXT,
        (true, _) => WCAG_MARK,
        (false, "ink") => FIELD_INK,
        (false, "ink2") => FIELD_INK2,
        (false, "ink3") => FIELD_INK3,
        _ => WCAG_MARK,
    }
}

/// Whether `m` can sit over `ground`: an opaque card has one ground, and only blurring surfaces see
/// text beneath them (bars over the transcript, the palette and dialogs over it through the scrim).
pub fn sits_over(m: Material, ground: Ground) -> bool {
    match ground {
        Ground::Base => true,
        Ground::LitCorner => m != Material::Card,
        Ground::InkText => m == Material::Bar,
        Ground::ScrimText => m == Material::Float,
    }
}

/// The surface colour a material shows over `ground`, its blur being a no-op on a flat ground.
pub fn surface(th: &Theme, m: Material, ground: Ground) -> Color {
    let g = ground.color(th);
    match m {
        Material::Card => th.card,
        Material::Pane => over(th.pane, g),
        Material::Bar => over(th.bar, g),
        Material::Float => over(th.float, g),
    }
}

/// Every text role and mark colour on every material and ground that material can sit over.
pub fn table(th: &Theme) -> Vec<Measure> {
    let roles = [
        ("ink", th.ink),
        ("ink2", th.ink2),
        ("ink3", th.ink3),
        ("signal_mark", th.signal_mark),
        ("live", th.live),
        ("fail", th.fail),
    ];
    let mut out = Vec::new();
    for m in [Material::Pane, Material::Card, Material::Bar, Material::Float] {
        for ground in Ground::ALL {
            if !sits_over(m, ground) {
                continue;
            }
            let bg = surface(th, m, ground);
            for (role, c) in roles {
                out.push(Measure {
                    material: m,
                    ground,
                    role,
                    ratio: ratio(over(c, bg), bg),
                    floor: floor(role, ground),
                });
            }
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
