//! Search scenes: hits from three machines in the sidebar (a title, a message, a branch, a pull
//! request), and the palette's Messages under its own rows.

use ftll_client::Update;
use ftll_protocol::{Reply, SearchField, SearchHit};

use crate::app::State;

/// Where `word` occurs in `text`, ignoring case, as marks.
fn marks(text: &str, word: &str) -> Vec<[u32; 2]> {
    let lower = text.to_lowercase();
    lower
        .match_indices(&word.to_lowercase())
        .map(|(at, w)| [at as u32, (at + w.len()) as u32])
        .collect()
}

fn hit(thread: &str, title: &str, field: SearchField, snippet: Option<&str>, machine: &str) -> SearchHit {
    SearchHit {
        thread: thread.into(),
        project: "p-ftll".into(),
        title: title.into(),
        snippet: snippet.map(Into::into),
        item: (field == SearchField::Message).then(|| "a1".into()),
        field,
        title_marks: if field == SearchField::Title {
            marks(title, "event")
        } else {
            Vec::new()
        },
        marks: snippet.map(|s| marks(s, "event")).unwrap_or_default(),
        machine: Some(machine.into()),
    }
}

/// What the commander answers for "event" across this Mac, studio and pi.
pub fn hits() -> Vec<SearchHit> {
    vec![
        hit(
            "t-unread",
            "Explain the event log",
            SearchField::Title,
            None,
            "this-mac",
        ),
        hit(
            "t-approve",
            "Run the migration on staging",
            SearchField::PullRequest,
            Some("#42 Compact the event log nightly"),
            "studio",
        ),
        hit(
            "t-fail",
            "Bump wgpu and fix the build",
            SearchField::Branch,
            Some("ftll/event-bus-cleanup"),
            "pi",
        ),
        hit(
            "t-run",
            "Stream replies into the transcript",
            SearchField::Message,
            Some("…so every event the mirror ingests updates the index in the same transaction…"),
            "studio",
        ),
    ]
}

fn fleet(s: &mut State) {
    crate::scenes::sidebar_statuses(s);
    crate::machines::scenes::with_fleet(s, crate::machines::scenes::fleet());
}

/// The sidebar's Search with hits from three machines, the second highlighted.
pub fn sidebar(s: &mut State) {
    fleet(s);
    s.sidebar.view = crate::sidebar::View::Search;
    s.sidebar.search.query = rune::TextEdit::new("event");
    s.sidebar.search.sent = "event".into();
    s.sidebar.search.pending = Some("search-1".into());
    s.apply(Update::Replied {
        request: "search-1".into(),
        reply: Reply::SearchResults {
            query: "event".into(),
            hits: hits(),
        },
    });
    s.sidebar.search.cursor = 1;
}

/// ⌘K with "event": the palette's own matches, then Messages from the commander's index.
pub fn palette(s: &mut State) {
    fleet(s);
    s.deselect();
    s.palette.open = true;
    s.palette.query = rune::TextEdit::new("event");
    s.search_ui.palette_sent = "event".into();
    s.search_ui.palette_hits = hits().into_iter().filter(|h| h.snippet.is_some()).collect();
    s.search_ui.palette_revision += 1;
    s.palette_refresh();
}
