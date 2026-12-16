//! Thread search: the field at the top of the sidebar, results from the daemon's full-text index,
//! and keys to move through them. Until the daemon answers a query, title matches the client
//! already has stand in, so typing never waits on the network.

use std::borrow::Cow;

use crate::i18n::Translate;
use ftll_protocol::{Command, RequestId, SearchHit, Shelf};
use rune::{El, Key, KeyEvent, Tx, col, row, text_input};

use crate::app::State;
use crate::search::view;
use crate::theme::{Theme, icon, motion, text};
use ftll_design::theme::brand;

pub const RESULT_LIMIT: u32 = 50;

#[derive(Debug, Default)]
pub struct Search {
    pub query: rune::TextEdit,
    /// The query last sent, and the request answering it.
    pub sent: String,
    pub pending: Option<RequestId>,
    pub failed: bool,
    /// The query `hits` answer.
    pub answered: String,
    pub hits: Vec<SearchHit>,
    /// The highlighted result.
    pub cursor: usize,
    /// This window's search channel: a newer search on it stops the daemon's older one.
    pub channel: Option<String>,
    /// Searches opened in this window. Never persisted or sent with preferences.
    pub recent: Vec<String>,
}

impl Search {
    pub fn active(&self) -> bool {
        !self.query.text.trim().is_empty()
    }
}

/// The results to show for the current query.
pub fn results(s: &State) -> Cow<'_, [SearchHit]> {
    let search = &s.sidebar.search;
    let query = search.query.text.trim();
    if search.answered == query {
        return Cow::Borrowed(&search.hits);
    }
    let needle = query.to_lowercase();
    let mut indexed = crate::palette::matching_titles(s, None, &needle);
    let mut scan = s
        .store
        .shell
        .threads
        .iter()
        .filter(|t| t.sidebar.shelf != Shelf::Archived && t.title.to_lowercase().contains(&needle));
    let titles = std::iter::from_fn(|| match &mut indexed {
        Some(matches) => matches.next(),
        None => scan.next(),
    });
    Cow::Owned(
        titles
            .take(RESULT_LIMIT as usize)
            .map(|t| SearchHit {
                thread: t.id.clone(),
                project: t.project.clone(),
                title: t.title.clone(),
                snippet: None,
                item: None,
                field: Default::default(),
                marks: Vec::new(),
                machine: t.machine.clone(),
                title_marks: Vec::new(),
            })
            .collect(),
    )
}

/// Sends the query when it changed since the last one sent. True when the state changed.
pub fn poll(s: &mut State) -> bool {
    let query = s.sidebar.search.query.text.trim().to_owned();
    if query == s.sidebar.search.sent {
        return false;
    }
    s.sidebar.search.sent.clone_from(&query);
    s.sidebar.search.cursor = 0;
    s.sidebar.search.failed = false;
    if query.is_empty() {
        s.sidebar.search.pending = None;
        s.sidebar.search.answered.clear();
        s.sidebar.search.hits.clear();
        return true;
    }
    let channel = s
        .sidebar
        .search
        .channel
        .get_or_insert_with(|| ftll_client::new_request_id().0)
        .clone();
    s.sidebar.search.pending = s.outbox.as_ref().map(|outbox| {
        outbox.send(Command::ThreadSearch {
            query,
            limit: RESULT_LIMIT,
            channel: Some(channel),
        })
    });
    true
}

impl State {
    pub fn open_search_result(&mut self) {
        self.open_search_row(self.sidebar.search.cursor, None);
    }

    fn open_search_row(&mut self, index: usize, expected: Option<&SearchHit>) {
        let Some(hit) = results(self).get(index).cloned() else {
            return;
        };
        if expected.is_some_and(|pressed| pressed != &hit) {
            return;
        }
        let search = &mut self.sidebar.search;
        search.cursor = index;
        let query = search.query.text.trim();
        if !query.is_empty() && query.len() <= 256 {
            search.recent.retain(|previous| previous != query);
            search.recent.insert(0, query.to_owned());
            search.recent.truncate(5);
        }
        self.open_hit(&hit);
    }

    pub fn clear_search(&mut self) {
        let search = &mut self.sidebar.search;
        *search = Search {
            channel: search.channel.take(),
            recent: std::mem::take(&mut search.recent),
            ..Search::default()
        };
    }

    pub fn move_search_cursor(&mut self, step: isize) {
        let last = results(self).len().saturating_sub(1);
        let cursor = &mut self.sidebar.search.cursor;
        *cursor = cursor.saturating_add_signed(step).min(last);
    }
}

fn on_key(s: &mut State, key: &KeyEvent, tx: &mut Tx) -> bool {
    match key.key {
        Key::Down | Key::Up => {
            s.move_search_cursor(if key.key == Key::Down { 1 } else { -1 });
            if let Some(hit) = results(s).get(s.sidebar.search.cursor) {
                tx.scroll_into_view(format!("hit-{}", hit.thread));
            }
        }
        Key::Enter => s.open_search_result(),
        Key::Escape => s.clear_search(),
        _ => return false,
    }
    true
}

pub fn field(s: &State, th: &Theme) -> El {
    let edit = &s.sidebar.search.query;
    let input = text_input(edit, th.text(view::QUERY))
        .key("sidebar-search")
        .label(th.tr("Search threads"))
        .placeholder(th.tr("Search"), th.ink3)
        .color(th.ink)
        .single_line()
        .on_edit(|s: &mut State| &mut s.sidebar.search.query)
        .on_input_key(on_key);
    let hint = if edit.text.is_empty() {
        s.keys.label("view.search")
    } else {
        Some("Esc".into())
    };
    view::field(
        th,
        input,
        crate::search::clear_button(th, "sidebar-search", edit, State::clear_search),
        hint.as_deref(),
    )
}

fn recent(s: &State, th: &Theme, list: El) -> El {
    let recent = &s.sidebar.search.recent;
    if recent.is_empty() {
        return list;
    }
    list.child(view::heading(th, th.tr("Recent")))
        .children(recent.iter().enumerate().map(|(i, query)| {
            let query = query.clone();
            motion::hover(
                row()
                    .key(format!("search-recent-{i}"))
                    .role("button")
                    .label(query.clone())
                    .w_full()
                    .center_y()
                    .px(11.)
                    .py(10.)
                    .gap(9.)
                    .radius(brand::RADIUS_CARD)
                    .child(rune::icon(&icon::CLOCK, icon::SIZE).color(th.ink3))
                    .child(text::clipped(th, &query, view::TITLE).color(th.ink).shrink()),
                th.hover,
            )
            .on_press_tx(move |s: &mut State, tx: &mut Tx| {
                s.sidebar.search.query = rune::TextEdit::new(&query);
                tx.focus("sidebar-search", false);
            })
        }))
}

pub fn view(s: &State, th: &Theme) -> El {
    let search = &s.sidebar.search;
    let mut list = col()
        .key("search-results")
        .w_full()
        .child(view::heading(th, th.tr("Across all machines")));
    if !search.active() {
        return recent(
            s,
            th,
            list.child(
                text::para(
                    th,
                    th.tr("Search thread titles and what was said in them."),
                    view::TITLE,
                )
                .key("search-hint")
                .color(th.ink3)
                .px(11.)
                .py(10.),
            ),
        );
    }
    let results = results(s);
    if results.is_empty() {
        let (key, title, detail) = if search.pending.is_some() {
            (
                "search-pending",
                th.tr("Searching…"),
                th.tr("Waiting for results"),
            )
        } else if search.failed {
            (
                "search-failed",
                th.tr("Couldn’t search messages."),
                th.tr("Check your connection and try again."),
            )
        } else {
            (
                "search-empty",
                th.tr("No results"),
                th.tr("Try a shorter search."),
            )
        };
        list = list.child(motion::screen(view::summary(th, title, detail).key(key)));
        return if search.pending.is_some() {
            list
        } else {
            recent(s, th, list)
        };
    }
    for (index, hit) in results.iter().enumerate() {
        let item = view::hit_row(s, th, hit, index == search.cursor);
        let hit = hit.clone();
        let item = item.on_press(move |s: &mut State| s.open_search_row(index, Some(&hit)));
        list = list.child(motion::screen(item));
    }
    list
}
