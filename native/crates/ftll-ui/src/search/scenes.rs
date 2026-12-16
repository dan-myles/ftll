//! Search scenes: hits from three machines in the sidebar (a title, a message, a branch, a pull
//! request), and the palette's Messages under its own rows.

use ftll_client::Update;
use ftll_protocol::{ItemStatus, Reply, RunStatus, SearchField, SearchHit};

use crate::app::State;
use crate::thread::scenes::{Script, reply, user};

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
    let mut fleet = crate::machines::scenes::fleet();
    for machine in &mut fleet.machines {
        match machine.machine.id.as_str() {
            "this-mac" => machine.machine.label = Some("This Mac".into()),
            "pi" => machine.machine.label = Some("forge".into()),
            _ => {}
        }
    }
    crate::machines::scenes::with_fleet(s, fleet);
}

pub(crate) fn background(s: &mut State) {
    use crate::thread::scenes::tool;
    Script::default()
        .run("r1", RunStatus::Completed)
        .item(
            "u1",
            ItemStatus::Completed,
            user("Keep the cursor in view when the diff changes."),
        )
        .item(
            "read",
            ItemStatus::Completed,
            tool(
                "Read",
                serde_json::json!({"path": "native/crates/ftll-ui/src/git/panel.rs"}),
                "128 lines",
            ),
        )
        .item(
            "a1",
            ItemStatus::Completed,
            reply("Both panes now follow the same line. I’ll check the behavior at narrow widths."),
        )
        .apply(s, "Port the diff view");
    let now = s.sidebar.now();
    if let Some(row) = s
        .store
        .shell
        .threads
        .iter_mut()
        .find(|t| t.id.as_str() == "t-sqlite")
    {
        row.title = "Explain the event log".into();
        row.updated_at = now - 2 * 60_000;
        row.machine = Some("this-mac".into());
    }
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
    background(s);
    s.palette.open = true;
    s.palette.query = rune::TextEdit::new("event");
    s.search_ui.palette_sent = "event".into();
    let mut hits = hits();
    hits[0].thread = "t-sqlite".into();
    for (hit, minutes) in hits[1..].iter().zip([8, 120, 180]) {
        let mut thread = crate::scenes::thread(
            hit.thread.as_str(),
            hit.project.as_str(),
            &hit.title,
            ftll_protocol::ThreadStatus::Idle,
        );
        thread.updated_at = s.sidebar.now() - minutes * 60_000;
        thread.machine.clone_from(&hit.machine);
        s.store.shell.threads.push(thread);
    }
    s.search_ui.palette_pending = Some("palette-1".into());
    s.apply(Update::Replied {
        request: "palette-1".into(),
        reply: Reply::SearchResults {
            query: "event".into(),
            hits,
        },
    });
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
    page.body = "Roll up completed sessions once a day and keep the latest event for each thread. Active sessions stay in the log.".into();
    page.checks = [
        "lint",
        "format",
        "store",
        "mirror",
        "migration",
        "replay",
        "release",
        "desktop",
    ]
    .into_iter()
    .map(|name| ftll_protocol::pulls::Check {
        summary: None,
        started: None,
        completed: None,
        name: name.into(),
        outcome: ftll_protocol::pulls::CheckOutcome::Passed,
        url: None,
    })
    .collect();
    page.files = [
        ("store/src/events.rs", 48, 12),
        ("store/src/compact.rs", 20, 3),
        ("store/tests/it/events.rs", 38, 0),
    ]
    .into_iter()
    .map(|(path, additions, deletions)| ftll_protocol::pulls::File {
        path: path.into(),
        change: ftll_protocol::git::FileChange::Modified,
        additions,
        deletions,
    })
    .collect();
    s.pulls.viewing = Some("search-pr".into());
    s.apply(Update::Replied {
        request: "search-pr".into(),
        reply: Reply::Pulls(ftll_protocol::pulls::Reply::View { view: Box::new(page) }),
    });
}

/// The message reached from fleet search, with the other hits still visible.
pub fn message(s: &mut State) {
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
        .run("r2", RunStatus::Completed)
        .item("u2", ItemStatus::Completed, user("What happens if the same event arrives twice?"))
        .item("a4", ItemStatus::Completed, reply("The mirror checks the event sequence and skips duplicates."))
        .apply(s, "Stream replies into the transcript");
    s.sidebar.search.cursor = 3;
    s.open_search_result();
}
