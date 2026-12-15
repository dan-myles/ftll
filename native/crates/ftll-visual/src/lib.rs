//! Agents' visuals (V1), rendered on the commander: FTLL's stylesheet, an agent's HTML made safe,
//! and Blitz drawing it to a PNG off the async threads. Charts come as data (`ftll-chart`) and
//! are drawn as SVG the same way. The app shows the PNG; it never runs Stylo or Blitz.
//!
//! - [`sanitize`]: the agent's HTML without scripts, handlers or remote URLs.
//! - [`page`]: the documents a visual becomes: FTLL's tokens and stylesheet, then the agent's.
//! - [`render`]: Blitz to RGBA to PNG on a [`Renderer`]'s threads, with FTLL's fonts only and
//!   caps on size and time.
//! - [`chart`]: a chart spec as an SVG document.
//!
//! No network: Blitz gets no net provider, so nothing remote loads, and the page a browser opens
//! is served under a policy that runs and loads nothing ([`page::CSP`]).

pub mod chart;
pub mod page;
pub mod render;
pub mod sanitize;
pub mod svgtext;

use std::hash::{Hash, Hasher};

pub use page::Theme;
pub use render::{Png, RenderError, Renderer, render_blocking};
pub use sanitize::{Clean, Refused, sanitize};

/// The most bytes of HTML in one visual.
pub const MAX_HTML: usize = 60 * 1024;

/// A number that changes whenever the stylesheet, the tokens or the renderer's version do, so
/// a cache keyed on it never serves a render made with an older look.
pub fn style_version() -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (
        page::SHEET,
        page::TOKENS_DARK,
        page::TOKENS_LIGHT,
        env!("CARGO_PKG_VERSION"),
        // 2: inline SVG text in FTLL's faces (S5).
        2u32,
    )
        .hash(&mut h);
    h.finish()
}

/// The document Blitz renders for an agent's `html` in `theme`, or why it can't.
pub fn html_document(html: &str, theme: Theme) -> Result<String, Refused> {
    Ok(page::render_document(&sanitize(html)?, theme))
}
