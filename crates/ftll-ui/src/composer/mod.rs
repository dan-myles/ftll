//! The composer: a multiline field with Send, or Stop while the agent runs. A card in the dock,
//! with the round send button.

use rune::{El, col, el, row, text_input};

use crate::app::State;
use crate::theme::{Theme, glass, parts, size, space, text};

pub fn view(s: &State, th: &Theme) -> El {
    let running = s.running();
    let field = text_input(&s.composer, th.text(text::READ))
        .key("composer-input")
        .label("Message")
        .placeholder(
            "Ask the agent… (Return sends, Shift+Return breaks a line)",
            th.ink3,
        )
        .color(th.ink)
        .w_full()
        .min_h(space::X12)
        .max_h(220.0)
        .px(space::X4)
        .pt(space::X3)
        .on_edit(|s: &mut State| &mut s.composer)
        .on_submit(|s: &mut State, _| s.send_message());
    let empty = s.composer.text.trim().is_empty();
    let action = if running {
        parts::send_button(th, true, false)
            .key("stop")
            .on_press(|s: &mut State| s.stop())
    } else {
        parts::send_button(th, false, empty)
            .key("send")
            .on_press(|s: &mut State| s.send_message())
    };
    glass::dock(th, col().key("composer").w_full().max_w(size::MEASURE))
        .child(field)
        .child(
            row()
                .w_full()
                .px(space::X3)
                .pb(space::X3)
                .child(el().grow(1.0))
                .child(action),
        )
}
