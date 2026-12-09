//! The design checks of DESIGN.md section 8.3, as functions a test can run over any crate built
//! on this one.
//!
//! - [`source`]: no file outside the token layer names a colour, radius, shadow, blur, gradient,
//!   spring or type style of its own.
//! - [`render`]: a rendered frame uses only theme colours, radii on the scale, the two blur
//!   strengths, and stays inside the blur and loop budgets.
//! - [`contrast`]: WCAG contrast of every text role on every material over the field.

pub mod contrast;
pub mod render;
pub mod source;
