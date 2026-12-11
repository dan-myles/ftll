//! Full-text search over thread titles, branches, pull requests and messages, in SQLite FTS5.
//!
//! The index is a projection like the others: [`index`] runs inside an [`crate::Append`]'s
//! transaction, so it is never ahead of or behind the log. A message is indexed once, when it
//! stops streaming, so deltas never touch it.

use std::collections::HashMap;

use ftll_protocol::{
    Event, ItemStatus, ProjectId, SearchField, SearchHit, Thread, ThreadId, ThreadPr, TurnItem, TurnItemBody,
    TurnItemId,
};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::{Result, Store};

/// Message matches scored per search, newest first. Bounds the work a common word costs.
const CANDIDATES: u32 = 1000;
/// Title, branch and pull request matches scored per search, newest named first.
const TITLE_CANDIDATES: u32 = 500;

fn put_message(tx: &Transaction<'_>, thread: &str, item: &str, text: &str) -> Result<()> {
    let id: i64 = tx.query_row(
        "INSERT INTO search_docs (thread, item, archived) VALUES (?1, ?2, (
            SELECT COALESCE(json_extract(json, '$.sidebar.shelf.shelf'), 'active') = 'archived'
            FROM threads WHERE id = ?1))
         ON CONFLICT (thread, item) DO UPDATE SET thread = excluded.thread
         RETURNING id",
        params![thread, item],
        |row| row.get(0),
    )?;
    tx.execute("DELETE FROM search WHERE rowid = ?1", [id])?;
    tx.execute(
        "INSERT INTO search (rowid, text) VALUES (?1, ?2)",
        params![id, text],
    )?;
    Ok(())
}

/// A folder's last component: a worktree's folder is named for its branch.
fn folder_name(path: &str) -> &str {
    path.trim_end_matches('/').rsplit('/').next().unwrap_or_default()
}

/// The branch column: the worktree's folder and the pull request's head.
fn branch_text(workspace: Option<&ftll_protocol::Workspace>, pr: Option<&ThreadPr>) -> String {
    let folder = workspace
        .filter(|w| w.worktree)
        .map_or("", |w| folder_name(&w.path));
    let head = pr.map_or("", |pr| pr.head.as_str());
    format!("{folder} {head}").trim().to_owned()
}

fn pr_text(pr: Option<&ThreadPr>) -> String {
    pr.map(|pr| format!("#{} {}", pr.number, pr.title).trim().to_owned())
        .unwrap_or_default()
}

fn put_thread(tx: &Transaction<'_>, thread: &Thread) -> Result<()> {
    tx.execute(
        "DELETE FROM search_titles WHERE thread = ?1",
        [thread.id.as_str()],
    )?;
    tx.execute(
        "INSERT INTO search_titles (thread, title, branch, pr, archived) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            thread.id.as_str(),
            thread.title,
            branch_text(thread.workspace.as_deref(), thread.pr.as_ref()),
            pr_text(thread.pr.as_ref()),
            thread.sidebar.shelf == ftll_protocol::Shelf::Archived,
        ],
    )?;
    Ok(())
}

/// The thread as projected before this event, for changes that name only part of it.
fn projected(tx: &Transaction<'_>, thread: &ThreadId) -> Result<Option<Thread>> {
    let json: Option<String> = tx
        .query_row(
            "SELECT json FROM threads WHERE id = ?1",
            [thread.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    Ok(json.map(|json| serde_json::from_str(&json)).transpose()?)
}

fn message_text(item: &TurnItem) -> Option<&str> {
    if item.status == ItemStatus::Running {
        return None;
    }
    match &item.body {
        TurnItemBody::UserMessage { text, .. } | TurnItemBody::AssistantMessage { text, .. } => Some(text)
            .filter(|text| !text.trim().is_empty())
            .map(String::as_str),
        _ => None,
    }
}

/// Keeps the index in step with `event`. Runs before the projections take it.
pub fn index(tx: &Transaction<'_>, event: &Event) -> Result<()> {
    match event {
        Event::ThreadCreated { thread } => put_thread(tx, thread),
        Event::ThreadRenamed { thread, title } | Event::ThreadTitled { thread, title } => {
            tx.execute(
                "UPDATE search_titles SET title = ?2 WHERE thread = ?1",
                params![thread.as_str(), title],
            )?;
            Ok(())
        }
        // Thread extras (U4): a pull request names the branch and its own number and title.
        Event::ThreadPrLinked { thread, pr } | Event::ThreadPrUpdated { thread, pr } => {
            match projected(tx, thread)? {
                Some(mut known) => {
                    known.pr = Some(pr.clone());
                    put_thread(tx, &known)
                }
                None => Ok(()),
            }
        }
        Event::ThreadPrUnlinked { thread } => match projected(tx, thread)? {
            Some(mut known) => {
                known.pr = None;
                put_thread(tx, &known)
            }
            None => Ok(()),
        },
        Event::ThreadPlaced { thread, place } => {
            // Archived threads' messages are skipped while candidates are gathered, so they never
            // crowd out threads that can be shown.
            let archived = place.shelf == ftll_protocol::Shelf::Archived;
            tx.execute(
                "UPDATE search_docs SET archived = ?2 WHERE thread = ?1",
                params![thread.as_str(), archived],
            )?;
            tx.execute(
                "UPDATE search_titles SET archived = ?2 WHERE thread = ?1",
                params![thread.as_str(), archived],
            )?;
            Ok(())
        }
        Event::ItemUpserted { item } => match message_text(item) {
            Some(text) => put_message(tx, item.thread.as_str(), item.id.as_str(), text),
            None => Ok(()),
        },
        Event::ThreadDeleted { thread } => {
            tx.execute(
                "DELETE FROM search WHERE rowid IN (SELECT id FROM search_docs WHERE thread = ?1)",
                [thread.as_str()],
            )?;
            tx.execute("DELETE FROM search_docs WHERE thread = ?1", [thread.as_str()])?;
            tx.execute("DELETE FROM search_titles WHERE thread = ?1", [thread.as_str()])?;
            Ok(())
        }
        _ => Ok(()),
    }
}

// Thread transfer (H9)
/// Indexes a thread that arrived whole, once its rows are written: searchable here as it was
/// where it came from.
pub(crate) fn index_imported(
    tx: &Transaction<'_>,
    thread: &Thread,
    items: &[ftll_protocol::TurnItem],
) -> Result<()> {
    put_thread(tx, thread)?;
    for item in items {
        if let Some(text) = message_text(item) {
            put_message(tx, item.thread.as_str(), item.id.as_str(), text)?;
        }
    }
    Ok(())
}

/// The words of `query`, as FTS5 splits it.
fn query_words(query: &str) -> Vec<&str> {
    query
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|word| !word.is_empty())
        .collect()
}

/// `query` as an FTS5 expression: every word must appear, the last as a prefix so results follow
/// typing. Quoting each word keeps FTS5 syntax (`AND`, `*`, `:`) in user input literal.
pub fn fts_query(query: &str) -> Option<String> {
    let words: Vec<String> = query_words(query)
        .into_iter()
        .map(|word| format!("\"{word}\""))
        .collect();
    let (last, rest) = words.split_last()?;
    let mut expression = rest.join(" ");
    if !expression.is_empty() {
        expression.push(' ');
    }
    expression.push_str(last);
    expression.push('*');
    Some(expression)
}

/// Where `query`'s words occur in `text` as whole words (the last also as a word's start), as
/// byte ranges, ignoring case: what FTS5 matched, found again in the text without asking it
/// (FTS5 also folds diacritics; a word that differs only in them goes unmarked).
pub fn marks_in(text: &str, query: &str) -> Vec<[u32; 2]> {
    let words: Vec<String> = query_words(query).iter().map(|w| w.to_lowercase()).collect();
    let Some((last, rest)) = words.split_last() else {
        return Vec::new();
    };
    let mut marks = Vec::new();
    let mut start = None;
    let ends = text.char_indices().map(Some).chain(std::iter::once(None));
    for next in ends {
        let word_char = next.is_some_and(|(_, c)| c.is_alphanumeric() || c == '_');
        match (start, word_char) {
            (None, true) => start = next.map(|(at, _)| at),
            (Some(from), false) => {
                let to = next.map_or(text.len(), |(at, _)| at);
                let token = text[from..to].to_lowercase();
                // The whole word, as FTS5 marks a prefix match.
                if rest.contains(&token) || token.starts_with(last.as_str()) {
                    marks.push([from, to].map(|at| u32::try_from(at).unwrap_or(u32::MAX)));
                }
                start = None;
            }
            _ => {}
        }
    }
    marks
}

/// Up to `around` words either side of the first mark in `text`, with `…` where it was cut, and
/// the marks moved to match.
fn excerpt(text: &str, marks: &[[u32; 2]], around: usize) -> (String, Vec<[u32; 2]>) {
    let Some(first) = marks.first().map(|[a, _]| *a as usize) else {
        let cut: String = text
            .split_whitespace()
            .take(around * 2)
            .collect::<Vec<_>>()
            .join(" ");
        return (cut, Vec::new());
    };
    // Word starts, by whitespace, so the excerpt begins and ends on whole words.
    let starts: Vec<usize> = std::iter::once(0)
        .chain(
            text.char_indices()
                .zip(text.chars().skip(1))
                .filter(|((_, c), next)| c.is_whitespace() && !next.is_whitespace())
                .map(|((at, c), _)| at + c.len_utf8()),
        )
        .collect();
    let at = starts.iter().rposition(|&s| s <= first).unwrap_or(0);
    let from = starts[at.saturating_sub(around / 2)];
    let to = starts.get(at + around + 1).map_or(text.len(), |&s| s);
    let body = text[from..to].trim_end();
    let mut out = String::new();
    if from > 0 {
        out.push('…');
    }
    let shift = out.len() as i64 - from as i64;
    out.push_str(body);
    if from + body.len() < text.trim_end().len() {
        out.push('…');
    }
    let end = (from + body.len()) as u32;
    let moved = marks
        .iter()
        .filter(|[a, b]| *a as usize >= from && *b <= end)
        .map(|[a, b]| [(*a as i64 + shift) as u32, (*b as i64 + shift) as u32])
        .collect();
    (out.replace('\n', " "), moved)
}

/// A thread's best match: its title row (title, branch or pull request), or its best-scoring
/// recent message.
struct Best {
    /// The title row's rowid, when the title row matched.
    title: Option<i64>,
    score: f64,
    doc: Option<(i64, String)>,
}

/// Threads matching `query`, title, branch and pull request matches first, then by their best
/// recent message; one hit per thread, archived threads left out. Its cost is bounded by
/// [`TITLE_CANDIDATES`] and [`CANDIDATES`], whatever the thread and message counts, and only
/// returned hits get highlights and a snippet.
pub fn search(conn: &Connection, query: &str, limit: u32) -> Result<Vec<SearchHit>> {
    let Some(expression) = fts_query(query) else {
        return Ok(Vec::new());
    };
    let mut best: HashMap<String, Best> = HashMap::new();
    let mut titles = conn.prepare_cached(
        // One pass, newest first, scoring only what it keeps: a second MATCH narrowed by rowid
        // reads every matching title again.
        "SELECT thread, bm25(search_titles, 0, 10.0, 4.0, 4.0, 0), rowid
         FROM search_titles WHERE search_titles MATCH ?1 AND archived = 0
         ORDER BY rowid DESC LIMIT ?2",
    )?;
    let rows = titles.query_map(params![expression, TITLE_CANDIDATES], |row| {
        Ok((row.get::<_, String>(0)?, row.get(1)?, row.get::<_, i64>(2)?))
    })?;
    for row in rows {
        let (thread, score, rowid) = row?;
        best.insert(
            thread,
            Best {
                title: Some(rowid),
                score,
                doc: None,
            },
        );
    }
    // Messages newest first: a thread's newest matching message is its hit, and threads rank by
    // how recent that is. Scoring them by bm25 costs more than the rest of the search.
    let mut messages = conn.prepare_cached(
        "WITH recent AS (
            SELECT s.rowid AS id
            FROM search s JOIN search_docs d ON d.id = s.rowid
            WHERE search MATCH ?1 AND d.archived = 0
            ORDER BY s.rowid DESC LIMIT ?2
         )
         SELECT d.thread, d.item, recent.id
         FROM recent JOIN search_docs d ON d.id = recent.id",
    )?;
    let rows = messages.query_map(params![expression, CANDIDATES], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, i64>(2)?,
        ))
    })?;
    for row in rows {
        let (thread, item, id) = row?;
        // Newer rows have higher ids; lower scores rank first.
        let score = -(id as f64);
        let entry = best.entry(thread).or_insert(Best {
            title: None,
            score: f64::INFINITY,
            doc: None,
        });
        if entry.title.is_none() && score < entry.score {
            entry.score = score;
            entry.doc = Some((id, item));
        }
    }
    // FTS5 scores are negative; lower is better.
    let mut ranked: Vec<(String, Best)> = best.into_iter().collect();
    ranked.sort_by(|(a_id, a), (b_id, b)| {
        b.title
            .is_some()
            .cmp(&a.title.is_some())
            .then(a.score.total_cmp(&b.score))
            .then(a_id.cmp(b_id))
    });

    let mut thread = conn.prepare_cached(
        "SELECT project, json_extract(json, '$.title'),
                COALESCE(json_extract(json, '$.sidebar.shelf.shelf'), 'active') = 'archived'
         FROM threads WHERE id = ?1",
    )?;
    // Each hit's text by rowid, marked here: a MATCH per hit costs a prefix merge each.
    let mut title_row = conn.prepare_cached("SELECT branch, pr FROM search_titles WHERE rowid = ?1")?;
    let mut message_text = conn.prepare_cached("SELECT text FROM search WHERE rowid = ?1")?;
    let mut hits = Vec::new();
    for (id, found) in ranked {
        if hits.len() >= limit as usize {
            break;
        }
        let row = thread
            .query_row([&id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, bool>(2)?,
                ))
            })
            .optional()?;
        let Some((project, title, archived)) = row else {
            continue;
        };
        if archived {
            continue;
        }
        let mut hit = SearchHit {
            thread: ThreadId(id.clone()),
            project: ProjectId(project),
            title,
            snippet: None,
            item: None,
            field: SearchField::Title,
            title_marks: Vec::new(),
            marks: Vec::new(),
            machine: None,
        };
        if let Some(rowid) = found.title {
            // By rowid: `thread` is unindexed, and a match on it reads every title that matched.
            let columns = title_row
                .query_row([rowid], |row| Ok([row.get::<_, String>(0)?, row.get(1)?]))
                .optional()?;
            if let Some([branch, pr]) = columns {
                hit.title_marks = marks_in(&hit.title, query);
                let marked = |text: String| {
                    let marks = marks_in(&text, query);
                    (text, marks)
                };
                // The title's own match shows on the title; otherwise the branch's or pull
                // request's, whichever holds more of the words, shows as the snippet.
                if hit.title_marks.is_empty() {
                    let (branch, pr) = (marked(branch), marked(pr));
                    let (field, (text, marks)) = if pr.1.len() > branch.1.len() {
                        (SearchField::PullRequest, pr)
                    } else {
                        (SearchField::Branch, branch)
                    };
                    if !marks.is_empty() {
                        hit.field = field;
                        hit.snippet = Some(text);
                        hit.marks = marks;
                    }
                }
            }
        } else if let Some((doc, item)) = found.doc {
            let text: String = message_text.query_row([doc], |row| row.get(0))?;
            let (text, marks) = excerpt(&text, &marks_in(&text, query), 12);
            hit.field = SearchField::Message;
            hit.snippet = Some(text);
            hit.marks = marks;
            hit.item = Some(TurnItemId(item));
        }
        hits.push(hit);
    }
    Ok(hits)
}

impl Store {
    /// [`search`] on the writer's connection, for tests and for a store with no file to open a
    /// reader on.
    pub fn search(&self, query: &str, limit: u32) -> Result<Vec<SearchHit>> {
        search(&self.conn, query, limit)
    }
}

#[cfg(test)]
mod tests {
    use ftll_protocol::{ItemStatus, Thread, TurnItem, TurnItemBody};

    use super::fts_query;
    use crate::Store;

    /// 500 threads with 100 finished replies each, every reply containing "the".
    fn large_store(path: &std::path::Path) {
        let mut store = Store::open(path, &[]).unwrap();
        let project: ftll_protocol::Project = serde_json::from_value(serde_json::json!({
            "id": "p1", "name": "app", "path": "/src/app", "created_at": 1
        }))
        .unwrap();
        let mut events = vec![ftll_protocol::Event::ProjectAdded { project }];
        for t in 0..500 {
            let thread: Thread = serde_json::from_value(serde_json::json!({
                "id": format!("t{t}"), "project": "p1", "title": format!("Thread {t}"),
                "backend": "opencode", "model": null, "status": "idle", "created_at": 1, "updated_at": 1
            }))
            .unwrap();
            events.push(ftll_protocol::Event::ThreadCreated { thread });
        }
        for n in 0..50_000u64 {
            let item = TurnItem {
                id: format!("i{n}").as_str().into(),
                thread: format!("t{}", n % 500).as_str().into(),
                run: None,
                ordinal: n / 500,
                status: ItemStatus::Completed,
                body: TurnItemBody::AssistantMessage {
                    text:
                        "This is the completed implementation. Please test the result and review the code. "
                            .repeat(8),
                    streaming: false,
                },
                parent: None,
                started_at: None,
                ended_at: None,
            };
            events.push(ftll_protocol::Event::ItemUpserted { item });
        }
        store.append_events(events).unwrap();
    }

    fn reader(path: &std::path::Path) -> rusqlite::Connection {
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
    }

    #[test]
    fn a_common_word_over_50k_messages_searches_in_under_20_ms() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log.sqlite");
        large_store(&path);
        let conn = reader(&path);
        let fastest = (0..5)
            .map(|_| {
                let started = std::time::Instant::now();
                let hits = super::search(&conn, "the", 50).unwrap();
                assert_eq!(hits.len(), 50);
                assert!(
                    hits.iter()
                        .all(|h| h.snippet.as_deref().is_some_and(|s| s.contains("the")))
                );
                started.elapsed()
            })
            .min()
            .unwrap();
        println!("search for a common word over 500 threads and 50,000 messages: {fastest:?}");
        assert!(fastest < std::time::Duration::from_millis(20), "took {fastest:?}");
    }

    #[test]
    fn a_search_stops_when_its_progress_check_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log.sqlite");
        large_store(&path);
        let conn = reader(&path);
        conn.progress_handler(100, Some(|| true));
        let stopped = super::search(&conn, "the", 50).unwrap_err();
        assert!(
            matches!(&stopped, crate::StoreError::Sql(rusqlite::Error::SqliteFailure(f, _))
                if f.code == rusqlite::ErrorCode::OperationInterrupted),
            "{stopped:?}"
        );
    }

    #[test]
    fn archived_messages_never_crowd_out_a_thread_that_can_be_shown() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("log.sqlite"), &[]).unwrap();
        let project: ftll_protocol::Project = serde_json::from_value(serde_json::json!({
            "id": "p1", "name": "app", "path": "/src/app", "created_at": 1
        }))
        .unwrap();
        let thread = |id: &str| -> Thread {
            serde_json::from_value(serde_json::json!({
                "id": id, "project": "p1", "title": id, "backend": "opencode",
                "model": null, "status": "idle", "created_at": 1, "updated_at": 1
            }))
            .unwrap()
        };
        let message = |n: u64, thread: &str| ftll_protocol::Event::ItemUpserted {
            item: TurnItem {
                id: format!("i{n}").as_str().into(),
                thread: thread.into(),
                run: None,
                ordinal: n,
                status: ItemStatus::Completed,
                body: TurnItemBody::AssistantMessage {
                    text: "the needle is here".into(),
                    streaming: false,
                },
                parent: None,
                started_at: None,
                ended_at: None,
            },
        };
        let mut events = vec![
            ftll_protocol::Event::ProjectAdded { project },
            ftll_protocol::Event::ThreadCreated {
                thread: thread("shown"),
            },
            ftll_protocol::Event::ThreadCreated {
                thread: thread("hidden"),
            },
            message(0, "shown"),
        ];
        events.extend((1..=super::CANDIDATES as u64 + 1).map(|n| message(n, "hidden")));
        events.push(ftll_protocol::Event::ThreadPlaced {
            thread: "hidden".into(),
            place: ftll_protocol::Placement {
                shelf: ftll_protocol::Shelf::Archived,
                rank: None,
            },
        });
        store.append_events(events).unwrap();
        let hits = store.search("needle", 50).unwrap();
        assert_eq!(
            hits.iter().map(|h| h.thread.as_str()).collect::<Vec<_>>(),
            ["shown"]
        );
    }

    // Thread extras (U4)
    #[test]
    fn titles_branches_pull_requests_and_messages_match_with_their_words_marked() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("log.sqlite"), &[]).unwrap();
        let project: ftll_protocol::Project = serde_json::from_value(serde_json::json!({
            "id": "p1", "name": "app", "path": "/src/app", "created_at": 1
        }))
        .unwrap();
        let thread = |id: &str, title: &str, workspace: Option<&str>| -> Thread {
            serde_json::from_value(serde_json::json!({
                "id": id, "project": "p1", "title": title, "backend": "opencode",
                "model": null, "status": "idle", "created_at": 1, "updated_at": 1,
                "workspace": workspace.map(|path| serde_json::json!({"path": path, "worktree": true})),
            }))
            .unwrap()
        };
        let pr: ftll_protocol::ThreadPr = serde_json::from_value(serde_json::json!({
            "number": 42, "url": "https://github.com/o/r/pull/42", "state": "open",
            "checks": "none", "review": "none", "title": "Faster mirrors", "head": "ftll/mirror-speed",
            "base": "main"
        }))
        .unwrap();
        store
            .append_events(vec![
                ftll_protocol::Event::ProjectAdded { project },
                ftll_protocol::Event::ThreadCreated {
                    thread: thread("t1", "Fix the login flow", None),
                },
                ftll_protocol::Event::ThreadCreated {
                    thread: thread("t2", "Refactor", Some("/w/app/sidebar-virtual")),
                },
                ftll_protocol::Event::ThreadCreated {
                    thread: thread("t3", "Untitled", None),
                },
                ftll_protocol::Event::ThreadPrLinked {
                    thread: "t3".into(),
                    pr,
                },
                ftll_protocol::Event::ItemUpserted {
                    item: TurnItem {
                        id: "m1".into(),
                        thread: "t1".into(),
                        run: None,
                        ordinal: 0,
                        status: ItemStatus::Completed,
                        body: TurnItemBody::AssistantMessage {
                            text: "The virtualised sidebar keeps rows cheap.".into(),
                            streaming: false,
                        },
                        parent: None,
                        started_at: None,
                        ended_at: None,
                    },
                },
            ])
            .unwrap();
        let mark = |text: &str, marks: &[[u32; 2]]| -> Vec<String> {
            marks
                .iter()
                .map(|[a, b]| text[*a as usize..*b as usize].to_owned())
                .collect()
        };
        let hits = store.search("login", 10).unwrap();
        assert_eq!(hits[0].field, ftll_protocol::SearchField::Title);
        assert_eq!(mark(&hits[0].title, &hits[0].title_marks), ["login"]);

        // A branch (the worktree's folder) ranks as a title match above a message's.
        let hits = store.search("sidebar virt", 10).unwrap();
        assert_eq!(
            hits.iter()
                .map(|h| (h.thread.as_str(), h.field))
                .collect::<Vec<_>>(),
            [
                ("t2", ftll_protocol::SearchField::Branch),
                ("t1", ftll_protocol::SearchField::Message)
            ]
        );
        assert_eq!(hits[0].snippet.as_deref(), Some("sidebar-virtual"));
        assert_eq!(
            mark(hits[0].snippet.as_ref().unwrap(), &hits[0].marks),
            ["sidebar", "virtual"]
        );
        let message = hits[1].snippet.as_ref().unwrap();
        assert_eq!(mark(message, &hits[1].marks), ["virtualised", "sidebar"]);
        assert_eq!(hits[1].item.as_ref().map(|i| i.as_str()), Some("m1"));

        // A pull request by number or title, and its head branch.
        for (query, field) in [
            ("42", ftll_protocol::SearchField::PullRequest),
            ("faster mirr", ftll_protocol::SearchField::PullRequest),
            ("mirror-speed", ftll_protocol::SearchField::Branch),
        ] {
            let hits = store.search(query, 10).unwrap();
            assert_eq!(
                hits.iter()
                    .map(|h| (h.thread.as_str(), h.field))
                    .collect::<Vec<_>>(),
                [("t3", field)],
                "{query}"
            );
        }
        // Unlinking takes the pull request out of the index.
        store
            .append_events(vec![ftll_protocol::Event::ThreadPrUnlinked {
                thread: "t3".into(),
            }])
            .unwrap();
        assert!(store.search("42", 10).unwrap().is_empty());
    }

    #[test]
    fn user_text_becomes_quoted_words_with_a_prefix_on_the_last() {
        assert_eq!(fts_query("event log").as_deref(), Some(r#""event" "log"*"#));
        assert_eq!(fts_query("  NOT: a*\"b").as_deref(), Some(r#""NOT" "a" "b"*"#));
        assert_eq!(fts_query(" -- "), None);
    }
}
