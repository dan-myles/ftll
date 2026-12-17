//! Filter the loaded thread titles without searching messages or changing the saved group order.

use ftll_protocol::ThreadId;
use rune::{El, Key, KeyEvent, Tx, text_input};

use super::{Pane, View, list};
use crate::app::State;
use crate::i18n::Translate;
use crate::search::view;
use crate::theme::{Theme, motion, radius, text};

impl super::Sidebar {
    pub(super) fn filtering(&self) -> bool {
        self.view == View::Threads && self.pane == Pane::Filter
    }
}

impl State {
    pub(crate) fn filter_sidebar(&mut self, tx: &mut Tx) {
        self.show_pane(Pane::Filter);
        self.sidebar.filter = Default::default();
        self.sidebar.filter_cursor = None;
        tx.focus("sidebar-filter", true);
    }
}

fn on_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    match key.key {
        Key::Escape => s.show_pane(Pane::Threads),
        Key::Up | Key::Down => {
            let index = list::index(s);
            let from = selected(s);
            let step = if key.key == Key::Down { 1 } else { -1 };
            s.sidebar.filter_cursor = index
                .step(from, step)
                .map(|id| (s.sidebar.filter.text.clone(), id));
            if let Some((_, id)) = &s.sidebar.filter_cursor {
                tx.scroll_into_view(format!("row-thread-{id}"));
            }
        }
        Key::Enter => {
            let index = list::index(s);
            let current = selected(s);
            if let Some(id) = current
                .filter(|id| index.order.contains(id))
                .or(index.order.first())
                .cloned()
            {
                s.show_pane(Pane::Threads);
                s.show_thread_pane();
                s.open_thread(id);
            }
        }
        _ => return false,
    }
    true
}

pub(super) fn field(s: &State, th: &Theme) -> El {
    let label = localized!(th, "Filter the sidebar", "Filtrar la barra lateral");
    let input = text_input(&s.sidebar.filter, th.text(view::QUERY))
        .key("sidebar-filter")
        .label(label.clone())
        .placeholder(label, th.ink2)
        .color(th.ink)
        .single_line()
        .on_edit(|s: &mut State| &mut s.sidebar.filter)
        .on_input_key(on_key);
    let close = motion::hover(
        rune::row()
            .key("filter-close")
            .role("button")
            .label(th.tr("Back to threads"))
            .hit()
            .focusable(true)
            .radius(radius::CHIP)
            .center()
            .min_h(24.)
            .child(text::line(th, "Esc", view::KEY).color(th.ink2)),
        th.hover,
    )
    .on_press(|s: &mut State| s.show_pane(Pane::Threads));
    view::field(th, input, Some(close), None).key("filter-field")
}

pub(super) fn selected(s: &State) -> Option<&ThreadId> {
    if s.sidebar.filtering()
        && let Some((query, id)) = &s.sidebar.filter_cursor
        && *query == s.sidebar.filter.text
    {
        return Some(id);
    }
    s.selected.as_ref().filter(|_| !s.projects_visible())
}
