//! The Artifact Studio's webview (unit H1): the one place FTLL embeds web content, at the user's
//! request, so an agent's interactive HTML artifact runs live inside the app. Everything else in
//! FTLL is Rune-native.
//!
//! The system webview (WKWebView on macOS, through [wry](https://github.com/tauri-apps/wry)) is
//! added as the only subview of a Rune [`rune::NativeView`] slot's container, so Rune places,
//! clips, rounds, fades and hides it with the layout (and under a modal) in the same
//! `CATransaction` as its Metal frame.
//!
//! A [`Studio`] holds one document at a time and is sandboxed as Claude's artifacts and T3's
//! studio frame are, in one layer instead of an iframe:
//!
//! - **An opaque origin.** The document is served from a custom scheme ([`SCHEME`]) under a
//!   `Content-Security-Policy` header whose `sandbox allow-scripts allow-forms` directive gives it
//!   a unique opaque origin: no cookies, no `localStorage`, no same-origin reach into anything,
//!   no popups, no top-level navigation.
//! - **No network.** The rest of the policy ([`csp`]) is `default-src 'none'` with inline scripts
//!   and styles, `data:` and `blob:` images, FTLL's fonts from the scheme, and `connect-src
//!   'none'`: `fetch`, XHR, WebSocket, EventSource and beacons all fail. Script and style hosts
//!   the user allowed for libraries (a CDN allowlist) are the only remote origins, for scripts,
//!   styles and fonts only.
//! - **One document.** Every navigation but the current document's own URL is cancelled (links,
//!   `location`, forms, `file://`, frames), new windows are refused, downloads are cancelled, and
//!   every permission (camera, microphone, location) is denied. The website data store is
//!   non-persistent, so nothing reaches the disk.
//! - **A narrow bridge.** Script messages arrive only from that document ([`Studio::open`]'s
//!   `on_message`, bounded by [`MAX_MESSAGE`]); the host answers with [`Studio::post`]. What the
//!   messages mean is the app's (`ftll-ui`'s studio), never this crate's.
//!
//! Off macOS, [`Studio::open`] returns an error and the app keeps the static preview.

use std::fmt;

#[cfg(not(target_os = "macos"))]
use rune::raw_window_handle::HasWindowHandle;

/// The custom scheme the document and its files are served on.
pub const SCHEME: &str = "ftll-studio";

/// The most bytes of one message from the page; longer ones are dropped.
pub const MAX_MESSAGE: usize = 64 * 1024;

/// One document to show, with what the page may load beside it.
#[derive(Clone)]
pub struct Page {
    /// The whole document.
    pub html: String,
    /// The document's `Content-Security-Policy`, from [`csp`].
    pub csp: String,
    /// Script run first in the document (the app's bridge), before the page's own.
    pub bridge: String,
    /// Files served beside the document at `<SCHEME>://studio/<path>` (FTLL's fonts), readable
    /// from the sandbox's opaque origin.
    pub files: Vec<File>,
    /// The background shown while the document loads, RGBA.
    pub background: [u8; 4],
}

impl fmt::Debug for Page {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Page")
            .field("html", &self.html.len())
            .field("csp", &self.csp)
            .field("files", &self.files.len())
            .finish_non_exhaustive()
    }
}

/// A file the page may load from the scheme.
#[derive(Clone, Copy)]
pub struct File {
    pub path: &'static str,
    pub mime: &'static str,
    pub bytes: &'static [u8],
}

/// The sandbox's `Content-Security-Policy` for a document that may load libraries from `cdns`
/// (bare hosts such as `cdnjs.cloudflare.com`, served over HTTPS). Anything else in `cdns` is
/// left out.
pub fn csp(cdns: &[&str]) -> String {
    let hosts: String = cdns
        .iter()
        .filter(|host| is_host(host))
        .map(|host| format!(" https://{host}"))
        .collect();
    format!(
        "sandbox allow-scripts allow-forms; default-src 'none'; \
         script-src 'unsafe-inline' 'unsafe-eval'{hosts}; style-src 'unsafe-inline'{hosts}; \
         font-src {SCHEME}: data:{hosts}; img-src data: blob:; media-src data: blob:; \
         connect-src 'none'; form-action 'none'; frame-src 'none'; child-src 'none'; \
         worker-src 'none'; object-src 'none'; manifest-src 'none'; base-uri 'none'"
    )
}

/// Whether `host` is a plain DNS name: no scheme, path, port, wildcard or quote to widen a policy.
fn is_host(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 253
        && host.contains('.')
        && host
            .split('.')
            .all(|label| !label.is_empty() && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'))
}

/// Why a studio couldn't open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unavailable(pub String);

impl fmt::Display for Unavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Unavailable {}

/// Whether this build can show a studio at all.
pub const fn supported() -> bool {
    cfg!(target_os = "macos")
}

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub use mac::Studio;

/// Off macOS: no studio; [`Studio::open`] says so and the app keeps its preview.
#[cfg(not(target_os = "macos"))]
pub struct Studio(());

#[cfg(not(target_os = "macos"))]
impl Studio {
    pub fn open(
        _parent: &impl HasWindowHandle,
        _page: Page,
        _on_message: impl Fn(&str) + 'static,
    ) -> Result<Self, Unavailable> {
        Err(Unavailable("this platform has no studio webview yet".into()))
    }

    pub fn load(&self, _page: Page) {}

    pub fn post(&self, _json: &str) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_policy_sandboxes_and_only_named_hosts_widen_it() {
        let shut = csp(&[]);
        for part in [
            "sandbox allow-scripts allow-forms;",
            "default-src 'none'",
            "connect-src 'none'",
            "form-action 'none'",
            "frame-src 'none'",
            "base-uri 'none'",
        ] {
            assert!(shut.contains(part), "{part} in {shut}");
        }
        assert!(!shut.contains("allow-same-origin") && !shut.contains("https:"));
        let open = csp(&[
            "cdnjs.cloudflare.com",
            "*",
            "https://evil.dev",
            "a.dev; connect-src *",
            "x",
        ]);
        assert!(open.contains("script-src 'unsafe-inline' 'unsafe-eval' https://cdnjs.cloudflare.com;"));
        assert_eq!(open.matches("https://").count(), 3, "{open}");
        assert!(open.contains("connect-src 'none'"));
    }
}
