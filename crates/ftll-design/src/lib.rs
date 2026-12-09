//! FTLL's design system, version 2: glass over the fleet.
//!
//! - [`theme`]: every token. Colour roles, the glass materials, elevation, radii, type, space and
//!   motion. Nothing else names a colour, a radius, a shadow, a blur or a spring.
//! - [`kit`]: rune-kit restyled to those tokens (Markdown, code, diff, menus, popovers, dialogs,
//!   selects, text input, buttons). Views never build a `Kit` of their own.
//! - [`parts`]: the components of DESIGN.md section 5, built from the tokens.
//! - [`window`]: fonts, chrome, pacing and window translucency for a host's `App`.
//! - [`audit`]: the design checks (source lint, rendered lint, contrast) that tests run over this
//!   crate and over any UI crate built on it.
//!
//! The gallery binary (`ftll-gallery`) renders every component state and the reference screens
//! as `--snap` scenes.

pub mod audit;
pub mod gallery;
pub mod kit;
pub mod parts;
pub mod theme;
pub mod window;

pub use theme::{Status, Theme};
