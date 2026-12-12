//! Cite a selection (N2): text selected in the transcript gets a small toolbar over it, and Quote
//! brings it into the composer as a chip that goes with the next message as a block quote.
//!
//! The toolbar shows once a drag lets go (never while it moves), over the selection's first line
//! box, and reads the boxes only while it shows. A press on it keeps the selection, so it reads
//! the text as the user sees it selected.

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
    // One piece of glass that is the button: nothing nested inside it.
    Some(
        motion::press(motion::hover(
            glass::menu(
                th,
                row()
                    .key("quote-selection")
                    .role("button")
                    .label("Quote the selection in your reply")
                    .hit()
                    .absolute(x.max(0.0), top)
                    .h(size::CONTROL)
                    .px(space::X3)
                    .center_y()
                    .keeps_text_selection(),
            ),
            th.hover,
        ))
        // Motion (A1): it floats in over the selection as a menu does, and out when let go.
        .transition(motion::float_in(th))
        .transition_motion(motion::FLOAT_IN, motion::FLOAT_OUT)
        .child(text::line(th, "Quote", text::UI_STRONG).color(th.ink))
        .on_press_tx(|s: &mut State, tx: &mut Tx| s.quote_selection(tx)),
    )
}
