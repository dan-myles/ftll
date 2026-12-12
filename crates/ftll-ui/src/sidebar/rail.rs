//! Inbox, Threads, Search, Machines and Settings. The same destinations
//! run across the top of the list and down a rail when the list closes.

use rune::{Current, El, Tx, col, el, row};

use super::View;
use crate::app::State;
use crate::theme::{Theme, glass, icon, motion, radius, size, space, text};

/// The Inbox count's capsule: as tall as a figure's line.
const BADGE: f32 = text::FIGURE.line_height;

fn button(th: &Theme, s: &State, view: View, glyph: &'static rune::Icon, label: String) -> El {
    // Fleet UI: the Machines screen is the place showing while it is open.
    let on = s.sidebar.view == view && !s.machines.open && !s.sidebar.settings;
    let key = match view {
        View::Inbox => "rail-inbox",
        View::Threads => "rail-threads",
        View::Search => "rail-search",
    };
    let named = toolbar(s) && view == View::Inbox;
    let mut base = if named {
        row().px(space::X2).gap(space::X2).h(size::ICON_BUTTON)
    } else {
        el().size(size::ICON_BUTTON, size::ICON_BUTTON)
    }
    .key(key)
    .role("button")
    .help(label.clone())
    .label(label)
    .focusable(true)
    .hit()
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
    let ink = if on { th.action } else { th.ink2 };
    base.child(
        row()
            .gap(space::X2)
            .center_y()
            .child(icon::icon(glyph, ink))
            .children(named.then(|| text::line(th, "Inbox", text::UI_STRONG).color(ink))),
    )
    .on_press_tx(move |s: &mut State, tx: &mut Tx| s.show_view(view, tx))
}

/// The rail, `size::RAIL` wide, from the window's top to its foot: its tint rises under the
/// titlebar band (`bar` tall), its destinations start below it, Settings sits at its foot, and
/// its hairline runs from the band down, clear of the traffic lights.
/// `inbox` is [`super::list::waiting_on_you`]: what the badge counts.
pub fn view(s: &State, th: &Theme, inbox: usize, bar: f32) -> El {
    buttons(s, th, inbox)
        .w(size::RAIL)
        .h_full()
        .fill(th.rail)
        .pt(bar + space::X1)
        .child(el().absolute(size::RAIL - 1.0, bar).w(1.0).h_full().fill(th.line))
}

fn toolbar(s: &State) -> bool {
    s.appearance.look.lookout() && !s.sidebar.closed
}

/// The same destinations remain reachable when the list folds away.
pub fn chrome(s: &State, th: &Theme, inbox: usize) -> El {
    if toolbar(s) {
        buttons(s, th, inbox)
            .w_full()
            .h(size::BAR)
            .px(space::X3)
            .fill(th.panel)
            .border_sides(glass::BOTTOM, th.line)
    } else {
        buttons(s, th, inbox).w(size::RAIL).h_full().pt(space::X2)
    }
}

fn buttons(s: &State, th: &Theme, inbox: usize) -> El {
    let across = toolbar(s);
    let waiting = inbox;
    let inbox_label = match waiting {
        0 => "Inbox".to_owned(),
        n => format!("Inbox, {n} waiting"),
    };
    // In the toolbar, measure the count with the label so both fit the selection.
    // On the narrow rail the icon keeps its usual upper-right badge.
    let inbox = button(th, s, View::Inbox, &icon::INBOX, inbox_label).children((waiting > 0).then(|| {
        let badge = if across {
            el()
        } else {
            el().pin(None, Some(-3.0), Some(-3.0), None)
        };
        badge
            .key("rail-inbox-badge")
            .h(BADGE)
            .min_w(BADGE)
            .px(space::X1)
            .radius(BADGE / 2.0)
            .fill(th.signal_mark)
            .center()
            // Motion (A1): the count rolls as things arrive and are answered.
            .child(motion::count(
                th,
                "rail-inbox-count",
                waiting,
                text::FIGURE,
                th.on_signal,
            ))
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
    (if across {
        row().center_y().gap(space::X2)
    } else {
        col().pb(space::X3).gap(space::X1).items_center()
    })
    .key("rail")
    .child(inbox)
    .children(across.then(|| el().grow(1.0)))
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
    .children((!across).then(|| el().grow(1.0)))
    .child(settings)
}
