//! Cite a selection (N2): text selected in the transcript gets a small toolbar over it, and Quote
//! brings it into the composer as a chip that goes with the next message as a block quote.
//!
//! The toolbar shows once a drag lets go (never while it moves), over the selection's first line
//! box, and reads the boxes only while it shows. A press on it keeps the selection, so it reads
//! the text as the user sees it selected.

use crate::i18n::Translate;
use rune::{Cx, El, SelectionChange, Tx, row};

use crate::app::State;
use crate::composer::context::Source;
use crate::theme::{Theme, glass, motion, size, space, text};

/// The longest quote kept, in characters: a whole reply is fine, a whole transcript is not.
pub const MAX_QUOTE: usize = 20_000;

/// The toolbar's height above the selection's first line, and the gap under it.
const LIFT: f32 = size::CONTROL + space::X2;

/// The transcript's selection moved: the toolbar shows once a selection has settled in it.
pub fn on_selection(s: &mut State, change: &SelectionChange, tx: &mut Tx) {
    let settled = !change.dragging()
        && change
            .selection()
            .is_some_and(|sel| !sel.text().trim().is_empty());
    if s.transcript.quoting != settled {
        s.transcript.quoting = settled;
    } else {
        tx.live_only();
    }
}

impl State {
    /// Quote what is selected: a chip in the composer, the selection let go, the field focused.
    pub fn quote_selection(&mut self, tx: &mut Tx) {
        let text = tx.text_selection().map(|sel| sel.text().to_owned());
        self.transcript.quoting = false;
        tx.clear_text_selection();
        let Some(text) = text else { return };
        let text: String = text.chars().take(MAX_QUOTE).collect();
        self.add_context(Source::Quote, text);
        tx.focus("composer-input", false);
    }
}

/// The toolbar over a settled selection, placed in window points above its first line.
pub fn overlay(s: &State, th: &Theme, cx: &mut Cx<State>) -> Option<El> {
    if !s.transcript.quoting || s.thread().is_none() {
        return None;
    }
    let boxes = cx.selection_rects();
    let [x, y, _, _] = *boxes.first()?;
    // Above the first line, or under it when that would leave the window.
    let top = if y - LIFT >= 0.0 {
        y - LIFT
    } else {
        y + boxes[0][3] + space::X1
    };
    let side = s.can_side_chat();
    let button = |key: &'static str, label: &'static str| {
        motion::press(motion::hover(
            row()
                .key(key)
                .role("button")
                .label(label)
                .hit()
                .keeps_text_selection()
                .h(size::CONTROL)
                .px(space::X3)
                .center_y()
                .child(text::line(th, label, text::UI_STRONG).color(th.ink)),
            th.hover,
        ))
    };
    let quote = button("quote-selection", th.tr("Quote"))
        .on_press_tx(|s: &mut State, tx: &mut Tx| s.quote_selection(tx));
    let ask = side.then(|| {
        button("ask-side-chat", th.tr("Ask in side chat")).on_press_tx(|s: &mut State, tx: &mut Tx| {
            if let Some(selection) = tx.text_selection() {
                let text = selection.text().chars().take(MAX_QUOTE).collect();
                s.ask_side_chat(crate::windows::First::Quote(text));
                tx.clear_text_selection();
                s.transcript.quoting = false;
            }
        })
    });
    let width = if side { space::X10 * 6.0 } else { space::X10 * 2.0 };
    let left = x.min(cx.window_size().0 - width).max(0.0);
    Some(
        glass::menu(
            th,
            row()
                .key("selection-actions")
                .keeps_text_selection()
                .absolute(left, top)
                .h(size::CONTROL)
                .center_y(),
        )
        .transition(motion::float_in(th))
        .transition_motion(motion::FLOAT_IN, motion::FLOAT_OUT)
        .child(quote)
        .children(ask),
    )
}
