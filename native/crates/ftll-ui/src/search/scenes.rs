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

/// The pull returned by the index open beside the results that led to it.
pub fn pull(s: &mut State) {
    sidebar(s);
    s.open_search_result();
    let mut page = crate::pulls::scenes::page();
    page.row.number = 42;
    page.row.title = "Compact the event log nightly".into();
    page.row.head = "ftll/compact-log".into();
    page.url = "https://github.com/o/ftll/pull/42".into();
    page.body =
        "Compact the event log after the nightly backup. Keep the latest checkpoint and all events after it."
            .into();
    page.remarks.clear();
    s.pulls.rows = vec![page.row.clone()];
    s.pulls.page = Some(page);
    s.pulls.listed = true;
    s.notice = None;
}

/// The message reached from fleet search, with the other hits still visible.
pub fn message(s: &mut State) {
    use crate::thread::scenes::{Script, reply, user};
    use ftll_protocol::{ItemStatus, RunStatus};

    sidebar(s);
    let hit = &mut s.sidebar.search.hits[3];
    hit.thread = "t-stream".into();
    let mut script = Script::default();
    script.run("r1", RunStatus::Completed)
        .item("u1", ItemStatus::Completed, user("How does the mirror keep up with incoming changes?"))
        .item("a1", ItemStatus::Completed, reply("Every event the mirror ingests updates the index in the same transaction. The next read sees both changes together."))
        .item("a2", ItemStatus::Completed, reply("```rust
apply_event(tx, delta)?;
update_index(tx, thread)?;
```"))
        .item("a3", ItemStatus::Completed, reply("That also makes replay safe. A failed write rolls back both operations."))
        .apply(s, "Stream replies into the transcript");
    s.sidebar.search.cursor = 3;
    s.open_search_result();
}
