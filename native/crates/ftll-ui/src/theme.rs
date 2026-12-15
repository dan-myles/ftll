//! The design system the app draws in, from `ftll-design`: every colour, radius, type style,
//! spring and dither comes from there. This module only re-exports it and adds the two small
//! helpers every area needs. The source lint (`tests::source_uses_tokens_only`) holds the rest of
//! the crate to it.

pub use ftll_design::theme::{
    Language, Status, Texture, Theme, dither, glass, icon, instrument, motion, radius, sheet, sheet_fade,
    size, space, text, tint, visual,
};
pub use ftll_design::{kit, parts};

use parts::{Button, Keys, Tone};
use rune::El;

/// What a memoised subtree must rebuild for when the theme changes: the appearance and every
/// system preference that changes how a token draws.
pub type ThemeKey = (bool, bool, bool, u32, Texture, bool, Language);

pub fn key(th: &Theme) -> ThemeKey {
    (
        th.dark,
        th.reduced_motion,
        th.solid,
        th.text_scale.to_bits(),
        th.texture,
        th.capitals,
        th.language,
    )
}

/// A pill button keyed `key` for tests and focus, wired by the caller with `.on_press`.
pub fn button(th: &Theme, key: &str, label: &str, tone: Tone) -> El {
    Button::new(label).tone(tone).build(th).key(key)
}

/// [`button`] with the keys that act for it drawn inside.
pub fn button_keys(th: &Theme, key: &str, label: &str, tone: Tone, keys: Keys) -> El {
    Button::new(label).tone(tone).keys(keys).build(th).key(key)
}

/// A row lifted off its list: the contact shadow of a floating pane, never coloured.
pub fn elevation_lift(th: &Theme, e: El) -> El {
    ftll_design::theme::elevation::lift(
        th,
        e.border(1.0, th.line),
        ftll_design::theme::elevation::Lift::Pane,
    )
}
