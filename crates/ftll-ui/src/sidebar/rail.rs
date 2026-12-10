//! The rail: the sidebar's destinations as a column of icons at its left edge, inside the same
//! glass. The Inbox (with an amber count of what waits on you), the Threads, Search and
//! Machines.

use rune::{Current, El, Tx, col, el};

use super::{Layout, View};
use crate::app::State;
use crate::theme::{Theme, glass, icon, motion, radius, size, space, text};

/// The Inbox count's capsule: as tall as a figure's line.
const BADGE: f32 = 14.0;

/// What the Inbox's count counts: the threads that need you and the swarms with steps waiting.
pub fn waiting(s: &State, layout: &Layout) -> usize {
    layout.inbox.len()
        + s.orchestrators
            .iter()
            .filter(|o| o.waiting > 0 || o.paused)
            .count()
}

fn button(th: &Theme, s: &State, view: View, glyph: &'static rune::Icon, label: String) -> El {
    // Fleet UI: the Machines screen is the place showing while it is open.
    let on = s.sidebar.view == view && !s.machines.open;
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

/// The rail, `size::RAIL` wide, from the window's top to its foot: its tint rises under the
/// titlebar band (`bar` tall), its destinations start below it, Settings sits at its foot, and
/// its hairline runs from the band down, clear of the traffic lights.
pub fn view(s: &State, th: &Theme, layout: &Layout, bar: f32) -> El {
    buttons(s, th, layout)
        .w(size::RAIL)
        .h_full()
        .fill(th.rail)
        .pt(bar + space::X1)
        .child(el().absolute(size::RAIL - 1.0, bar).w(1.0).h_full().fill(th.line))
}

/// The rail as the L frame's left leg: on the L's own material, no tint or hairline of its own,
/// its first button level with the inset's top.
pub fn chrome(s: &State, th: &Theme, layout: &Layout) -> El {
    buttons(s, th, layout).w(size::RAIL).h_full().pt(space::X2)
}

/// The rail's buttons, top to bottom, Settings at the foot.
fn buttons(s: &State, th: &Theme, layout: &Layout) -> El {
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
    let settings_on = s.sidebar.settings;
    let settings = {
        let base = el()
            .key("rail-settings")
            .role("button")
            .label("Settings")
            .expanded(settings_on)
            .focusable(true)
            .hit()
            .size(size::ICON_BUTTON, size::ICON_BUTTON)
            .center()
            .radius(radius::CONTROL);
        let base = if settings_on {
            glass::lit(th, base)
        } else {
            motion::hover(base, th.hover)
        };
        base.child(icon::icon(
            &icon::SETTINGS,
            if settings_on { th.ink } else { th.ink2 },
        ))
        .on_press(|s: &mut State| s.toggle_settings())
    };
    col()
        .key("rail")
        .pb(space::X3)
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
        // Fleet UI: the Machines screen.
        .child(crate::machines::view::rail_button(s, th))
        .child(el().grow(1.0))
        .child(settings)
}
