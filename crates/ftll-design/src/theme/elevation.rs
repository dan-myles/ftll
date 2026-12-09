//! Elevation: flat. Cards, panes and bars have no shadow; hairlines separate them. Only floats
//! lift: a tight contact shadow and one wide ambient one, neutral, drawn as analytic Gaussians in
//! the quad pass.

use rune::{El, Shadow};

use super::Theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lift {
    /// Cards: flat, no shadow. Hairlines separate them.
    One,
    /// Panes and bars: flat.
    Two,
    /// Floats (palette, menus, dialogs, toasts), and a board card while it is dragged.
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

const ONE: &[Layer] = &[];
const TWO: &[Layer] = &[];
const THREE: &[Layer] = &[
    layer(1.0, 2.0, 0.0, 0.40, 0.06),
    layer(16.0, 48.0, -8.0, 0.55, 0.14),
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

/// A hairline ring in `line`, for kit surfaces that take their edge as a shadow layer rather
/// than a border.
pub fn rim(th: &Theme) -> Shadow {
    Shadow {
        spread: 1.0,
        color: th.line,
        ..Shadow::default()
    }
}
