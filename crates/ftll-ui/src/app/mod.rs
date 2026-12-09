//! The app shell: sidebar beside the selected thread, and the connection banner.

mod state;

pub use state::State;

use ftll_client::Connection;
use rune::tok::type_;
use rune::{Cx, El, KeyEvent, Tx, col, row, text};

use crate::theme::{self, Palette};
use crate::{sidebar, thread};

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let p = theme::palette(cx.system_dark());
    row()
        .w_full()
        .h_full()
        .fill(p.bg)
        .child(sidebar::view(s, &p))
        .child(
            col()
                .key("main")
                .grow(1.0)
                .h_full()
                .children(banner(s, &p))
                .child(thread::view(s, &p)),
        )
        // Sidebar & thread management
        .children(sidebar::overlays(s, &p))
}

/// App-wide keys the focused control didn't use.
pub fn on_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    // Sidebar & thread management
    sidebar::on_key(s, key, tx)
        // Transcript: find in thread, and the zoomed image.
        || thread::on_key(s, key, tx)
}

/// Runs at the start of every frame with the app clock in seconds. True when state changed.
pub fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    // Sidebar & thread management
    let sidebar = sidebar::poll(s, now, tx);
    // Transcript: finished image decodes.
    let thread = thread::poll(s, now, tx);
    sidebar || thread
}

/// One line about the connection or the last failure, when there is something to say.
fn banner(s: &State, p: &Palette) -> Option<El> {
    let message = match (&s.store.connection, &s.notice, &s.store.last_error) {
        (Connection::Disconnected { reason }, _, _) => reason.clone(),
        (_, Some(notice), _) => notice.clone(),
        (_, _, Some(error)) => error.clone(),
        _ => return None,
    };
    Some(
        row()
            .key("banner")
            .w_full()
            .px(16.0)
            .py(8.0)
            .fill(p.card)
            .child(text(message).font(type_::LABEL).color(p.danger).wrap()),
    )
}
