//! Agents' charts (V1): the spec an agent writes with `ftll_visual`'s `chart` action, its bounds,
//! and its layout. Pure data and geometry, so the app (Rune) and the commander (SVG through
//! Blitz) draw the same chart from one source.
//!
//! - [`spec`]: what an agent writes, and [`Spec::check`], which says what to change.
//! - [`layout`]: a checked spec at a width, as marks, rules and labels with colours by role.
//! - [`svg`]: a layout as an SVG document.

pub mod layout;
pub mod spec;
pub mod svg;

pub use layout::{Plot, layout};
pub use spec::{Axis, Kind, Series, Spec};
