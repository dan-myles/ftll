//! A modal question with Cancel and one destructive answer.

use rune::tok::{radius, type_};
use rune::{El, col, row, text};

use crate::theme::{self, Palette, Tone};

/// Asks `title` with `body` beneath. `yes` (keyed `{key}-yes`) runs the action; Cancel
/// (`{key}-cancel`), Escape or a press outside run `no`.
pub fn confirm<S: 'static>(
    p: &Palette,
    key: &str,
    title: &str,
    body: &str,
    yes: (&str, fn(&mut S)),
    no: fn(&mut S),
) -> El {
    let card = col()
        .key(key)
        .role("dialog")
        .label(title.to_owned())
        .w(360.0)
        .padding(18.0)
        .gap(10.0)
        .radius(radius::LG)
        .fill(p.card)
        .border(1.0, p.border)
        .shadow(10.0, 30.0, p.shadow)
        .modal(true, no)
        .child(text(title.to_owned()).font(type_::TITLE).color(p.text).wrap())
        .child(text(body.to_owned()).font(type_::BODY).color(p.muted).wrap())
        .child(
            row()
                .w_full()
                .gap(8.0)
                .pt(6.0)
                .child(row().grow(1.0))
                .child(theme::button(p, &format!("{key}-cancel"), "Cancel", Tone::Plain).on_press(no))
                .child(theme::button(p, &format!("{key}-yes"), yes.0, Tone::Danger).on_press(yes.1)),
        );
    row()
        .key(format!("{key}-scrim"))
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .fill(p.scrim)
        .raise()
        .child(card)
}
