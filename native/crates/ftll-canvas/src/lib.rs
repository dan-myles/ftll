//! The generative canvas (`docs/GENERATIVE-CANVAS.md`): the language Iris draws in, the catalog
//! of blocks, expressions, what a press may do, and (with the `view` feature) drawing a document
//! with Rune.
//!
//! Without `view` it is pure: the Construct compiles lines and checks documents with it and never
//! links the renderer.

pub mod act;
pub mod catalog;
pub mod expr;
pub mod lang;
#[cfg(feature = "view")]
pub mod view;
