//! FTLL's design system. The [brand guide](theme::brand) supplies the Geist fonts, product
//! palette, chrome artwork and launch animation.
//!
//! - [`theme`]: every token. Colour roles, materials, elevation, radii, type, space, motion, the
//!   dither engine and the mark. Nothing else names a colour, a radius, a shadow, a blur, a
//!   spring or a dither.
//! - [`kit`]: rune-kit restyled to those tokens (Markdown, code, diff, menus, popovers, dialogs,
//!   selects, text input, buttons). Views never build a `Kit` of their own.
//! - [`parts`]: the components of DESIGN-v3 section 9.3, built from the tokens.
//! - [`window`]: fonts, chrome, the dither compositor and window translucency for a host's `App`.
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
