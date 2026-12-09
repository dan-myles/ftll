//! Schema versions, applied in order and recorded in `PRAGMA user_version`.
//!
//! The event log is the history; the other tables are projections of it, written in the same
//! transaction as the events that change them. Rows keep their protocol type as JSON, with the
//! columns queries filter on alongside.

use rusqlite::Connection;

const MIGRATIONS: &[&str] = &[
    // 1: the event log, projections of projects, threads, runs and items, backend sessions, and
    // command receipts.
    "
    CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
    CREATE TABLE events (
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        at INTEGER NOT NULL,
        thread TEXT,
        shell INTEGER NOT NULL,
        json TEXT NOT NULL
    );
    CREATE INDEX events_by_thread ON events (thread, seq);
    CREATE TABLE projects (id TEXT PRIMARY KEY, path TEXT NOT NULL UNIQUE, json TEXT NOT NULL);
    CREATE TABLE threads (
        id TEXT PRIMARY KEY,
        project TEXT NOT NULL REFERENCES projects (id),
        updated_at INTEGER NOT NULL,
        json TEXT NOT NULL
    );
    CREATE TABLE runs (
        id TEXT PRIMARY KEY,
        thread TEXT NOT NULL REFERENCES threads (id),
        status TEXT NOT NULL,
        json TEXT NOT NULL
    );
    CREATE INDEX runs_by_thread ON runs (thread);
    CREATE TABLE items (
        id TEXT PRIMARY KEY,
        thread TEXT NOT NULL REFERENCES threads (id),
        run TEXT,
        ordinal INTEGER NOT NULL,
        status TEXT NOT NULL,
        json TEXT NOT NULL
    );
    CREATE UNIQUE INDEX items_by_thread ON items (thread, ordinal);
    CREATE TABLE sessions (
        thread TEXT PRIMARY KEY REFERENCES threads (id),
        backend TEXT NOT NULL,
        session TEXT NOT NULL
    );
    CREATE TABLE receipts (request TEXT PRIMARY KEY, reply TEXT NOT NULL);
    ",
    // 2: streamed text as one row per append, folded into the item on read and cleared when the
    // item is next upserted whole. Receipts now hold errors too (`StoredOutcome`).
    "
    CREATE TABLE item_text (
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        item TEXT NOT NULL REFERENCES items (id),
        text TEXT NOT NULL
    );
    CREATE INDEX item_text_by_item ON item_text (item, seq);
    ",
    // 3: the backend's key for each item, so a copy of an item that arrives twice (recovered
    // after a dropped stream, then live) lands on the same item, also across restarts.
    "
    CREATE TABLE item_keys (
        thread TEXT NOT NULL REFERENCES threads (id),
        key TEXT NOT NULL,
        item TEXT NOT NULL REFERENCES items (id),
        PRIMARY KEY (thread, key)
    );
    ",
];

pub fn migrate(conn: &mut Connection) -> rusqlite::Result<()> {
    let current: usize = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if current > MIGRATIONS.len() {
        return Err(rusqlite::Error::InvalidParameterName(format!(
            "the database is at schema {current}, newer than this ftlld ({})",
            MIGRATIONS.len()
        )));
    }
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(current) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.pragma_update(None, "user_version", index + 1)?;
        tx.commit()?;
    }
    Ok(())
}
