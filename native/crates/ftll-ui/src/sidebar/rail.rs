//! The rail stays put when the thread list folds away.
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{Theme, glass, icon, motion, radius, size, space, text};
use rune::{Current, El, Tx, col, el};

use super::View;

const KEY: f32 = 36.;
const GAP: f32 = 6.;
const TOP: f32 = 10.;
const FOOT: f32 = 14.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Destination {
    Inbox,
    Threads,
    Swarms,
    Issues,
    Machines,
    Search,
    Settings,
}

use Destination::*;

const KEYS: [Destination; 6] = [Inbox, Threads, Swarms, Issues, Machines, Search];

fn active(s: &State) -> Destination {
    if s.sidebar.settings {
        Settings
    } else if s.machines.open {
        Machines
    } else if s.feedback.open {
        Issues
    } else if s.swarms.open {
        Swarms
    } else {
        match s.sidebar.view {
            View::Inbox => Inbox,
            View::Threads => Threads,
            View::Search => Search,
        }
    }
}

fn button(th: &Theme, key: Destination, on: bool, waiting: usize) -> El {
    let (id, glyph, name) = match key {
        Inbox => ("rail-inbox", &icon::rail::INBOX, "Inbox"),
        Threads => ("rail-threads", &icon::rail::THREADS, "Threads"),
        Swarms => ("rail-swarms", &icon::rail::SWARMS, "Swarms"),
        Issues => ("rail-issues", &icon::rail::ISSUES, "Issues agents filed"),
        Machines => ("rail-machines", &icon::rail::MACHINES, "Machines"),
        Search => ("rail-search", &icon::rail::SEARCH, "Search"),
        Settings => ("rail-settings", &icon::rail::SETTINGS, "Settings"),
    };
    let label = match (key, waiting) {
        (Inbox, 1) => localized!(th, "Inbox, 1 waiting", "Bandeja, 1 pendiente"),
        (Inbox, n) if n > 1 => localized!(th, "Inbox, {n} waiting", "Bandeja, {n} pendientes"),
        _ => th.tr(name).to_owned(),
    };
    let base = el()
        .key(id)
        .size(KEY, KEY)
        .radius(radius::CONTROL)
        .role("button")
        .help(label.clone())
        .label(label)
        .focusable(true)
        .hit()
        .center()
        .child(rune::icon(glyph, icon::RAIL).color(if on { th.on_action } else { th.ink3 }));
    let base = if on { base } else { motion::hover(base, th.hover) };
    let base = match key {
        Inbox | Threads | Search if on => base.current(Current::Page),
        Inbox | Threads | Search => base,
        _ => base.expanded(on),
    };
    let base = motion::press(base);
    base.children((key == Inbox && waiting > 0).then(|| {
        el().pin(None, Some(-3.), Some(-3.), None)
            .key("rail-inbox-badge")
            .h(text::FIGURE.line_height)
            .min_w(text::FIGURE.line_height)
            .px(space::X1)
            .radius(radius::CONTROL)
            .fill(ftll_design::theme::brand::palette(th).signal_fill)
            .center()
            .child(motion::count(
                th,
                "rail-inbox-count",
                waiting,
                text::READING,
                th.on_signal,
            ))
    }))
    .on_press_tx(move |s: &mut State, tx: &mut Tx| match key {
        Inbox => s.show_view(View::Inbox, tx),
        Threads => s.show_view(View::Threads, tx),
        Search => s.show_view(View::Search, tx),
        Swarms => s.toggle_swarms(),
        Issues => s.toggle_feedback(),
        Machines => s.toggle_machines(),
        Settings => s.toggle_settings(),
    })
}

pub fn view(s: &State, th: &Theme, inbox: usize, bar: f32) -> El {
    buttons(s, th, inbox, bar + TOP)
        .fill(th.rail)
        .child(el().absolute(size::RAIL - 1., bar).w(1.).h_full().fill(th.line))
}

pub fn chrome(s: &State, th: &Theme, inbox: usize) -> El {
    buttons(s, th, inbox, TOP).border_sides(glass::RIGHT, th.line)
}

fn buttons(s: &State, th: &Theme, inbox: usize, top: f32) -> El {
    let active = active(s);
    let x = (size::RAIL - KEY) / 2.;
    // One highlight travels behind the keys, including the separate Settings key at the foot.
    let lit = el()
        .key("rail-lit")
        .size(KEY, KEY)
        .radius(radius::CONTROL)
        .fill(th.action)
        .motion(motion::SNAP);
    let lit = match KEYS.iter().position(|k| *k == active) {
        Some(i) => lit.absolute(x, top + i as f32 * (KEY + GAP)),
        None => lit.pin(Some(x), None, None, Some(FOOT)),
    };
    col()
        .key("rail")
        .w(size::RAIL)
        .h_full()
        .pt(top)
        .pb(FOOT)
        .gap(GAP)
        .items_center()
        .child(lit)
        .children(KEYS.map(|key| button(th, key, key == active, inbox)))
        .child(el().grow(1.))
        .child(button(th, Settings, active == Settings, inbox))
}
