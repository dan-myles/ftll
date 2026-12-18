//! A database made by `main` before the role split (schema 4 in one `user_version`)
//! opens in place under per-subject migrations, and nothing in it is lost.
//!
//! `fixtures/main-schema-4.sqlite` was written by that build's daemon on the scripted backend:
//! five threads (one renamed, one a fork, one archived, one left mid-reply with streamed text),
//! one deleted, a pinned project, success and error receipts. `fixtures/main-schema-4.json` is
//! every table's rows as that build read them.

use ftll_protocol::{Command, Reply, Request, Seq, StreamItem, TurnItemBody};
use ftll_satellite::store::Store;
use ftll_testkit::{Client, Daemon};
use rusqlite::Connection;

const FIXTURE: &[u8] = include_bytes!("../fixtures/main-schema-4.sqlite");
const EXPECTED: &str = include_str!("../fixtures/main-schema-4.json");

/// The tables `main` had, each dumped in rowid order. FTS5 tables are dumped by their columns.
const TABLES: &[&str] = &[
    "meta",
    "events",
    "projects",
    "threads",
    "runs",
    "items",
    "item_text",
    "item_keys",
    "sessions",
    "receipts",
    "search_docs",
    "message_refs",
];

fn dump(conn: &Connection) -> serde_json::Value {
    let mut tables = serde_json::Map::new();
    let mut queries: Vec<(String, String)> = TABLES
        .iter()
        .map(|t| match *t {
            // S4 added `mark`; the columns main had read back the same.
            "sessions" => (
                t.to_string(),
                "SELECT thread, backend, session FROM sessions ORDER BY rowid".to_string(),
            ),
            t => (t.to_string(), format!("SELECT * FROM {t} ORDER BY rowid")),
        })
        .collect();
    queries.push((
        "search".into(),
        "SELECT rowid, text FROM search ORDER BY rowid".into(),
    ));
    queries.push((
        "search_titles".into(),
        "SELECT rowid, thread, title FROM search_titles ORDER BY rowid".into(),
    ));
    for (name, sql) in queries {
        let mut statement = conn.prepare(&sql).unwrap();
        let columns: Vec<String> = statement.column_names().iter().map(|c| c.to_string()).collect();
        let rows: Vec<serde_json::Value> = statement
            .query_map([], |row| {
                let mut object = serde_json::Map::new();
                for (i, column) in columns.iter().enumerate() {
                    let value = match row.get_ref(i)? {
                        rusqlite::types::ValueRef::Null => serde_json::Value::Null,
                        rusqlite::types::ValueRef::Integer(n) => n.into(),
                        rusqlite::types::ValueRef::Real(f) => f.into(),
                        rusqlite::types::ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned().into(),
                        rusqlite::types::ValueRef::Blob(_) => panic!("no blobs in FTLL's tables"),
                    };
                    object.insert(column.clone(), value);
                }
                Ok(serde_json::Value::Object(object))
            })
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        tables.insert(name, rows.into());
    }
    serde_json::Value::Object(tables)
}

/// Every table, index and trigger, by name, with its SQL's whitespace collapsed.
fn schema(conn: &Connection) -> Vec<(String, String)> {
    let mut statement = conn
        .prepare(
            "SELECT name, COALESCE(sql, '') FROM sqlite_master
             WHERE name NOT LIKE 'sqlite_%' AND name != 'schema_versions' ORDER BY name",
        )
        .unwrap();
    statement
        .query_map([], |row| {
            let sql: String = row.get(1)?;
            Ok((row.get(0)?, sql.split_whitespace().collect::<Vec<_>>().join(" ")))
        })
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
}

fn fixture_in(dir: &std::path::Path) -> std::path::PathBuf {
    let path = dir.join(ftll_satellite::config::DATABASE);
    std::fs::write(&path, FIXTURE).unwrap();
    path
}

#[test]
fn a_database_from_main_upgrades_in_place_and_loses_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = fixture_in(dir.path());
    {
        let conn = Connection::open(&path).unwrap();
        let version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(version, 4, "the fixture is main's schema 4");
    }

    let store = Store::open(&path).unwrap();
    let fresh = Store::open(&dir.path().join("fresh.sqlite")).unwrap();
    assert_eq!(schema(store.conn()), schema(fresh.conn()));
    let expected: serde_json::Value = serde_json::from_str(EXPECTED).unwrap();
    assert_eq!(
        dump(store.conn()),
        expected,
        "every row main wrote reads back the same"
    );
    // S4: no session from then says how far it was told: what it holds reads as history.
    assert!(
        store
            .session_marks()
            .unwrap()
            .iter()
            .all(|(_, mark)| mark.is_none())
    );

    let versions: Vec<(String, i64)> = store
        .conn()
        .prepare("SELECT subject, version FROM schema_versions ORDER BY subject")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    // Every step since runs on top: git's checkpoints, git actions' pull request marks and
    // follow-ups, thread extras' search columns and past sessions, and S4's session marks.
    let latest = |steps: usize| i64::try_from(steps).unwrap();
    assert_eq!(
        versions,
        [
            ("log".into(), latest(ftll_store::LOG.steps.len())),
            (
                "satellite".into(),
                latest(ftll_satellite::store::schema::SATELLITE.steps.len())
            ),
            // Thread transfer (H9)
            (
                "transfer".into(),
                latest(ftll_satellite::transfer::TRANSFER.steps.len())
            )
        ]
    );
    let user_version: i64 = store
        .conn()
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap();
    assert_eq!(
        user_version,
        ftll_store::migrations::PER_SUBJECT,
        "a build from before subjects refuses it instead of misreading it"
    );

    // What the satellite reads from it.
    let shell = store.shell_snapshot().unwrap();
    assert_eq!(shell.projects.len(), 1);
    assert!(shell.projects[0].sidebar.pinned);
    assert_eq!(shell.threads.len(), 5);
    assert_eq!(shell.seq, Seq(49));
    assert!(shell.threads.iter().all(|t| t.login == Default::default()));
    assert_eq!(
        store
            .conn()
            .query_row(
                "SELECT COUNT(*) FROM runs WHERE json_extract(json, '$.login') IS NOT NULL",
                [],
                |row| row.get::<_, u64>(0)
            )
            .unwrap(),
        0
    );
    assert!(
        shell
            .threads
            .iter()
            .any(|t| t.title == "Renamed by the user (fork)")
    );
    assert_eq!(store.sessions().unwrap().len(), 5);
    let running = store.running_runs().unwrap();
    assert_eq!(running.len(), 1);
    let items = store.running_items(&running[0].id).unwrap();
    assert_eq!(
        items[0].body,
        TurnItemBody::AssistantMessage {
            text: "half a reply".into(),
            streaming: true
        },
        "streamed text still folds into the item"
    );
    let hits = store.search("zebra", 10).unwrap();
    assert_eq!(hits.len(), 1);
    assert!(hits[0].snippet.as_deref().is_some_and(|s| s.contains("zebra")));
    assert_eq!(
        store.search("chatter", 10).unwrap(),
        [],
        "archived threads stay out of search"
    );
    let refused = store.receipt(&"req-22".into()).unwrap().unwrap();
    assert!(refused.is_err(), "error receipts read back as errors");
    drop(store);

    // Opening again migrates nothing and changes nothing.
    let store = Store::open(&path).unwrap();
    assert_eq!(dump(store.conn()), expected);
}

#[tokio::test]
async fn a_satellite_serves_a_database_from_main() {
    let data = tempfile::tempdir().unwrap();
    fixture_in(data.path());
    let daemon = Daemon::start(data.path()).await;
    let mut client = Client::connect(daemon.addr).await;
    let subscribed = client.request(Request::SubscribeShell { after: None }).await;
    assert_eq!(subscribed, Ok(Reply::Subscribed));
    let StreamItem::Shell(shell) = client.next_item().await else {
        panic!("expected the shell snapshot first")
    };
    assert_eq!(shell.threads.len(), 5);
    // The run main left going was interrupted on start, as any restart does.
    assert_eq!(
        daemon
            .orchestrator
            .read(|store| store.running_runs())
            .await
            .unwrap(),
        []
    );
    // The fixture holds receipts for the test client's `req-N` ids, so this one is new.
    let found = client
        .request_as(
            "after-upgrade".into(),
            Request::Command(Command::ThreadSearch {
                query: "hello world".into(),
                limit: 10,
                channel: None,
            }),
        )
        .await;
    match found {
        // The thread that said it, and its fork, which copied the transcript.
        Ok(Reply::SearchResults { hits, .. }) => assert_eq!(hits.len(), 2),
        other => panic!("expected search results, got {other:?}"),
    }
    daemon.stop();
}

#[test]
fn an_outbox_message_before_thread_logins_keeps_its_id_and_follows_the_default() {
    use ftll_satellite::store::schema::SATELLITE;
    let dir = tempfile::tempdir().unwrap();
    let path = fixture_in(dir.path());
    let before = ftll_store::Subject {
        steps: &SATELLITE.steps[..10],
        ..SATELLITE
    };
    let db = ftll_store::Store::open(&path, &[&before]).unwrap();
    db.conn()
        .execute(
            r#"INSERT INTO outbox (item, thread, session, message, json)
               SELECT i.id, i.thread, s.session, 'msg_before', '{"text":"pending","attachments":[]}'
               FROM items i JOIN sessions s ON i.thread = s.thread LIMIT 1"#,
            [],
        )
        .unwrap();
    drop(db);
    let upgraded = Store::open(&path).unwrap();
    let threads = upgraded.outbox_threads().unwrap();
    assert_eq!(threads.len(), 1);
    let pending = upgraded.outbox(&threads[0]).unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].message, "msg_before");
    assert_eq!(pending[0].prompt.text, "pending");
    assert_eq!(pending[0].login, None);
}
