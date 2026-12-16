//! The commander's blobs: content-addressed files under `<data>/blobs`. Skill files live here (a
//! client stores them with `blob.put`, a satellite fetches the ones its bundle names with
//! `config.blob`), and so do artifacts, build outputs and transfer bundles. The store itself, its
//! lane protocol and its checks are `ftll-blobs`, shared with every satellite.

pub use ftll_blobs::{Blobs, hex};

/// Under the commander's data folder.
pub const FOLDER: &str = "blobs";
