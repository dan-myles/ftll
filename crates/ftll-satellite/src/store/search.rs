//! Full-text search over thread titles and messages, in SQLite FTS5.
//!
//! The index is a projection like the others: [`index`] runs inside [`super::Store::append`]'s
//! transaction, so it is never ahead of or behind the log. A message is indexed once, when it
//! stops streaming, so deltas never touch it.

use std::collections::HashMap;

use ftll_protocol::{Event, ItemStatus, ProjectId, SearchHit, ThreadId, TurnItem, TurnItemBody, TurnItemId};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use super::{Result, Store};

/// Message matches scored per search, newest first. Bounds the work a common word costs.
const CANDIDATES: u32 = 1000;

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

fn put_title(tx: &Transaction<'_>, thread: &str, title: &str) -> Result<()> {
    tx.execute("DELETE FROM search_titles WHERE thread = ?1", [thread])?;
    tx.execute(
        "INSERT INTO search_titles (thread, title) VALUES (?1, ?2)",
        params![thread, title],
    )?;
    Ok(())
}

fn message_text(item: &TurnItem) -> Option<&str> {
    if item.status == ItemStatus::Running {
        return None;
    }
    match &item.body {
        TurnItemBody::UserMessage { text } | TurnItemBody::AssistantMessage { text, .. } => Some(text)
            .filter(|text| !text.trim().is_empty())
            .map(String::as_str),
        _ => None,
    }
}

/// Keeps the index in step with `event`.
pub fn index(tx: &Transaction<'_>, event: &Event) -> Result<()> {
    match event {
        Event::ThreadCreated { thread } => put_title(tx, thread.id.as_str(), &thread.title),
        Event::ThreadRenamed { thread, title } | Event::ThreadTitled { thread, title } => {
            put_title(tx, thread.as_str(), title)
        }
        Event::ThreadPlaced { thread, place } => {
            // Archived threads' messages are skipped while candidates are gathered, so they never
            // crowd out threads that can be shown.
            tx.execute(
                "UPDATE search_docs SET archived = ?2 WHERE thread = ?1",
                params![thread.as_str(), place.shelf == ftll_protocol::Shelf::Archived],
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

/// `query` as an FTS5 expression: every word must appear, the last as a prefix so results follow
/// typing. Quoting each word keeps FTS5 syntax (`AND`, `*`, `:`) in user input literal.
pub fn fts_query(query: &str) -> Option<String> {
    let words: Vec<String> = query
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|word| !word.is_empty())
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

/// A thread's best match: its title, or its best-scoring recent message.
struct Best {
    title: bool,
    score: f64,
    doc: Option<(i64, String)>,
}

/// Threads matching `query`, title matches first, then by their best recent message; one hit per
/// thread, archived threads left out. Its cost is bounded by [`CANDIDATES`] and the thread count,
/// and only returned hits get a snippet.
pub fn search(conn: &Connection, query: &str, limit: u32) -> Result<Vec<SearchHit>> {
    let Some(expression) = fts_query(query) else {
        return Ok(Vec::new());
    };
    let mut best: HashMap<String, Best> = HashMap::new();
    let mut titles = conn.prepare_cached(
        "SELECT thread, bm25(search_titles) FROM search_titles WHERE search_titles MATCH ?1",
    )?;
    for row in titles.query_map([&expression], |row| Ok((row.get::<_, String>(0)?, row.get(1)?)))? {
        let (thread, score) = row?;
        best.insert(
            thread,
            Best {
                title: true,
                score,
                doc: None,
            },
        );
    }
    let mut messages = conn.prepare_cached(
        "WITH recent AS (
            SELECT s.rowid AS id, bm25(search) AS score
            FROM search s JOIN search_docs d ON d.id = s.rowid
            WHERE search MATCH ?1 AND d.archived = 0
            ORDER BY s.rowid DESC LIMIT ?2
         )
         SELECT d.thread, d.item, recent.id, recent.score
         FROM recent JOIN search_docs d ON d.id = recent.id",
    )?;
    let rows = messages.query_map(params![expression, CANDIDATES], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, i64>(2)?,
            row.get::<_, f64>(3)?,
        ))
    })?;
    for row in rows {
        let (thread, item, id, score) = row?;
        let entry = best.entry(thread).or_insert(Best {
            title: false,
            score: f64::INFINITY,
            doc: None,
        });
        if !entry.title && score < entry.score {
            entry.score = score;
            entry.doc = Some((id, item));
        }
    }
    // FTS5 scores are negative; lower is better.
    let mut ranked: Vec<(String, Best)> = best.into_iter().collect();
    ranked.sort_by(|(_, a), (_, b)| b.title.cmp(&a.title).then(a.score.total_cmp(&b.score)));

    let mut thread = conn.prepare_cached(
        "SELECT project, json_extract(json, '$.title'),
                COALESCE(json_extract(json, '$.sidebar.shelf.shelf'), 'active') = 'archived'
         FROM threads WHERE id = ?1",
    )?;
    let mut snippet = conn.prepare_cached(
        "SELECT snippet(search, 0, '', '', '…', 12) FROM search WHERE search MATCH ?1 AND rowid = ?2",
    )?;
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
        let (snippet, item) = match found.doc {
            Some((doc, item)) => (
                Some(snippet.query_row(params![expression, doc], |row| row.get::<_, String>(0))?),
                Some(TurnItemId(item)),
            ),
            None => (None, None),
        };
        hits.push(SearchHit {
            thread: ThreadId(id),
            project: ProjectId(project),
            title,
            snippet,
            item,
        });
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

    use super::super::{Batch, Store};
    use super::fts_query;

    #[test]
    fn upgrading_a_database_indexes_what_it_already_holds() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ftlld.sqlite");
        let mut store = Store::open(&path).unwrap();
        let project: ftll_protocol::Project = serde_json::from_value(serde_json::json!({
            "id": "p1", "name": "app", "path": "/src/app", "created_at": 1
        }))
        .unwrap();
        let thread: Thread = serde_json::from_value(serde_json::json!({
            "id": "t1", "project": "p1", "title": "Old work", "backend": "opencode",
            "model": null, "status": "idle", "created_at": 1, "updated_at": 1
        }))
        .unwrap();
        let reply = TurnItem {
            id: "i1".into(),
            thread: "t1".into(),
            run: None,
            ordinal: 0,
            status: ItemStatus::Completed,
            body: TurnItemBody::AssistantMessage {
                text: "The wombat digs".into(),
                streaming: false,
            },
            parent: None,
            started_at: None,
            ended_at: None,
        };
        store
            .append(Batch {
                events: vec![
                    ftll_protocol::Event::ProjectAdded { project },
                    ftll_protocol::Event::ThreadCreated { thread },
                    ftll_protocol::Event::ItemUpserted { item: reply },
                ],
                ..Batch::default()
            })
            .unwrap();
        drop(store);
        // Back to schema 3, as a database from before search was.
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "DROP TABLE search; DROP TABLE search_docs; DROP TABLE search_titles; DROP TABLE message_refs;
             UPDATE threads SET json = json_remove(json, '$.sidebar'); PRAGMA user_version = 3;",
        )
        .unwrap();
        drop(conn);

        let store = Store::open(&path).unwrap();
        let hits = store.search("wombat", 10).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "Old work");
        assert_eq!(store.search("old", 10).unwrap()[0].snippet, None);
        let thread = store.thread(&"t1".into()).unwrap().unwrap();
        assert!(
            thread.sidebar.can.generate_title,
            "OpenCode threads keep OpenCode's titles"
        );
        assert!(
            !thread.sidebar.can.fork && thread.sidebar.can.predates_forks,
            "but their messages' ids were never recorded, so they don't offer forks"
        );
        assert_eq!(
            thread.sidebar.title_source,
            ftll_protocol::TitleSource::User,
            "a thread with a name keeps it"
        );
    }

    /// 500 threads with 100 finished replies each, every reply containing "the".
    fn large_store(path: &std::path::Path) {
        let mut store = Store::open(path).unwrap();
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
        store
            .append(Batch {
                events,
                ..Batch::default()
            })
            .unwrap();
    }

    fn reader(path: &std::path::Path) -> rusqlite::Connection {
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
    }

    #[test]
    fn a_common_word_over_50k_messages_searches_in_under_20_ms() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ftlld.sqlite");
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
        let path = dir.path().join("ftlld.sqlite");
        large_store(&path);
        let conn = reader(&path);
        conn.progress_handler(100, Some(|| true));
        let stopped = super::search(&conn, "the", 50).unwrap_err();
        assert!(
            matches!(&stopped, crate::store::StoreError::Sql(rusqlite::Error::SqliteFailure(f, _))
                if f.code == rusqlite::ErrorCode::OperationInterrupted),
            "{stopped:?}"
        );
    }

    #[test]
    fn archived_messages_never_crowd_out_a_thread_that_can_be_shown() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("ftlld.sqlite")).unwrap();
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
        store
            .append(Batch {
                events,
                ..Batch::default()
            })
            .unwrap();
        let hits = store.search("needle", 50).unwrap();
        assert_eq!(
            hits.iter().map(|h| h.thread.as_str()).collect::<Vec<_>>(),
            ["shown"]
        );
    }

    #[test]
    fn user_text_becomes_quoted_words_with_a_prefix_on_the_last() {
        assert_eq!(fts_query("event log").as_deref(), Some(r#""event" "log"*"#));
        assert_eq!(fts_query("  NOT: a*\"b").as_deref(), Some(r#""NOT" "a" "b"*"#));
        assert_eq!(fts_query(" -- "), None);
    }
}
