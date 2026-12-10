//! The composer: a multiline field with Send, or Stop while the agent runs. A card in the dock: the
//! field, then a toolbar with the thread's model on the left and the round send button on the
//! right.

use rune::{El, col, row, text_input};

use crate::app::State;
use crate::theme::{Theme, glass, parts, radius, size, space, text};

/// What the empty field says: short, and only what is true of this composer.
fn placeholder(s: &State) -> &'static str {
    match s.thread() {
        Some(view) if !view.items.is_empty() => "Ask for follow-up changes",
        _ => "Ask anything",
    }
}

pub fn view(s: &State, th: &Theme) -> El {
    let running = s.running();
    let field = text_input(&s.composer, th.text(text::READ))
        .key("composer-input")
        .label("Message")
        .placeholder(placeholder(s), th.ink3)
        .color(th.ink)
        .w_full()
        .min_h(space::X10)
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
    // The thread's model, as data: it is not a picker yet, so it has no chevron.
    let model = s
        .selected
        .as_ref()
        .and_then(|id| s.store.shell.thread(id))
        .and_then(|t| t.model.clone());
    // One 32 pt toolbar row: a leading slot (attachments, when the composer has them), the
    // chips (model, effort, access; today only the model, as data), then send at the right.
    let chips = row()
        .key("composer-chips")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(space::X1)
        .center_y()
        .children(model.map(|m| {
            text::clipped(th, m, text::UI)
                .key("composer-model")
                .color(th.ink3)
                .px(space::X2)
                .shrink()
        }))
        // Approvals: the thread's runtime mode, the access chip.
        .child(crate::approvals::picker(s, th))
        // Fleet UI: the machine it runs on, when that isn't home.
        .children(crate::machines::thread::chip(s, th));
    glass::card_at(
        th,
        col().key("composer").w_full().max_w(size::MEASURE),
        radius::FLOAT,
    )
    .child(field)
    .child(
        row()
            .key("composer-toolbar")
            .w_full()
            .h(space::X8)
            .px(space::X2)
            .mb(space::X2)
            .gap(space::X2)
            .center_y()
            .child(chips)
            .child(action),
    )
}
