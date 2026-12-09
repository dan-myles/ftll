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
    // 4: full-text search, titles and finished messages in separate indexes so a title always
    // counts; the backend's ids for user messages it didn't let FTLL choose (copies in a fork); and
    // what backends can do for threads made before threads said so: titles, but no forks, since
    // their messages' backend ids were never recorded. A thread whose title isn't the default
    // placeholder was named, by the user or the backend; it can't tell which, so it keeps that
    // name: the user's. Filled from what the log has
    // already projected.
    "
    CREATE TABLE search_docs (
        id INTEGER PRIMARY KEY,
        thread TEXT NOT NULL,
        item TEXT NOT NULL,
        archived INTEGER NOT NULL DEFAULT 0,
        UNIQUE (thread, item)
    );
    CREATE INDEX search_docs_by_thread ON search_docs (thread);
    CREATE VIRTUAL TABLE search USING fts5 (
        text,
        tokenize = 'unicode61 remove_diacritics 2',
        prefix = '2 3'
    );
    CREATE VIRTUAL TABLE search_titles USING fts5 (
        thread UNINDEXED,
        title,
        tokenize = 'unicode61 remove_diacritics 2',
        prefix = '2 3'
    );
    INSERT INTO search_titles (thread, title) SELECT id, json_extract(json, '$.title') FROM threads;
    INSERT INTO search_docs (thread, item)
        SELECT thread, id FROM items
        WHERE status != 'running'
          AND json_extract(json, '$.body.type') IN ('user_message', 'assistant_message')
          AND trim(json_extract(json, '$.body.text')) != '';
    INSERT INTO search (rowid, text)
        SELECT d.id, json_extract(i.json, '$.body.text')
        FROM search_docs d JOIN items i ON i.id = d.item;
    UPDATE search_docs SET archived = 1 WHERE thread IN (
        SELECT id FROM threads WHERE json_extract(json, '$.sidebar.shelf.shelf') = 'archived');
    CREATE TABLE message_refs (
        item TEXT PRIMARY KEY REFERENCES items (id) ON DELETE CASCADE,
        backend TEXT NOT NULL
    );
    UPDATE threads
        SET json = json_set(json, '$.sidebar.can', json_object(
            'generate_title', json('true'), 'fork', json('false'), 'predates_forks', json('true')))
        WHERE json_extract(json, '$.backend') = 'opencode';
    UPDATE threads
        SET json = json_set(json, '$.sidebar.title_source', 'user')
        WHERE json_extract(json, '$.title') != 'New thread';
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
