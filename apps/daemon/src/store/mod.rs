//! The daemon's SQLite database: the event log, its projections, and command receipts.
//!
//! [`Store::append`] is the main writer. It appends events, updates the projections they change,
//! and records any session mapping and command receipt in one transaction, so a crash never leaves
//! a projection ahead of or behind the log. Streamed text goes to `item_text` as one small row per
//! append; every item read folds those rows into the item's body.

mod messages;
mod migrations;
mod projections;
mod search;

pub use search::search;

use std::path::Path;

use ftll_backend::SessionId;
use ftll_protocol::{
    Event, EventRecord, LogId, Millis, Project, ProjectId, Reply, RequestId, RpcError, Run, Seq,
    ShellSnapshot, Thread, ThreadId, ThreadSnapshot, TurnItem, TurnItemId,
};
use rusqlite::{Connection, OptionalExtension, params};

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("stored JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T, E = StoreError> = std::result::Result<T, E>;

/// How a command ended, as remembered for its request id.
pub type Outcome = std::result::Result<Reply, RpcError>;

#[derive(serde::Serialize, serde::Deserialize)]
enum StoredOutcome {
    Ok(Reply),
    Err(RpcError),
}

fn decode_outcome(text: &str) -> Result<Outcome> {
    match serde_json::from_str(text) {
        Ok(StoredOutcome::Ok(reply)) => Ok(Ok(reply)),
        Ok(StoredOutcome::Err(error)) => Ok(Err(error)),
        // Schema 1 databases stored only successful replies, bare.
        Err(_) => Ok(Ok(serde_json::from_str(text)?)),
    }
}

fn encode_outcome(outcome: &Outcome) -> Result<String> {
    let stored = match outcome {
        Ok(reply) => StoredOutcome::Ok(reply.clone()),
        Err(error) => StoredOutcome::Err(error.clone()),
    };
    Ok(serde_json::to_string(&stored)?)
}

/// Everything one transaction writes.
#[derive(Debug, Default)]
pub struct Batch {
    pub events: Vec<Event>,
    /// A new thread's backend session.
    pub session: Option<(ThreadId, String, SessionId)>,
    /// The reply to remember for a command's request id.
    pub receipt: Option<(RequestId, Reply)>,
    /// Backend item keys for items in `events`, as `(thread, key, item)`.
    pub keys: Vec<(ThreadId, String, TurnItemId)>,
    // Sidebar & thread management
    /// The backend's ids for user messages in `events`, as `(item, message)`.
    pub messages: Vec<(TurnItemId, String)>,
}

/// Where a backend item key landed: the item, its run and place, and whether it is still open.
#[derive(Debug, Clone, PartialEq)]
pub struct Slot {
    pub id: TurnItemId,
    pub run: Option<ftll_protocol::RunId>,
    pub ordinal: u64,
    pub open: bool,
    // Transcript
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
    pub parent: Option<TurnItemId>,
}

/// A thread snapshot as stored, before streamed text is folded in. Read under the store lock;
/// [`RawThread::fold`] runs after it is released.
pub struct RawThread {
    seq: Seq,
    thread: String,
    runs: Vec<String>,
    items: Vec<String>,
    appended: Vec<(String, String)>,
}

impl RawThread {
    pub fn fold(self) -> Result<ThreadSnapshot> {
        let mut appended: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        for (item, text) in self.appended {
            appended.entry(item).or_default().push_str(&text);
        }
        let items = self
            .items
            .into_iter()
            .map(|text| {
                let mut item: TurnItem = json(text)?;
                if let Some(text) = appended.get(item.id.as_str()) {
                    item.body.append_text(text);
                }
                Ok(item)
            })
            .collect::<Result<_>>()?;
        Ok(ThreadSnapshot {
            seq: self.seq,
            thread: json(self.thread)?,
            runs: self.runs.into_iter().map(json).collect::<Result<_>>()?,
            items,
        })
    }
}

pub struct Store {
    conn: Connection,
    log: LogId,
}

pub fn now() -> Millis {
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
}

fn json<T: serde::de::DeserializeOwned>(text: String) -> Result<T> {
    Ok(serde_json::from_str(&text)?)
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        Self::init(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        migrations::migrate(&mut conn)?;
        let log = conn
            .query_row("SELECT value FROM meta WHERE key = 'log'", [], |row| {
                row.get::<_, String>(0)
            })
            .optional()?;
        let log = match log {
            Some(log) => LogId(log),
            None => {
                let log = format!("log_{}", uuid::Uuid::new_v4().simple());
                conn.execute("INSERT INTO meta (key, value) VALUES ('log', ?1)", [&log])?;
                LogId(log)
            }
        };
        Ok(Self { conn, log })
    }

    pub fn log(&self) -> &LogId {
        &self.log
    }

    pub fn append(&mut self, batch: Batch) -> Result<Vec<EventRecord>> {
        let tx = self.conn.transaction()?;
        let at = now();
        let mut records = Vec::with_capacity(batch.events.len());
        for event in batch.events {
            projections::apply(&tx, &event, at)?;
            tx.execute(
                "INSERT INTO events (at, thread, shell, json) VALUES (?1, ?2, ?3, ?4)",
                params![
                    at,
                    event.thread().map(ThreadId::as_str),
                    event.in_shell(),
                    serde_json::to_string(&event)?
                ],
            )?;
            let seq = Seq(u64::try_from(tx.last_insert_rowid()).unwrap_or_default());
            records.push(EventRecord { seq, at, event });
        }
        if let Some((thread, backend, session)) = batch.session {
            tx.execute(
                "INSERT INTO sessions (thread, backend, session) VALUES (?1, ?2, ?3)",
                params![thread.as_str(), backend, session.0],
            )?;
        }
        for (thread, key, item) in batch.keys {
            tx.execute(
                "INSERT OR IGNORE INTO item_keys (thread, key, item) VALUES (?1, ?2, ?3)",
                params![thread.as_str(), key, item.as_str()],
            )?;
        }
        for (item, message) in batch.messages {
            tx.execute(
                "INSERT OR REPLACE INTO message_refs (item, backend) VALUES (?1, ?2)",
                params![item.as_str(), message],
            )?;
        }
        if let Some((request, reply)) = batch.receipt {
            tx.execute(
                "INSERT INTO receipts (request, reply) VALUES (?1, ?2)",
                params![request.as_str(), encode_outcome(&Ok(reply))?],
            )?;
        }
        tx.commit()?;
        Ok(records)
    }

    pub fn receipt(&self, request: &RequestId) -> Result<Option<Outcome>> {
        let text = self
            .conn
            .query_row(
                "SELECT reply FROM receipts WHERE request = ?1",
                [request.as_str()],
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        text.map(|text| decode_outcome(&text)).transpose()
    }

    /// Remembers `outcome` for `request`, unless a batch already did.
    pub fn save_receipt(&mut self, request: &RequestId, outcome: &Outcome) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO receipts (request, reply) VALUES (?1, ?2)",
            params![request.as_str(), encode_outcome(outcome)?],
        )?;
        Ok(())
    }

    pub fn last_seq(&self) -> Result<Seq> {
        let seq: i64 = self
            .conn
            .query_row("SELECT COALESCE(MAX(seq), 0) FROM events", [], |row| row.get(0))?;
        Ok(Seq(u64::try_from(seq).unwrap_or_default()))
    }

    /// Shell events after `after`, or one thread's events when `thread` is set.
    pub fn events_after(&self, after: Seq, thread: Option<&ThreadId>) -> Result<Vec<EventRecord>> {
        let after = i64::try_from(after.0).unwrap_or(i64::MAX);
        let mut statement;
        let rows = match thread {
            Some(thread) => {
                statement = self.conn.prepare(
                    "SELECT seq, at, json FROM events WHERE thread = ?1 AND seq > ?2 ORDER BY seq",
                )?;
                statement.query_map(params![thread.as_str(), after], record_row)?
            }
            None => {
                statement = self
                    .conn
                    .prepare("SELECT seq, at, json FROM events WHERE shell = 1 AND seq > ?1 ORDER BY seq")?;
                statement.query_map(params![after], record_row)?
            }
        };
        rows.map(|row| {
            let (seq, at, text) = row?;
            Ok(EventRecord {
                seq: Seq(u64::try_from(seq).unwrap_or_default()),
                at,
                event: json(text)?,
            })
        })
        .collect()
    }

    pub fn projects(&self) -> Result<Vec<Project>> {
        self.list("SELECT json FROM projects ORDER BY rowid", [])
    }

    pub fn project(&self, id: &ProjectId) -> Result<Option<Project>> {
        self.one("SELECT json FROM projects WHERE id = ?1", [id.as_str()])
    }

    pub fn project_by_path(&self, path: &str) -> Result<Option<Project>> {
        self.one("SELECT json FROM projects WHERE path = ?1", [path])
    }

    pub fn thread(&self, id: &ThreadId) -> Result<Option<Thread>> {
        self.one("SELECT json FROM threads WHERE id = ?1", [id.as_str()])
    }

    /// Every thread, archived ones included.
    pub fn threads(&self) -> Result<Vec<Thread>> {
        self.list("SELECT json FROM threads ORDER BY updated_at DESC", [])
    }

    pub fn item(&self, id: &TurnItemId) -> Result<Option<TurnItem>> {
        let item = self.one("SELECT json FROM items WHERE id = ?1", [id.as_str()])?;
        item.map(|item| self.with_appended(item)).transpose()
    }

    /// `item` with the text streamed into it since its last upsert.
    fn with_appended(&self, mut item: TurnItem) -> Result<TurnItem> {
        let mut statement = self
            .conn
            .prepare_cached("SELECT text FROM item_text WHERE item = ?1 ORDER BY seq")?;
        let mut rows = statement.query([item.id.as_str()])?;
        while let Some(row) = rows.next()? {
            item.body.append_text(&row.get::<_, String>(0)?);
        }
        Ok(item)
    }

    fn items(&self, sql: &str, params: impl rusqlite::Params) -> Result<Vec<TurnItem>> {
        let items: Vec<TurnItem> = self.list(sql, params)?;
        items.into_iter().map(|item| self.with_appended(item)).collect()
    }

    /// Where the backend key `key` landed in `thread`, if it has.
    pub fn slot(&self, thread: &ThreadId, key: &str) -> Result<Option<Slot>> {
        let found = self
            .conn
            .prepare_cached(
                "SELECT items.id, items.run, items.ordinal, items.status,
                        json_extract(items.json, '$.started_at'), json_extract(items.json, '$.ended_at'),
                        json_extract(items.json, '$.parent')
                 FROM item_keys
                 JOIN items ON items.id = item_keys.item
                 WHERE item_keys.thread = ?1 AND item_keys.key = ?2",
            )?
            .query_row(params![thread.as_str(), key], |row| {
                Ok(Slot {
                    id: TurnItemId(row.get(0)?),
                    run: row.get::<_, Option<String>>(1)?.map(ftll_protocol::RunId),
                    ordinal: u64::try_from(row.get::<_, i64>(2)?).unwrap_or_default(),
                    open: row.get::<_, String>(3)? == "running",
                    started_at: row.get(4)?,
                    ended_at: row.get(5)?,
                    parent: row.get::<_, Option<String>>(6)?.map(TurnItemId),
                })
            })
            .optional()?;
        Ok(found)
    }

    /// The thread's most recent run.
    pub fn last_run(&self, thread: &ThreadId) -> Result<Option<ftll_protocol::RunId>> {
        Ok(self
            .conn
            .prepare_cached("SELECT id FROM runs WHERE thread = ?1 ORDER BY rowid DESC LIMIT 1")?
            .query_row([thread.as_str()], |row| row.get(0).map(ftll_protocol::RunId))
            .optional()?)
    }

    pub fn running_runs(&self) -> Result<Vec<Run>> {
        self.list("SELECT json FROM runs WHERE status = 'running'", [])
    }

    pub fn running_items(&self, run: &ftll_protocol::RunId) -> Result<Vec<TurnItem>> {
        self.items(
            "SELECT json FROM items WHERE run = ?1 AND status = 'running' ORDER BY ordinal",
            [run.as_str()],
        )
    }

    /// Every item still running, in every thread, oldest first.
    pub fn open_items(&self) -> Result<Vec<TurnItem>> {
        self.items(
            "SELECT json FROM items WHERE status = 'running' ORDER BY thread, ordinal",
            [],
        )
    }

    pub fn next_ordinal(&self, thread: &ThreadId) -> Result<u64> {
        let next: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(ordinal) + 1, 0) FROM items WHERE thread = ?1",
            [thread.as_str()],
            |row| row.get(0),
        )?;
        Ok(u64::try_from(next).unwrap_or_default())
    }

    /// Every thread's backend session.
    pub fn sessions(&self) -> Result<Vec<(ThreadId, SessionId)>> {
        let mut statement = self.conn.prepare("SELECT thread, session FROM sessions")?;
        let rows = statement.query_map([], |row| Ok((ThreadId(row.get(0)?), SessionId(row.get(1)?))))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Threads with a backend session whose title is the user's, in id order.
    pub fn user_titled(&self) -> Result<Vec<ThreadId>> {
        let mut statement = self.conn.prepare(
            "SELECT s.thread FROM sessions s JOIN threads t ON t.id = s.thread
             WHERE json_extract(t.json, '$.sidebar.title_source') = 'user' ORDER BY s.thread",
        )?;
        let rows = statement.query_map([], |row| Ok(ThreadId(row.get(0)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn session(&self, thread: &ThreadId) -> Result<Option<SessionId>> {
        Ok(self
            .conn
            .query_row(
                "SELECT session FROM sessions WHERE thread = ?1",
                [thread.as_str()],
                |row| row.get(0).map(SessionId),
            )
            .optional()?)
    }

    pub fn shell_snapshot(&self) -> Result<ShellSnapshot> {
        Ok(ShellSnapshot {
            seq: self.last_seq()?,
            projects: self.projects()?,
            threads: self.list("SELECT json FROM threads ORDER BY updated_at DESC", [])?,
        })
    }

    pub fn thread_snapshot(&self, id: &ThreadId) -> Result<Option<ThreadSnapshot>> {
        self.thread_snapshot_raw(id)?.map(RawThread::fold).transpose()
    }

    /// The rows behind a thread snapshot, read in one transaction so they agree with each other
    /// and with `seq`.
    pub fn thread_snapshot_raw(&self, id: &ThreadId) -> Result<Option<RawThread>> {
        let tx = self.conn.unchecked_transaction()?;
        let thread: Option<String> = tx
            .prepare_cached("SELECT json FROM threads WHERE id = ?1")?
            .query_row([id.as_str()], |row| row.get(0))
            .optional()?;
        let Some(thread) = thread else {
            return Ok(None);
        };
        let strings = |sql: &str| -> Result<Vec<String>> {
            let mut statement = tx.prepare_cached(sql)?;
            let rows = statement.query_map([id.as_str()], |row| row.get(0))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        };
        let runs = strings("SELECT json FROM runs WHERE thread = ?1 ORDER BY rowid")?;
        let items = strings("SELECT json FROM items WHERE thread = ?1 ORDER BY ordinal")?;
        let mut statement = tx.prepare_cached(
            "SELECT item_text.item, item_text.text FROM item_text
             JOIN items ON items.id = item_text.item
             WHERE items.thread = ?1 ORDER BY item_text.seq",
        )?;
        let appended = statement
            .query_map([id.as_str()], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        drop(statement);
        let seq: i64 = tx.query_row("SELECT COALESCE(MAX(seq), 0) FROM events", [], |row| row.get(0))?;
        Ok(Some(RawThread {
            seq: Seq(u64::try_from(seq).unwrap_or_default()),
            thread,
            runs,
            items,
            appended,
        }))
    }

    fn list<T: serde::de::DeserializeOwned>(
        &self,
        sql: &str,
        params: impl rusqlite::Params,
    ) -> Result<Vec<T>> {
        let mut statement = self.conn.prepare_cached(sql)?;
        let rows = statement.query_map(params, |row| row.get::<_, String>(0))?;
        rows.map(|row| json(row?)).collect()
    }

    fn one<T: serde::de::DeserializeOwned>(
        &self,
        sql: &str,
        params: impl rusqlite::Params,
    ) -> Result<Option<T>> {
        let text = self
            .conn
            .prepare_cached(sql)?
            .query_row(params, |row| row.get::<_, String>(0))
            .optional()?;
        text.map(json).transpose()
    }
}

fn record_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<(i64, i64, String)> {
    Ok((row.get(0)?, row.get(1)?, row.get(2)?))
}

#[cfg(test)]
mod tests;
