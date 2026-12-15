//! Keep the destinations on one rail, with or without the list.

use crate::i18n::Translate;
use rune::{Current, El, Tx, col, el};

use super::View;
use crate::app::State;
use crate::theme::{Theme, icon, motion, radius, size, space, text};

/// The Inbox counter: as tall as a figure's line.
const BADGE: f32 = text::FIGURE.line_height;

/// Keep one highlight behind all five buttons, even on the long trip to Settings.
fn selected(s: &State, th: &Theme, top: f32) -> El {
    let x = (size::RAIL - size::ICON_BUTTON) / 2.;
    let lit = el()
        .key("rail-lit")
        .size(size::ICON_BUTTON, size::ICON_BUTTON)
        .radius(radius::PIXEL)
        .fill(th.action)
        .motion(motion::SNAP);
    if s.sidebar.settings {
        return lit.pin(Some(x), None, None, Some(space::X3));
    }
    let index = if s.machines.open {
        3
    } else if s.feedback.open {
        // Issues agents file (I1)
        4
    } else if s.swarms.open {
        // Swarms on the rail (B1)
        5
    } else {
        match s.sidebar.view {
            View::Inbox => 0,
            View::Threads => 1,
            View::Search => 2,
        }
    };
    lit.absolute(x, top + index as f32 * (size::ICON_BUTTON + space::X1))
}

fn button(th: &Theme, s: &State, view: View, glyph: &'static rune::Icon, label: String) -> El {
    // Fleet UI: the Machines screen is the place showing while it is open.
    let on = s.sidebar.view == view
        && !s.machines.open
        && !s.feedback.open
        && !s.swarms.open
        && !s.sidebar.settings;
    let key = match view {
        View::Inbox => "rail-inbox",
        View::Threads => "rail-threads",
        View::Search => "rail-search",
    };
    let mut base = el()
        .size(size::ICON_BUTTON, size::ICON_BUTTON)
        .key(key)
        .role("button")
        .help(label.clone())
        .label(label)
        .focusable(true)
        .hit()
        .center()
        .border(1., th.line_strong);
    if on {
        base = base.current(Current::Page);
    }
    let base = if on { base } else { motion::hover(base, th.hover) };
    let ink = if on { th.on_action } else { th.ink2 };
    base.child(icon::icon(glyph, ink))
        .on_press_tx(move |s: &mut State, tx: &mut Tx| s.show_view(view, tx))
}

/// The rail, `size::RAIL` wide, from the window's top to its foot: its tint rises under the
/// titlebar band (`bar` tall), its destinations start below it, Settings sits at its foot, and
/// its hairline runs from the band down, clear of the traffic lights.
/// `inbox` is [`super::list::waiting_on_you`]: what the badge counts.
pub fn view(s: &State, th: &Theme, inbox: usize, bar: f32) -> El {
    buttons(s, th, inbox, bar + space::X1)
        .w(size::RAIL)
        .h_full()
        .fill(th.rail)
        .child(el().absolute(size::RAIL - 1.0, bar).w(1.0).h_full().fill(th.line))
}

/// The same destinations remain reachable when the list folds away.
pub fn chrome(s: &State, th: &Theme, inbox: usize) -> El {
    buttons(s, th, inbox, space::X2)
        .w(size::RAIL)
        .h_full()
        .border_sides(crate::theme::glass::RIGHT, th.line)
}

fn buttons(s: &State, th: &Theme, inbox: usize, top: f32) -> El {
    let waiting = inbox;
    let inbox_label = match waiting {
        0 => th.tr("Inbox").to_owned(),
        1 => localized!(th, "Inbox, 1 waiting", "Bandeja, 1 pendiente"),
        n => localized!(th, "Inbox, {n} waiting", "Bandeja, {n} pendientes"),
    };
    let inbox = button(th, s, View::Inbox, &icon::INBOX, inbox_label).children((waiting > 0).then(|| {
        el().pin(None, Some(-3.0), Some(-3.0), None)
            .key("rail-inbox-badge")
            .h(BADGE)
            .min_w(BADGE)
            .px(space::X1)
            .radius(radius::CONTROL)
            .fill(th.signal_mark)
            .center()
            // Motion (A1): the count rolls as things arrive and are answered.
            .child(motion::count(
                th,
                "rail-inbox-count",
                waiting,
                text::READING,
                th.on_signal,
            ))
    }));
    let settings_on = s.sidebar.settings;
    let settings = {
        let base = el()
            .key("rail-settings")
            .role("button")
            .label(th.tr("Settings"))
            .help(th.tr("Settings"))
            .expanded(settings_on)
            .focusable(true)
            .hit()
            .size(size::ICON_BUTTON, size::ICON_BUTTON)
            .center()
            .border(1., th.line_strong);
        let base = if settings_on {
            base
        } else {
            motion::hover(base, th.hover)
        };
        base.child(icon::icon(
            &icon::SETTINGS,
            if settings_on { th.on_action } else { th.ink2 },
        ))
        .on_press(|s: &mut State| s.toggle_settings())
    };
    col()
        .pt(top)
        .pb(space::X3)
        .gap(space::X1)
        .items_center()
        .key("rail")
        .child(selected(s, th, top))
        .child(inbox)
        .child(button(
            th,
            s,
            View::Threads,
            &icon::MESSAGES_SQUARE,
            th.tr("Threads").into(),
        ))
        .child(button(th, s, View::Search, &icon::SEARCH, th.tr("Search").into()))
        // Fleet UI: the Machines screen.
        .child(crate::machines::view::rail_button(s, th))
        // Issues agents file (I1): the Issues screen.
        .child(crate::feedback::view::rail_button(s, th))
        // Swarms on the rail (B1): every swarm, and how to start one.
        .child(crate::swarms::view::rail_button(s, th))
        .child(el().grow(1.0))
        .child(settings)
}
