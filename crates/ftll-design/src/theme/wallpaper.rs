//! Glass: the floating sidebar on the OS's own behind-window material, and a wallpaper fixture
//! for snapshots, which can't capture that material.
//!
//! In the app, [`glass_panel`] asks macOS for its vibrancy (`NSVisualEffectView`, through Rune's
//! `system_material`) and lays a translucent tint, a specular edge, a hairline and a soft lift
//! over it. The OS compositor blurs what is behind the window, so it costs the app nothing a
//! frame and the window still draws nothing at rest.
//!
//! Headless renders draw [`wallpaper`] behind the window instead and blur it with Rune's own
//! backdrop blur at the same tint ([`Emulated`]). Images made that way are emulations, and say
//! so where they are shown.

use rune::{Color, El, Shape, SystemMaterial, canvas_with};

use super::elevation::{self, Lift};
use super::{Theme, oklcha, radius};

/// Which glass the floating sidebar is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Glass {
    /// Opaque: the `panel` colour, no material.
    #[default]
    Solid,
    /// Frosted: a light, milky tint over the blur.
    Frosted,
    /// Smoked: a dark tint over the blur.
    Smoked,
    /// Clear: a thin tint over a heavy blur (Liquid Glass on macOS 26).
    Clear,
}

impl Glass {
    /// The tint laid over the blur, in `th`.
    pub fn tint(self, th: &Theme) -> Color {
        match (self, th.dark) {
            (Glass::Solid, _) => th.panel,
            (Glass::Frosted, true) => oklcha(0.235, 0.0, 0.0, 0.95),
            (Glass::Frosted, false) => oklcha(0.975, 0.003, 85.0, 0.90),
            (Glass::Smoked, true) => oklcha(0.16, 0.0, 0.0, 0.84),
            (Glass::Smoked, false) => oklcha(0.93, 0.004, 85.0, 0.88),
            (Glass::Clear, true) => oklcha(0.18, 0.0, 0.0, 0.84),
            (Glass::Clear, false) => oklcha(0.99, 0.002, 85.0, 0.82),
        }
    }

    /// The blur an emulation draws, as Gaussian sigma in points: the OS's sidebar material
    /// blurs at about this strength.
    pub fn sigma(self) -> f32 {
        match self {
            Glass::Solid => 0.0,
            Glass::Frosted | Glass::Smoked => 30.0,
            Glass::Clear => 48.0,
        }
    }

    fn material(self) -> SystemMaterial {
        match self {
            Glass::Clear => SystemMaterial::Glass,
            _ => SystemMaterial::Sidebar,
        }
    }
}

/// A wallpaper behind the window, for snapshots of glass.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Wallpaper {
    /// Bright and colourful: the hardest case for text on glass.
    Colourful,
    /// Dark, with dim colour.
    Dark,
}

impl Wallpaper {
    /// Its colours, lightest and darkest first, for contrast checks.
    pub fn colours(self) -> [Color; 5] {
        match self {
            Wallpaper::Colourful => [
                oklcha(0.92, 0.10, 95.0, 1.0),
                oklcha(0.75, 0.16, 50.0, 1.0),
                oklcha(0.62, 0.22, 340.0, 1.0),
                oklcha(0.55, 0.18, 260.0, 1.0),
                oklcha(0.70, 0.13, 200.0, 1.0),
            ],
            Wallpaper::Dark => [
                oklcha(0.42, 0.10, 280.0, 1.0),
                oklcha(0.30, 0.08, 240.0, 1.0),
                oklcha(0.22, 0.06, 300.0, 1.0),
                oklcha(0.15, 0.03, 260.0, 1.0),
                oklcha(0.35, 0.09, 200.0, 1.0),
            ],
        }
    }
}

/// The wallpaper fixture, filling its box: a sweep of colour with large soft fields, as a
/// desktop picture would be.
pub fn wallpaper(w: Wallpaper) -> El {
    use rune::shape::Gradient;
    let c = w.colours();
    canvas_with(move |[width, height], _| {
        let rect = format!("M0 0 H{width} V{height} H0 Z");
        let mut s = Shape::new().fill_svg_gradient(
            &rect,
            Gradient::linear(
                [0.0, 0.0],
                [width, height],
                [(0.0, c[3]), (0.55, c[2]), (1.0, c[1])],
            ),
        );
        for (n, (x, y, r)) in [
            (0.18, 0.22, 0.42),
            (0.78, 0.30, 0.36),
            (0.35, 0.85, 0.40),
            (0.88, 0.88, 0.30),
        ]
        .into_iter()
        .enumerate()
        {
            let (cx, cy, rad) = (x * width, y * height, r * width.max(height));
            let colour = c[[0, 4, 1, 0][n]];
            let circle = format!(
                "M{} {} A{rad} {rad} 0 1 0 {} {} A{rad} {rad} 0 1 0 {} {} Z",
                cx - rad,
                cy,
                cx + rad,
                cy,
                cx - rad,
                cy
            );
            s = s.fill_svg_gradient(
                &circle,
                Gradient::radial([cx, cy], rad, [(0.0, colour), (1.0, colour.alpha(0.0))]),
            );
        }
        s
    })
    .key("wallpaper")
    .w_full()
    .h_full()
}

/// The trace name of an emulated behind-window blur: the render lint lets it persist, since in the
/// app the OS draws it.
pub const EMULATED: &str = "emulated-vibrancy";

/// How a glass panel is drawn: by the OS, or emulated over the wallpaper fixture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Emulated {
    No,
    Over(Wallpaper),
}

/// `e` (the region a glass panel floats in) as the OS's behind-window material, or its emulation
/// over the wallpaper fixture, under the glass's tint: the gutter around the panel is frosted
/// too, never raw desktop. The panel inside rises from it with its rim and lift.
pub fn glass_place(th: &Theme, glass: Glass, emulated: Emulated, e: El) -> El {
    // The gutter is the same frost as the panel, so no raw desktop shows around it.
    let e = if glass == Glass::Solid {
        e
    } else {
        e.fill(glass.tint(th))
    };
    match (glass, emulated) {
        (Glass::Solid, _) => e,
        (_, Emulated::No) => e.system_material(glass.material()),
        (_, Emulated::Over(_)) => e.backdrop_blur(glass.sigma()).trace_name(EMULATED),
    }
}

/// `e` as a floating glass panel at `r` radius, inside a [`glass_place`]: the tint, a rim lit at
/// the top (the specular edge, following the corners) that fades to a low hairline at the
/// bottom, and a soft lift.
pub fn glass_panel(th: &Theme, glass: Glass, e: El, r: f32) -> El {
    let (spec, edge) = if th.dark {
        (Color::WHITE.alpha(0.16), Color::WHITE.alpha(0.05))
    } else {
        (Color::WHITE.alpha(0.95), th.ink.alpha(0.08))
    };
    let e = e
        .radius(r)
        .clip_rounded(r)
        .fill(glass.tint(th))
        .border_gradient(1.0, spec, edge);
    elevation::lift(th, e, Lift::Glass)
}

/// The radius a floating panel takes.
pub const PANEL_RADIUS: f32 = radius::FLOAT;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audit::contrast::ratio;
    use crate::theme::over;

    /// Text on every glass reads at 4.5:1 or better over the brightest and the darkest colours of
    /// both wallpapers, as the blur would show them (a blur only averages colours, so the
    /// extremes bound it).
    #[test]
    fn text_on_glass_reads_over_any_wallpaper() {
        let mut failures = Vec::new();
        for dark in [true, false] {
            let th = Theme::new(dark).on_glass();
            for glass in [Glass::Frosted, Glass::Smoked, Glass::Clear] {
                for wall in [Wallpaper::Colourful, Wallpaper::Dark] {
                    for under in wall.colours() {
                        let ground = over(glass.tint(&th), under);
                        for (name, ink, floor) in [
                            ("ink", th.ink, 4.5),
                            ("ink2", th.ink2, 4.5),
                            ("ink3", th.ink3, 4.5),
                        ] {
                            let r = ratio(ink, ground);
                            if r < floor {
                                failures.push(format!("{name} on {glass:?} over {wall:?} ({dark}): {r:.2}"));
                            }
                        }
                    }
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }
}
