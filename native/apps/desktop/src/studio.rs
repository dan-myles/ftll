//! H1: the Artifact Studio's webview, `ftll-webview`, given to the app as its studio host. The
//! app decides what to show and what the page may hear; this only hands its pages to the webview.

use std::sync::Arc;

use ftll_ui::hub::artifacts::studio::{Host, Inbox, Page, View};

/// The studio host where this build has a webview, else none: HTML artifacts stay previews.
pub fn host() -> Option<Arc<dyn Host>> {
    ftll_webview::supported().then(|| Arc::new(Webview) as Arc<dyn Host>)
}

struct Webview;

fn page(page: Page) -> ftll_webview::Page {
    let cdns: Vec<&str> = page.cdns.iter().map(String::as_str).collect();
    ftll_webview::Page {
        csp: ftll_webview::csp(&cdns),
        html: page.html,
        bridge: page.bridge.to_owned(),
        files: vec![
            ftll_webview::File {
                path: "font/sans",
                mime: "font/ttf",
                bytes: page.fonts[0],
            },
            ftll_webview::File {
                path: "font/mono",
                mime: "font/ttf",
                bytes: page.fonts[1],
            },
        ],
        background: page.background,
    }
}

impl Host for Webview {
    fn open(&self, slot: &rune::NativeView, shown: Page, inbox: Inbox) -> Result<Box<dyn View>, String> {
        let studio = ftll_webview::Studio::open(slot, page(shown), move |message| inbox.push(message))
            .map_err(|why| why.to_string())?;
        if cfg!(debug_assertions) {
            eprintln!("ftll-desktop: studio open");
        }
        Ok(Box::new(Live(studio)))
    }
}

struct Live(ftll_webview::Studio);

impl View for Live {
    fn load(&self, shown: Page) {
        self.0.load(page(shown));
    }

    fn post(&self, json: &str) {
        self.0.post(json);
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        if cfg!(debug_assertions) {
            eprintln!("ftll-desktop: studio closed");
        }
    }
}
