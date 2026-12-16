//! Cite a selection (N2): text selected in the transcript gets a small toolbar over it, and Quote
//! brings it into the composer as a chip that goes with the next message as a block quote.
//!
//! The toolbar shows once a drag lets go (never while it moves), below the selected lines
//! when space allows, and reads the boxes only while it shows. A press on it keeps the selection, so it reads
//! the text as the user sees it selected.

use crate::i18n::Translate;
use rune::{Cx, El, SelectionChange, Tx, row};

use crate::app::State;
use crate::composer::context::Source;
use crate::theme::{Theme, motion, parts, size, space, text};

/// The longest quote kept, in characters: a whole reply is fine, a whole transcript is not.
pub const MAX_QUOTE: usize = 20_000;

/// Room for the actions and their gap from the selected lines.
const LIFT: f32 = size::CONTROL + space::X2;

/// The transcript's selection moved: the toolbar shows once a selection has settled in it.
pub fn on_selection(s: &mut State, change: &SelectionChange, tx: &mut Tx) {
    let settled = !change.dragging()
        && change
            .selection()
            .is_some_and(|sel| !sel.text().trim().is_empty());
    if s.transcript.quoting != settled {
        s.transcript.quoting = settled;
        tx.animated();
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

/// Keep the actions below the selection unless they would cover the composer.
pub fn overlay(s: &State, th: &Theme, cx: &mut Cx<State>) -> Option<El> {
    if !s.transcript.quoting || s.thread().is_none() {
        return None;
    }
    let boxes = cx.selection_rects();
    let [x, y, _, _] = *boxes.first()?;
    let [_, last, _, height] = *boxes.last()?;
    let bottom = last + height;
    let end = cx.layout("composer").map_or(cx.window_size().1, |r| r[1]);
    if bottom <= size::BAR || y >= end {
        return None;
    }
    let top = if bottom + LIFT <= end {
        bottom + space::X2
    } else {
        (y - LIFT).max(size::BAR)
    };
    let side = s.can_side_chat();
    let quote = th.tr("Quote");
    let ask = localized!(th, "Ask on the side", "Preguntar aparte");
    let copy = th.tr("Copy");
    // Clamp by the actual localized labels so a selection near the right edge can still be copied.
    let width = |label: &str| {
        rune::text::measure(label, &[], th.text(text::UI_STRONG), None)
            .0
            .ceil()
            + 2. * (space::X3 + 2.)
    };
    let total = width(quote) + width(copy) + 10. + if side { width(&ask) + 10. } else { 0. };
    let left = x.min(cx.window_size().0 - total - space::X2).max(0.);
    let button = |key: &'static str, label: &str| {
        parts::Button::new(label)
            .build(th)
            .key(key)
            .keeps_text_selection()
    };
    let quote =
        button("quote-selection", quote).on_press_tx(|s: &mut State, tx: &mut Tx| s.quote_selection(tx));
    let ask = side.then(|| {
        button("ask-side-chat", &ask).on_press_tx(|s: &mut State, tx: &mut Tx| {
            if let Some(selection) = tx.text_selection() {
                let text = selection.text().chars().take(MAX_QUOTE).collect();
                s.ask_side_chat(crate::windows::First::Quote(text));
                tx.clear_text_selection();
                s.transcript.quoting = false;
            }
        })
    });
    let copy = button("copy-selection", copy).on_press_tx(|_: &mut State, tx: &mut Tx| {
        if let Some(selection) = tx.text_selection() {
            let words = selection.text().to_owned();
            tx.copy(words);
        }
    });
    Some(
        row()
            .key("selection-actions")
            .keeps_text_selection()
            .absolute(left, top)
            .fill(ftll_design::theme::brand::palette(th).background)
            .gap(10.)
            .h(size::CONTROL)
            .center_y()
            .transition(motion::float_in(th))
            .transition_motion(motion::FLOAT_IN, motion::FLOAT_OUT)
            .child(quote)
            .children(ask)
            .child(copy),
    )
}
