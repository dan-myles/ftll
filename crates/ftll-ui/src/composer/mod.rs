//! The composer: a multiline field with Send, or Stop while the agent runs.

use rune::tok::{radius, type_};
use rune::{El, col, row, text_input};

use crate::app::State;
use crate::theme::{self, Palette, Tone};

pub fn view(s: &State, p: &Palette) -> El {
    let running = s.running();
    let field = text_input(&s.composer, type_::BODY)
        .key("composer-input")
        .label("Message")
        .placeholder(
            "Ask the agent… (Return sends, Shift+Return breaks a line)",
            p.muted,
        )
        .color(p.text)
        .w_full()
        .min_h(44.0)
        .max_h(220.0)
        .padding(10.0)
        .on_edit(|s: &mut State| &mut s.composer)
        .on_submit(|s: &mut State, _| s.send_message());
    let action = if running {
        theme::button(p, "stop", "Stop", Tone::Danger).on_press(|s: &mut State| s.stop())
    } else {
        theme::button(p, "send", "Send", Tone::Primary)
            .disabled(s.composer.text.trim().is_empty())
            .on_press(|s: &mut State| s.send_message())
    };
    col()
        .key("composer")
        .w_full()
        .max_w(theme::TRANSCRIPT_WIDTH)
        .radius(radius::LG)
        .fill(p.card)
        .border(1.0, p.border)
        .child(field)
        .child(
            row()
                .w_full()
                .px(10.0)
                .pb(10.0)
                .child(row().grow(1.0))
                .child(action),
        )
}
