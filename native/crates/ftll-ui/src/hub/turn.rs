//! A wake in an orchestrator's chat. The model gets the wake's markup (`<ftll-wake …>`); the
//! person reading the chat gets one quiet line: what woke it and when, with a disclosure when it
//! woke for several events. It never runs past the column.

use crate::i18n::Translate;
use ftll_protocol::hub::parse_wake;
use ftll_protocol::{TurnItem, TurnItemBody};
use rune::{El, col, el, row};

use super::overview::ago;
use crate::app::State;
use crate::theme::{Theme, icon, motion, radius, size, space, text};

/// The line a wake's message draws as, or `None` for any other item.
pub fn item(item: &TurnItem, s: &State, th: &Theme) -> Option<El> {
    let TurnItemBody::UserMessage { text: body, .. } = &item.body else {
        return None;
    };
    let wake = parse_wake(body)?;
    // Hub finish (H11): "For me" folds a turn that ran in the background into this card; opening
    // it shows the turn's work and its events.
    let timeline = &s.transcript.timeline;
    let folded = item
        .run
        .as_ref()
        .filter(|run| timeline.focus() && timeline.background.contains(*run))
        .map(crate::thread::timeline::turn_key);
    let key = folded.clone().unwrap_or_else(|| format!("wake-{}", item.id));
    let open = match &folded {
        Some(turn) => s.transcript.expanded.contains(turn),
        None => s.hub.expanded.contains(&key),
    };
    let many = wake.events.len() > 1 || folded.is_some();
    let mut words = match wake.events.as_slice() {
        [] => th.tr("Woke").to_owned(),
        [one] => localized!(th, "Woke: {one}", "Se activó: {one}"),
        all => localized!(th, "Woke for {} events", "Se activó por {} eventos", all.len()),
    };
    if wake.rotation {
        words = localized!(th, "Fresh session. {words}", "Sesión nueva. {words}");
    }
    let when = item.started_at.map(|at| ago(s.sidebar.now(), at));
    // Hub finish (H11): a folded turn says it was handled without you.
    let when = match (&folded, when) {
        (Some(_), Some(when)) => Some(format!("handled · {when}")),
        (Some(_), None) => Some("handled".to_owned()),
        (None, when) => when,
    };
    let glyph = match (many, open) {
        (true, true) => &icon::CHEVRON_DOWN,
        (true, false) => &icon::CHEVRON_RIGHT,
        _ => &icon::BOT,
    };
    let line = row()
        .key(key.clone())
        .label(words.clone())
        .w_full()
        .min_h(size::ROW)
        .px(space::X2)
        .gap(space::X2)
        .center_y()
        .radius(radius::CONTROL)
        .child(
            el().size(icon::SIZE, icon::SIZE)
                .center()
                .child(icon::small(glyph, th.ink3)),
        )
        .child(
            text::clipped(th, words, text::UI)
                .color(th.ink2)
                .grow(1.0)
                .shrink()
                .min_w(0.0),
        )
        .children(when.map(|when| text::line(th, when, text::FIGURE).color(th.ink3)));
    let line = if many {
        let toggle = key.clone();
        motion::hover(line.role("button").focusable(true).hit().expanded(open), th.hover).on_press(
            move |s: &mut State| {
                if toggle.starts_with("turn-") {
                    // Hub finish (H11): opening a folded turn changes which rows exist.
                    s.toggle(&toggle);
                } else if !s.hub.expanded.remove(&toggle) {
                    s.hub.expanded.insert(toggle.clone());
                }
                // Transcript rows are memoized; a click is rare enough to redraw them all.
                s.transcript.epoch += 1;
            },
        )
    } else {
        line
    };
    // The filter switches between a disclosure and a plain wake while the
    // transcript folds. Clear the old label before the new one fades in.
    let mut block = col()
        .key(format!("item-{}", item.id))
        .w_full()
        .child(motion::screen(line));
    if many && open && (wake.events.len() > 1 || folded.is_none()) {
        for event in &wake.events {
            block = block.child(
                row()
                    .w_full()
                    .min_h(size::ROW)
                    .pl(space::X2 + icon::SIZE + space::X2)
                    .pr(space::X2)
                    .center_y()
                    .child(
                        text::clipped(th, event.clone(), text::UI)
                            .color(th.ink3)
                            .shrink()
                            .min_w(0.0),
                    ),
            );
        }
    }
    Some(block)
}
