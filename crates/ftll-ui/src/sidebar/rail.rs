//! The rail: the sidebar's destinations as a column of icons at its left edge, inside the same
//! glass. The Inbox (with an amber count of what waits on you), the Threads and Search.

use rune::{Current, El, Tx, col, el};

use super::{Layout, View};
use crate::app::State;
use crate::theme::{Theme, glass, icon, motion, radius, size, space, text};

/// The Inbox count's capsule: as tall as a figure's line.
const BADGE: f32 = 16.0;

/// What the Inbox's count counts: the threads that need you and the swarms with steps waiting.
pub fn waiting(s: &State, layout: &Layout) -> usize {
    layout.inbox.len() + s.orchestrators.iter().filter(|o| o.waiting > 0).count()
}

fn button(th: &Theme, s: &State, view: View, glyph: &'static rune::Icon, label: String) -> El {
    let on = s.sidebar.view == view;
    let key = match view {
        View::Inbox => "rail-inbox",
        View::Threads => "rail-threads",
        View::Search => "rail-search",
    };
    let mut base = el()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .hit()
        .size(size::ICON_BUTTON, size::ICON_BUTTON)
        .center()
        .radius(radius::CONTROL);
    if on {
        base = base.current(Current::Page);
    }
    let base = if on {
        glass::lit(th, base)
    } else {
        motion::hover(base, th.hover)
    };
    base.child(icon::icon(glyph, if on { th.ink } else { th.ink2 }))
        .on_press_tx(move |s: &mut State, tx: &mut Tx| s.show_view(view, tx))
}

/// The rail, `size::RAIL` wide.
pub fn view(s: &State, th: &Theme, layout: &Layout) -> El {
    let waiting = waiting(s, layout);
    let inbox_label = match waiting {
        0 => "Inbox".to_owned(),
        n => format!("Inbox, {n} waiting"),
    };
    // The count rides the icon's upper right in an amber capsule: what waits on you.
    let inbox = button(th, s, View::Inbox, &icon::INBOX, inbox_label).children((waiting > 0).then(|| {
        el().pin(None, Some(-3.0), Some(-3.0), None)
            .h(BADGE)
            .min_w(BADGE)
            .px(space::X1)
            .radius(BADGE / 2.0)
            .fill(th.signal)
            .center()
            .child(
                text::line(th, waiting.to_string(), text::FIGURE)
                    .key("rail-inbox-count")
                    .color(th.on_signal),
            )
    }));
    col()
        .key("rail")
        .w(size::RAIL)
        .h_full()
        .fill(th.rail)
        .pt(space::X1)
        .gap(space::X1)
        .items_center()
        .child(inbox)
        .child(button(
            th,
            s,
            View::Threads,
            &icon::MESSAGES_SQUARE,
            "Threads".into(),
        ))
        .child(button(th, s, View::Search, &icon::SEARCH, "Search".into()))
}
