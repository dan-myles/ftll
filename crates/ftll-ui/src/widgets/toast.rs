//! A short message at the window's top right, under the bar,, with an optional action such as Undo: the
//! `Float` glass, rising in. The caller decides when it goes away.

use rune::{El, Tx, col, row};

use crate::theme::parts::{self, Tone};
use crate::theme::{self, Status, Theme, glass, motion, size, space, text};

/// A toast's button: its key, its label, and what it does.
pub struct ToastAction<'a, S> {
    pub key: &'a str,
    pub label: &'a str,
    pub act: fn(&mut S),
}

/// The toast `key` saying `message`, with a button when there is one. `glass_key` keys its glass
/// for the window's blur, and `mounted` runs as it mounts: admit it there.
pub fn toast<S: 'static>(
    th: &Theme,
    key: &str,
    glass_key: &str,
    message: &str,
    action: Option<ToastAction<S>>,
    mounted: fn(&mut S),
) -> El {
    let t = glass::toast(
        th,
        col()
            .key(glass_key.to_owned())
            .w(size::TOAST)
            .on_mount(move |s: &mut S, _: &mut Tx| mounted(s)),
    )
    .child(
        row()
            .key(key)
            .role("status")
            .label(message.to_owned())
            .w_full()
            .pl(space::X4)
            .pr(space::X2)
            .py(space::X2)
            .gap(space::X3)
            .center_y()
            .child(parts::mark(th, Status::Done))
            .child(
                text::clipped(th, message, text::UI_STRONG)
                    .color(th.ink)
                    .grow(1.0)
                    .shrink(),
            )
            .children(action.map(|a| theme::button(th, a.key, a.label, Tone::Quiet).on_press(a.act))),
    );
    // Under the bar at the top right: the bottom right is the composer's send button.
    motion::rise(t)
        .pin(None, Some(size::BAR + space::X3), Some(space::X4), None)
        .raise()
}
