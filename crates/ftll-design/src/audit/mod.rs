//! The design checks of DESIGN-v3 section 9.4, as functions a test can run over any crate built
//! on this one.
//!
//! - [`source`]: no file outside the token layer names a colour, radius, shadow, blur, gradient,
//!   spring, type style, capitals or dither of its own.
//! - [`render`]: a rendered frame uses only theme colours, radii and type on the scale, blurs only
//!   one float, loops nothing, keeps text off dither and dither under its share of the window,
//!   and sets capitals only through `label()`.
//! - [`contrast`]: WCAG contrast of every text role on every ground.

pub mod contrast;
pub mod render;
pub mod source;
