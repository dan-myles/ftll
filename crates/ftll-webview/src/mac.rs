//! The studio on macOS: a WKWebView, through wry, as a child of the slot's container view.

use std::borrow::Cow;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use rune::raw_window_handle::HasWindowHandle;
use wry::http::{Request, Response, StatusCode, header};
use wry::{NewWindowResponse, PermissionResponse, WebView, WebViewBuilder};

use super::{File, MAX_MESSAGE, Page, SCHEME, Unavailable};

static DOCUMENTS: AtomicU64 = AtomicU64::new(1);

/// What the scheme serves now: one document at its own URL, and its files.
struct Served {
    url: String,
    html: Arc<[u8]>,
    csp: String,
    files: Vec<File>,
}

impl Served {
    fn of(page: Page) -> Self {
        // A new URL for every document: a late request for the last one finds nothing.
        let n = DOCUMENTS.fetch_add(1, Ordering::Relaxed);
        Self {
            url: format!("{SCHEME}://studio/doc/{n}"),
            html: Arc::from(page.html.into_bytes()),
            csp: page.csp,
            files: page.files,
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn respond(served: &Mutex<Served>, request: &Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
    let url = request.uri().to_string();
    let served = lock(served);
    let refuse = || {
        Response::builder()
            .status(StatusCode::NOT_FOUND)
            .header(header::CONTENT_TYPE, "text/plain")
            .body(Cow::Borrowed(&b"not here"[..]))
            .unwrap_or_default()
    };
    if url == served.url {
        return Response::builder()
            .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
            .header("Content-Security-Policy", served.csp.as_str())
            .header("Cache-Control", "no-store")
            .header("X-Content-Type-Options", "nosniff")
            .header("Referrer-Policy", "no-referrer")
            .body(Cow::Owned(served.html.to_vec()))
            .unwrap_or_else(|_| refuse());
    }
    let prefix = format!("{SCHEME}://studio/");
    let Some(path) = url.strip_prefix(&prefix) else {
        return refuse();
    };
    match served.files.iter().find(|file| file.path == path) {
        // The sandbox's origin is opaque, so a font load is cross-origin: it needs CORS.
        Some(file) => Response::builder()
            .header(header::CONTENT_TYPE, file.mime)
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*")
            .header("Cache-Control", "max-age=3600")
            .body(Cow::Borrowed(file.bytes))
            .unwrap_or_else(|_| refuse()),
        None => refuse(),
    }
}

/// A live, sandboxed document in a native view slot. Dropping it removes the webview from the
/// slot and ends its web content process.
pub struct Studio {
    webview: WebView,
    served: Arc<Mutex<Served>>,
}

impl Studio {
    /// Opens `page` as the only subview of `parent` (a [`rune::NativeView`] that is in a window).
    /// `on_message` gets each script message from that document, on the main thread.
    pub fn open(
        parent: &impl HasWindowHandle,
        page: Page,
        on_message: impl Fn(&str) + 'static,
    ) -> Result<Self, Unavailable> {
        let [r, g, b, a] = page.background;
        let bridge = page.bridge.clone();
        let served = Arc::new(Mutex::new(Served::of(page)));
        let url = lock(&served).url.clone();
        let (protocol, navigation, ipc) = (served.clone(), served.clone(), served.clone());
        let webview = WebViewBuilder::new()
            .with_url(url)
            .with_custom_protocol(SCHEME.into(), move |_, request| respond(&protocol, &request))
            .with_initialization_script_for_main_only(bridge, true)
            // Only the document itself: links, `location`, forms, frames and `file://` all stop.
            .with_navigation_handler(move |to| to == lock(&navigation).url)
            .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
            .with_permission_handler(|_| PermissionResponse::Deny)
            .with_ipc_handler(move |request: Request<String>| {
                let from = request.uri().to_string();
                let body = request.body();
                if body.len() <= MAX_MESSAGE && from == lock(&ipc).url {
                    on_message(body);
                }
            })
            .with_incognito(true)
            .with_clipboard(false)
            .with_devtools(cfg!(debug_assertions))
            .with_hotkeys_zoom(false)
            .with_back_forward_navigation_gestures(false)
            .with_autoplay(false)
            .with_accept_first_mouse(true)
            .with_background_color((r, g, b, a))
            .build_as_child(parent)
            .map_err(|error| Unavailable(error.to_string()))?;
        Ok(Self { webview, served })
    }

    /// Shows another document in place, under its own policy.
    pub fn load(&self, page: Page) {
        let url = {
            let mut served = lock(&self.served);
            *served = Served::of(page);
            served.url.clone()
        };
        let _ = self.webview.load_url(&url);
    }

    /// Hands the page one message (JSON) through its bridge's `receive`.
    pub fn post(&self, json: &str) {
        let _ = self
            .webview
            .evaluate_script(&format!("window.__ftll&&window.__ftll.receive({json})"));
    }
}
