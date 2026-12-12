//! An FTLL event log in SQLite: the log, the thread projections every role folds, command receipts,
//! and schema versions per subject.
//!
//! [`Store::begin`] opens the one write path, an [`Append`]: it appends events, updates the
//! projections they change, and records a command receipt in one transaction, so a crash never
//! leaves a projection ahead of or behind the log. A role with tables of its own (the satellite's
//! backend sessions, say) writes them in the same transaction through [`Append::tx`], and declares
//! them as a [`Subject`] so its migrations stay its own. Streamed text goes to `item_text` as one
//! small row per append; every item read folds those rows into the item's body.

mod approvals;
pub mod migrations;
mod projections;
mod search;

pub use migrations::{LOG, Subject};
pub use search::{fts_query, search};

use std::path::Path;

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
    // Boxed: a reply is large, and the same on disk either way.
    Ok(Box<Reply>),
    Err(RpcError),
}

fn decode_outcome(text: &str) -> Result<Outcome> {
    match serde_json::from_str(text) {
        Ok(StoredOutcome::Ok(reply)) => Ok(Ok(*reply)),
        Ok(StoredOutcome::Err(error)) => Ok(Err(error)),
        // Schema 1 databases stored only successful replies, bare.
        Err(_) => Ok(Ok(serde_json::from_str(text)?)),
    }
}

fn encode_outcome(outcome: &Outcome) -> Result<String> {
    let stored = match outcome {
        Ok(reply) => StoredOutcome::Ok(Box::new(reply.clone())),
        Err(error) => StoredOutcome::Err(error.clone()),
    };
    Ok(serde_json::to_string(&stored)?)
}

/// A thread snapshot as stored, before streamed text is folded in. Read under the store lock;
/// [`RawThread::fold`] runs after it is released.
pub struct RawThread {
    log: LogId,
    seq: Seq,
    thread: String,
    runs: Vec<String>,
    items: Vec<String>,
    appended: Vec<(String, String)>,
    // Composer
    composer: Option<String>,
}

impl RawThread {
    pub fn fold(self) -> Result<ThreadSnapshot> {
        let mut appended: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        for (item, text) in self.appended {
            appended.entry(item).or_default().push_str(&text);
        }
        let composer: ftll_protocol::ComposerState = self.composer.map(json).transpose()?.unwrap_or_default();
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
            log: Some(self.log),
            queue: composer.queue,
            usage: composer.usage,
            session_from: composer.session_from,
            undelivered: composer.undelivered,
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

/// One write transaction: events with their projections, a receipt, and whatever rows the caller
/// adds through [`Append::tx`]. Nothing is written unless [`Append::commit`] is called.
pub struct Append<'a> {
    tx: rusqlite::Transaction<'a>,
    at: Millis,
    records: Vec<EventRecord>,
}

impl Append<'_> {
    /// Appends `event` and updates the projections it changes.
    pub fn event(&mut self, event: Event) -> Result<()> {
        projections::apply(&self.tx, &event, self.at)?;
        self.tx.execute(
            "INSERT INTO events (at, thread, shell, json) VALUES (?1, ?2, ?3, ?4)",
            params![
                self.at,
                event.thread().map(ThreadId::as_str),
                event.in_shell(),
                serde_json::to_string(&event)?
            ],
        )?;
        let seq = Seq(u64::try_from(self.tx.last_insert_rowid()).unwrap_or_default());
        self.records.push(EventRecord {
            seq,
            at: self.at,
            event,
        });
        Ok(())
    }

    /// Remembers `reply` for `request`. Fails if the request already has a receipt.
    pub fn receipt(&mut self, request: &RequestId, reply: Reply) -> Result<()> {
        self.tx.execute(
            "INSERT INTO receipts (request, reply) VALUES (?1, ?2)",
            params![request.as_str(), encode_outcome(&Ok(reply))?],
        )?;
        Ok(())
    }

    /// Appends a copy of `record` from the log this store mirrors, at its own sequence number and
    /// time, and updates the projections it changes. Records must come in the origin's order,
    /// each after the store's last.
    pub fn mirror(&mut self, record: EventRecord) -> Result<()> {
        projections::apply(&self.tx, &record.event, record.at)?;
        let seq = i64::try_from(record.seq.0)
            .map_err(|_| StoreError::Invalid(format!("sequence number {} is out of range", record.seq.0)))?;
        let inserted = self.tx.execute(
            "INSERT INTO events (seq, at, thread, shell, json)
             SELECT ?1, ?2, ?3, ?4, ?5 WHERE ?1 > (SELECT COALESCE(MAX(seq), 0) FROM events)",
            params![
                seq,
                record.at,
                record.event.thread().map(ThreadId::as_str),
                record.event.in_shell(),
                serde_json::to_string(&record.event)?
            ],
        )?;
        if inserted != 1 {
            return Err(StoreError::Invalid(format!(
                "mirrored event {} is not after the mirror's last",
                record.seq.0
            )));
        }
        self.records.push(record);
        Ok(())
    }

    /// Appends `event`, which happened at `at` on another log whose projections already hold it,
    /// without changing this store's projections: a commander re-emitting a satellite's shell
    /// events into its own log.
    pub fn relay(&mut self, event: Event, at: Millis) -> Result<()> {
        self.tx.execute(
            "INSERT INTO events (at, thread, shell, json) VALUES (?1, ?2, ?3, ?4)",
            params![
                at,
                event.thread().map(ThreadId::as_str),
                event.in_shell(),
                serde_json::to_string(&event)?
            ],
        )?;
        let seq = Seq(u64::try_from(self.tx.last_insert_rowid()).unwrap_or_default());
        self.records.push(EventRecord { seq, at, event });
        Ok(())
    }

    /// The transaction, for a subject's own rows.
    pub fn tx(&self) -> &rusqlite::Transaction<'_> {
        &self.tx
    }

    /// Commits, and returns the appended events with their sequence numbers.
    pub fn commit(self) -> Result<Vec<EventRecord>> {
        self.tx.commit()?;
        Ok(self.records)
    }
}

impl Store {
    /// Opens (or creates) the database at `path` with the log's tables and `subjects`'.
    pub fn open(path: &Path, subjects: &[&Subject]) -> Result<Self> {
        Self::init(Connection::open(path)?, subjects, None)
    }

    pub fn open_in_memory(subjects: &[&Subject]) -> Result<Self> {
        Self::init(Connection::open_in_memory()?, subjects, None)
    }

    /// Opens (or creates) a mirror of the log `log` at `path`. Fails if the file mirrors another.
    pub fn open_mirror(path: &Path, log: &LogId) -> Result<Self> {
        Self::init(Connection::open(path)?, &[], Some(log))
    }

    /// Opens an existing mirror without creating an empty replacement if it is unavailable.
    pub fn reopen_mirror(path: &Path, log: &LogId) -> Result<Self> {
        let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX;
        Self::init(Connection::open_with_flags(path, flags)?, &[], Some(log))
    }

    pub fn open_mirror_in_memory(log: &LogId) -> Result<Self> {
        Self::init(Connection::open_in_memory()?, &[], Some(log))
    }

    fn init(mut conn: Connection, subjects: &[&Subject], mirror: Option<&LogId>) -> Result<Self> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let all: Vec<&Subject> = std::iter::once(&LOG).chain(subjects.iter().copied()).collect();
        migrations::migrate(&mut conn, &all)?;
        let log = conn
            .query_row("SELECT value FROM meta WHERE key = 'log'", [], |row| {
                row.get::<_, String>(0)
            })
            .optional()?;
        let log = match (log, mirror) {
            (Some(log), Some(mirror)) if log != mirror.as_str() => {
                return Err(StoreError::Invalid(format!(
                    "this database mirrors {log}, not {mirror}"
                )));
            }
            (Some(log), _) => LogId(log),
            (None, mirror) => {
                let log = match mirror {
                    Some(mirror) => mirror.as_str().to_owned(),
                    None => format!("log_{}", uuid::Uuid::new_v4().simple()),
                };
                conn.execute("INSERT INTO meta (key, value) VALUES ('log', ?1)", [&log])?;
                LogId(log)
            }
        };
        Ok(Self { conn, log })
    }

    pub fn log(&self) -> &LogId {
        &self.log
    }

    /// The connection, for a subject's own reads. Writes go through [`Store::begin`].
    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    /// Starts a write transaction.
    pub fn begin(&mut self) -> Result<Append<'_>> {
        Ok(Append {
            tx: self.conn.transaction()?,
            at: now(),
            records: Vec::new(),
        })
    }

    /// Appends `events` in one transaction.
    pub fn append_events(&mut self, events: Vec<Event>) -> Result<Vec<EventRecord>> {
        let mut append = self.begin()?;
        for event in events {
            append.event(event)?;
        }
        append.commit()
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

    /// Every event after `after`, oldest first, at most `limit` of them: the log as a satellite
    /// replicates it.
    pub fn log_after(&self, after: Seq, limit: usize) -> Result<Vec<EventRecord>> {
        let after = i64::try_from(after.0).unwrap_or(i64::MAX);
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut statement = self
            .conn
            .prepare_cached("SELECT seq, at, json FROM events WHERE seq > ?1 ORDER BY seq LIMIT ?2")?;
        let rows = statement.query_map(params![after, limit], record_row)?;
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

    // Transcript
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

    pub fn shell_snapshot(&self) -> Result<ShellSnapshot> {
        Ok(ShellSnapshot {
            seq: self.last_seq()?,
            projects: self.projects()?,
            threads: self.list("SELECT json FROM threads ORDER BY updated_at DESC", [])?,
            default_runtime_mode: self.default_runtime_mode()?,
            agents: Vec::new(),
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
        let composer: Option<String> = tx
            .prepare_cached("SELECT json FROM thread_composer WHERE thread = ?1")?
            .query_row([id.as_str()], |row| row.get(0))
            .optional()?;
        let seq: i64 = tx.query_row("SELECT COALESCE(MAX(seq), 0) FROM events", [], |row| row.get(0))?;
        Ok(Some(RawThread {
            log: self.log.clone(),
            seq: Seq(u64::try_from(seq).unwrap_or_default()),
            thread,
            runs,
            items,
            appended,
            composer,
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
