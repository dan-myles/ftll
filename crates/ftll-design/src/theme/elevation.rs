//! Elevation: neutral, soft, layered shadows. A tight contact shadow and one or two wide ambient
//! ones, drawn as analytic Gaussians in the quad pass (no offscreen target, no blur pass).

use rune::{El, Shadow};

use super::Theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lift {
    /// `Card`.
    One,
    /// `Pane`, `Bar`.
    Two,
    /// `Float`, and a board card while it is dragged.
    Three,
}

struct Layer {
    y: f32,
    /// The CSS blur radius, twice the Gaussian sigma, as Rune takes it.
    blur: f32,
    spread: f32,
    alpha_dark: f32,
    alpha_light: f32,
}

const fn layer(y: f32, blur: f32, spread: f32, alpha_dark: f32, alpha_light: f32) -> Layer {
    Layer {
        y,
        blur,
        spread,
        alpha_dark,
        alpha_light,
    }
}

const ONE: &[Layer] = &[
    layer(1.0, 1.0, 0.0, 0.26, 0.05),
    layer(8.0, 20.0, -6.0, 0.30, 0.08),
];
const TWO: &[Layer] = &[
    layer(1.0, 2.0, 0.0, 0.30, 0.05),
    layer(16.0, 40.0, -8.0, 0.42, 0.10),
];
const THREE: &[Layer] = &[
    layer(2.0, 4.0, 0.0, 0.36, 0.06),
    layer(24.0, 56.0, -10.0, 0.50, 0.16),
    layer(48.0, 120.0, -20.0, 0.50, 0.14),
];

pub fn shadows(th: &Theme, lift: Lift) -> Vec<Shadow> {
    let layers = match lift {
        Lift::One => ONE,
        Lift::Two => TWO,
        Lift::Three => THREE,
    };
    layers
        .iter()
        .map(|l| Shadow {
            y: l.y,
            blur: l.blur,
            spread: l.spread,
            color: th
                .shadow
                .alpha(if th.dark { l.alpha_dark } else { l.alpha_light }),
            ..Shadow::default()
        })
        .collect()
}

pub fn lift(th: &Theme, e: El, lift: Lift) -> El {
    shadows(th, lift).into_iter().fold(e, El::box_shadow)
}

/// A half-point ring in the lower rim colour, for kit surfaces that take their edge as a shadow
/// layer rather than a border.
pub fn rim(th: &Theme) -> Shadow {
    Shadow {
        spread: 0.5,
        color: th.edge_lo,
        ..Shadow::default()
    }
}
