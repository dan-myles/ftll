//! Motion: every state change is a spring, small. Only transform, opacity, fill colour and shadow
//! animate; width and height only for panes and disclosures. Nothing animates on frame 1, and a
//! window with nothing running draws no frames.
//!
//! Under reduced motion Rune swaps travel for a fade by itself; [`breath`] returns `None` and
//! [`reveal`] returns 0, so nothing loops and words appear without fading.

use rune::{El, LoopSpec, Spring, Transition};

use super::Theme;

/// Hover and press washes.
pub const HAND: Spring = Spring::new(0.12, 0.0);
/// Release after a press: the one small overshoot under the hand.
pub const PRESS: Spring = Spring::new(0.22, 0.18);
/// Selection, tab thumb, toggles, chips.
pub const SNAP: Spring = Spring::new(0.26, 0.0);
/// Disclosure, cards arriving and resolving, progress.
pub const SETTLE: Spring = Spring::new(0.34, 0.0);
/// Panes opening, layout making room, onboarding cards.
pub const GLIDE: Spring = Spring::new(0.42, 0.0);
/// Palette, menus, dialogs arriving.
pub const FLOAT_IN: Spring = Spring::new(0.32, 0.14);
/// Palette, menus, dialogs leaving: opacity only.
pub const FLOAT_OUT: Spring = Spring::new(0.20, 0.0);

/// The breath on a running thread's primary mark.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Breath {
    /// Seconds per cycle.
    pub period: f64,
    /// The halo's opacity at its faintest and its fullest.
    pub low: f32,
    pub high: f32,
    /// Samples a second: the window draws at most this often while only marks breathe.
    pub fps: f32,
}

pub const BREATH: Breath = Breath {
    period: 2.4,
    low: 0.25,
    high: 1.0,
    fps: 24.0,
};

/// Streaming words fade in over this long. Flushed at most every [`STREAM_FLUSH`].
pub const REVEAL: f64 = 0.12;
pub const STREAM_FLUSH: f64 = 0.033;

/// Press scale for buttons and rows.
pub const PRESS_SCALE: f32 = 0.97;
/// Press scale for the round send button.
pub const SEND_PRESS_SCALE: f32 = 0.94;
/// Hover lift for machine tiles, which open.
pub const TILE_HOVER_SCALE: f32 = 1.006;
/// Hover lift for board cards, which open.
pub const BOARD_HOVER_SCALE: f32 = 1.01;

/// The shared breath loop, or none under reduced motion or while the window is unfocused.
pub fn breath(th: &Theme) -> Option<LoopSpec> {
    (!th.reduced_motion && th.focused)
        .then(|| LoopSpec::opacity(BREATH.period, 0.0, BREATH.low, BREATH.high).fps(BREATH.fps))
}

/// Seconds a streaming word takes to fade in.
pub fn reveal(th: &Theme) -> f64 {
    if th.reduced_motion { 0.0 } else { REVEAL }
}

/// A hover wash: `fill` under the pointer, springing on `HAND`.
pub fn hover(e: El, fill: rune::Color) -> El {
    e.motion(HAND).hover_fill(fill)
}

/// Pressed: scale down at once on `HAND`, released with `PRESS`.
pub fn press(e: El) -> El {
    press_to(e, PRESS_SCALE)
}

pub fn press_to(e: El, scale: f32) -> El {
    e.motion(HAND).press_scale(scale).press_motion(HAND, PRESS)
}

/// Brightens a filled control under the pointer.
pub fn brighten(e: El) -> El {
    e.motion(HAND).hover_brightness(1.08)
}

/// Lifts a tile or card that opens.
pub fn lift_on_hover(e: El, scale: f32) -> El {
    e.motion(HAND).hover_scale(scale)
}

/// The palette, a menu or a dialog: scale 0.96 and 10 pt of travel in with opacity; opacity
/// only out.
pub fn float_in(_th: &Theme) -> Transition {
    Transition::asymmetric(
        Transition::scale(0.96)
            .combined(Transition::offset(0.0, -10.0))
            .combined(Transition::opacity()),
        Transition::opacity(),
    )
}

/// A decision card or a board card arriving: from scale 0.98 with opacity.
pub fn arrive(e: El) -> El {
    e.motion(SETTLE)
        .transition(Transition::opacity().combined(Transition::scale(0.98)))
}

/// The approval dock rising 12 pt with opacity.
pub fn rise(e: El) -> El {
    e.motion(SETTLE)
        .transition(Transition::offset(0.0, 12.0).combined(Transition::opacity()))
}
