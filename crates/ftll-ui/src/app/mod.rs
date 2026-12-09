//! The app shell: sidebar beside the selected thread, and the connection banner.

mod state;

pub use state::State;

use ftll_client::Connection;
use rune::tok::type_;
use rune::{Cx, El, col, row, text};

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
