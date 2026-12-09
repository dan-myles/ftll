//! Thread search: the field at the top of the sidebar, results from the daemon's full-text index,
//! and keys to move through them. Until the daemon answers a query, title matches the client
//! already has stand in, so typing never waits on the network.

use ftll_protocol::{Command, RequestId, SearchHit, Shelf};
use rune::tok::{radius, type_};
use rune::{El, Key, KeyEvent, Tx, col, icon, row, text, text_input};
use rune_kit::glyphs;

use crate::app::State;
use crate::theme::Palette;

pub const RESULT_LIMIT: u32 = 50;

#[derive(Debug, Default)]
pub struct Search {
    pub query: rune::TextEdit,
    /// The query last sent, and the request answering it.
    pub sent: String,
    pub pending: Option<RequestId>,
    /// The query `hits` answer.
    pub answered: String,
    pub hits: Vec<SearchHit>,
    /// The highlighted result.
    pub cursor: usize,
    /// This window's search channel: a newer search on it stops the daemon's older one.
    pub channel: Option<String>,
}

impl Search {
    pub fn active(&self) -> bool {
        !self.query.text.trim().is_empty()
    }
}

/// The results to show for the current query.
pub fn results(s: &State) -> Vec<SearchHit> {
    let search = &s.sidebar.search;
    let query = search.query.text.trim();
    if search.answered == query {
        return search.hits.clone();
    }
    let needle = query.to_lowercase();
    s.store
        .shell
        .threads
        .iter()
        .filter(|t| t.sidebar.shelf != Shelf::Archived && t.title.to_lowercase().contains(&needle))
        .take(RESULT_LIMIT as usize)
        .map(|t| SearchHit {
            thread: t.id.clone(),
            project: t.project.clone(),
            title: t.title.clone(),
            snippet: None,
            item: None,
        })
        .collect()
}

/// Sends the query when it changed since the last one sent. True when the state changed.
pub fn poll(s: &mut State) -> bool {
    let query = s.sidebar.search.query.text.trim().to_owned();
    if query == s.sidebar.search.sent {
        return false;
    }
    s.sidebar.search.sent.clone_from(&query);
    s.sidebar.search.cursor = 0;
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
        let hit = results(self).into_iter().nth(self.sidebar.search.cursor);
        if let Some(hit) = hit {
            self.clear_search();
            self.open_thread(hit.thread);
        }
    }

    pub fn clear_search(&mut self) {
        self.sidebar.search.query = rune::TextEdit::default();
    }

    pub fn move_search_cursor(&mut self, step: isize) {
        let last = results(self).len().saturating_sub(1);
        let cursor = &mut self.sidebar.search.cursor;
        *cursor = cursor.saturating_add_signed(step).min(last);
    }
}

fn on_key(s: &mut State, key: &KeyEvent, _: &mut Tx) -> bool {
    match key.key {
        Key::Down => s.move_search_cursor(1),
        Key::Up => s.move_search_cursor(-1),
        Key::Enter => s.open_search_result(),
        Key::Escape => s.clear_search(),
        _ => return false,
    }
    true
}

pub fn field(s: &State, p: &Palette) -> El {
    row()
        .w_full()
        .h(30.0)
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(radius::SM)
        .fill(p.card)
        .child(icon(&glyphs::SEARCH, 13.0).color(p.muted))
        .child(
            text_input(&s.sidebar.search.query, type_::BODY)
                .key("sidebar-search")
                .label("Search threads")
                .placeholder("Search threads", p.muted)
                .color(p.text)
                .single_line()
                .grow(1.0)
                .on_edit(|s: &mut State| &mut s.sidebar.search.query)
                .on_input_key(on_key),
        )
}

pub fn view(s: &State, p: &Palette) -> El {
    let results = results(s);
    let mut list = col().key("search-results").w_full().gap(1.0);
    if results.is_empty() {
        let waiting = s.sidebar.search.pending.is_some();
        list = list.child(
            text(if waiting {
                "Searching…"
            } else {
                "No threads match."
            })
            .key("search-empty")
            .font(type_::BODY)
            .color(p.muted),
        );
    }
    for (index, hit) in results.iter().enumerate() {
        let current = index == s.sidebar.search.cursor;
        let project = s
            .store
            .shell
            .projects
            .iter()
            .find(|p| p.id == hit.project)
            .map(|p| p.name.clone())
            .unwrap_or_default();
        let open = hit.thread.clone();
        list = list.child(
            col()
                .key(format!("hit-{}", hit.thread))
                .role("option")
                .label(hit.title.clone())
                .focusable(true)
                .w_full()
                .px(8.0)
                .py(5.0)
                .gap(2.0)
                .radius(radius::SM)
                .fill(if current { p.card } else { p.sidebar })
                .hover_fill(p.hover)
                .on_press(move |s: &mut State| {
                    s.clear_search();
                    s.open_thread(open.clone());
                })
                .child(
                    row()
                        .w_full()
                        .gap(6.0)
                        .child(
                            text(hit.title.clone())
                                .font(type_::BODY)
                                .color(p.text)
                                .grow(1.0)
                                .truncate(),
                        )
                        .child(text(project).font(type_::LABEL).color(p.muted).nowrap()),
                )
                .children(
                    hit.snippet
                        .clone()
                        .map(|snippet| text(snippet).font(type_::LABEL).color(p.muted).truncate()),
                ),
        );
    }
    list
}
