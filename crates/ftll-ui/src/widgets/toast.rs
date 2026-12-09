//! A short message in the window's bottom-right corner, with an optional action such as Undo. The
//! caller decides when it goes away.

use rune::tok::{radius, type_};
use rune::{El, row, text};

use crate::theme::{self, Palette, Tone};

/// A toast's button: its key, its label, and what it does.
pub struct ToastAction<'a, S> {
    pub key: &'a str,
    pub label: &'a str,
    pub act: fn(&mut S),
}

/// The toast `key` saying `message`, with a button when there is one.
pub fn toast<S: 'static>(p: &Palette, key: &str, message: &str, action: Option<ToastAction<S>>) -> El {
    row()
        .key(key)
        .role("status")
        .label(message.to_owned())
        .gap(12.0)
        .pl(14.0)
        .pr(6.0)
        .py(6.0)
        .center_y()
        .radius(radius::MD)
        .fill(p.card)
        .border(1.0, p.border)
        .shadow(6.0, 18.0, p.shadow)
        .pin(None, None, Some(16.0), Some(16.0))
        .raise()
        .child(text(message.to_owned()).font(type_::BODY).color(p.text).nowrap())
        .children(action.map(|a| theme::button(p, a.key, a.label, Tone::Plain).on_press(a.act)))
}
