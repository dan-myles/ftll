//! The shared mode switch and the destinations that stay available with the sidebar hidden.
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{Theme, icon, motion, size, space, text};
use ftll_design::theme::{brand, code};
use rune::{Current, El, Tx, col, el};

use super::View;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Destination {
    Construct,
    Code,
    Inbox,
    Swarms,
    Issues,
    Machines,
    Search,
    Settings,
}

use Destination::*;

const KEYS: [Destination; 7] = [Construct, Code, Swarms, Machines, Issues, Inbox, Search];

fn active(s: &State) -> Destination {
    if s.chief_visible() {
        Construct
    } else if s.sidebar.settings {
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
            View::Threads => Code,
            View::Search => Search,
        }
    }
}

fn show_code(s: &mut State, tx: &mut Tx, view: View) {
    let chief = s.chief_selected();
    s.show_thread_pane();
    if chief {
        let previous = s
            .sidebar
            .back
            .iter()
            .rev()
            .chain(s.sidebar.tabs.iter().rev())
            .find(|id| Some(*id) != s.chief_thread() && s.sidebar_thread(id).is_some())
            .cloned();
        if let Some(thread) = previous {
            s.open_thread(thread);
        } else {
            s.deselect();
        }
    }
    if view != View::Threads {
        s.sidebar.closed = false;
    }
    s.show_view(view, tx);
}

fn button(th: &Theme, key: Destination, on: bool, waiting: usize) -> El {
    let (id, glyph, name) = match key {
        Construct => ("rail-construct", None, "Construct"),
        Code => ("rail-threads", Some(&icon::rail::CODE), "Code"),
        Inbox => ("rail-inbox", Some(&icon::rail::INBOX), "Inbox"),
        Swarms => ("rail-swarms", Some(&icon::rail::SWARMS), "Swarms"),
        Issues => ("rail-issues", Some(&icon::rail::ISSUES), "Issues agents filed"),
        Machines => ("rail-machines", Some(&icon::rail::MACHINES), "Machines"),
        Search => ("rail-search", Some(&icon::rail::SEARCH), "Search"),
        Settings => ("rail-settings", Some(&icon::rail::SETTINGS), "Settings"),
    };
    let label = match (key, waiting) {
        (Inbox, 1) => localized!(th, "Inbox, 1 waiting", "Bandeja, 1 pendiente"),
        (Inbox, n) if n > 1 => localized!(th, "Inbox, {n} waiting", "Bandeja, {n} pendientes"),
        _ => th.tr(name).to_owned(),
    };
    let (fill, edge, ink) = code::selected(th);
    let base = el()
        .key(id)
        .size(code::KEY, if key == Settings { size::THREAD } else { code::KEY })
        .radius(code::KEY_RADIUS)
        .role("button")
        .help(label.clone())
        .label(label)
        .focusable(true)
        .hit()
        .center()
        .child(match glyph {
            None => brand::construct(th, size::ROW),
            Some(glyph) => {
                rune::icon(glyph, icon::RAIL).color(if on { ink } else { brand::palette(th).silver })
            }
        });
    let base = if on {
        base.fill(fill).border(1., edge).current(Current::Page)
    } else {
        motion::hover(base, th.hover)
    };
    motion::press(base)
        .children((key == Inbox && waiting > 0).then(|| {
            el().pin(None, Some(0.), Some(0.), None)
                .key("rail-inbox-badge")
                .child(motion::count(
                    th,
                    "rail-inbox-count",
                    waiting,
                    text::FIGURE,
                    th.signal,
                ))
        }))
        .on_press_tx(move |s: &mut State, tx: &mut Tx| match key {
            Construct if !s.chief_visible() => s.open_chief(),
            Construct => (),
            Code => show_code(s, tx, View::Threads),
            Inbox => show_code(s, tx, View::Inbox),
            Search => show_code(s, tx, View::Search),
            Swarms => s.toggle_swarms(),
            Issues => s.toggle_feedback(),
            Machines => s.toggle_machines(),
            Settings => s.toggle_settings(),
        })
}

pub fn view(s: &State, th: &Theme, inbox: usize, bar: f32) -> El {
    el().w(size::RAIL).h_full().pt(bar).child(chrome(s, th, inbox))
}

pub fn chrome(s: &State, th: &Theme, inbox: usize) -> El {
    let active = active(s);
    let rail = col()
        .key("rail")
        .w(code::RAIL_WIDTH)
        .py(code::GAP)
        .gap(code::GAP)
        .items_center()
        .children(KEYS.map(|key| button(th, key, key == active, inbox)))
        .child(el().w(space::X6).h(1.).fill(th.line_strong))
        .child(button(th, Settings, active == Settings, inbox));
    el().absolute(0., 0.)
        .w(size::RAIL)
        .h_full()
        .center()
        .child(code::frost(th, rail, false))
}
