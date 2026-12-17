//! Schema versions per subject, in `schema_versions (subject, version)`.
//!
//! Each subject owns its tables and an ordered list of steps: this crate's [`LOG`] (the event log,
//! its projections and receipts), the satellite's own tables, later the commander's. Steps apply
//! once, in order, each in its own transaction with the version it brings, so two units adding
//! tables to two subjects never collide. Subjects migrate in the order given, [`LOG`] first, so a
//! subject's tables may refer to the log's.
//!
//! A step on main never changes. Add a new one.
//!
//! Databases from before subjects kept one `PRAGMA user_version` (1 to [`LEGACY_LATEST`]) for every
//! table. On first open each subject reads its own version off that number with
//! [`Subject::legacy`]; from then on `user_version` is [`PER_SUBJECT`], which builds from before
//! subjects refuse as newer than they know.
//!
//! The event log is the history; the other tables are projections of it, written in the same
//! transaction as the events that change them. Rows keep their protocol type as JSON, with the
//! columns queries filter on alongside.

use rusqlite::{Connection, OptionalExtension, params};

use crate::{Result, StoreError};

/// One subject's tables and how they came to be.
#[derive(Debug)]
pub struct Subject {
    pub name: &'static str,
    /// Applied in order; step `n` (from 1) brings the subject to version `n`.
    pub steps: &'static [&'static str],
    /// The subject's version in a database from before subjects, indexed by its `user_version`
    /// (0 to [`LEGACY_LATEST`]). Empty for a subject that came after.
    pub legacy: &'static [usize],
}

/// The last `user_version` from before subjects.
pub const LEGACY_LATEST: i64 = 4;
/// `user_version` once the database tracks versions per subject. Far above any legacy version, so
/// a legacy build refuses the database instead of misreading it.
pub const PER_SUBJECT: i64 = 100;

/// The event log, its projections (projects, threads, runs, items, streamed text, search) and
/// command receipts.
pub const LOG: Subject = Subject {
    name: "log",
    steps: &[
        // 1: the event log, projections of projects, threads, runs and items, and command
        // receipts.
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
    CREATE TABLE receipts (request TEXT PRIMARY KEY, reply TEXT NOT NULL);
    ",
        // 2: streamed text as one row per append, folded into the item on read and cleared when
        // the item is next upserted whole. Receipts now hold errors too (`StoredOutcome`).
        "
    CREATE TABLE item_text (
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        item TEXT NOT NULL REFERENCES items (id),
        text TEXT NOT NULL
    );
    CREATE INDEX item_text_by_item ON item_text (item, seq);
    ",
        // 3: full-text search, titles and finished messages in separate indexes so a title always
        // counts, filled from what the log has already projected. A thread whose title isn't the
        // default placeholder was named, by the user or the backend; it can't tell which, so it
        // keeps that name: the user's.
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
    UPDATE threads
        SET json = json_set(json, '$.sidebar.title_source', 'user')
        WHERE json_extract(json, '$.title') != 'New thread';
    ",
        // 4 (composer): each thread's composer state (queue, context usage, where its backend
        // session starts, messages the backend may not have), folded from its events
        // (`ComposerState`), so every role that folds the log serves the same.
        "
    CREATE TABLE thread_composer (
        thread TEXT PRIMARY KEY REFERENCES threads (id),
        json TEXT NOT NULL
    );
    ",
        // 5 (thread extras, U4): titles are
        // searched with the thread's branch (its worktree's folder and its pull request's head)
        // and its pull request (number and title), and know whether the thread is archived. Each
        // row keeps its rowid.
        "
    ALTER TABLE search_titles RENAME TO search_titles_old;
    CREATE VIRTUAL TABLE search_titles USING fts5 (
        thread UNINDEXED,
        title,
        branch,
        pr,
        archived UNINDEXED,
        tokenize = 'unicode61 remove_diacritics 2',
        prefix = '2 3'
    );
    INSERT INTO search_titles (rowid, thread, title, branch, pr, archived)
        SELECT o.rowid, o.thread, o.title,
               trim(COALESCE(replace(json_extract(t.json, '$.workspace.path'),
                        rtrim(json_extract(t.json, '$.workspace.path'),
                              replace(json_extract(t.json, '$.workspace.path'), '/', '')), ''), '')
                    || ' ' || COALESCE(json_extract(t.json, '$.pr.head'), '')),
               CASE WHEN json_extract(t.json, '$.pr.number') IS NULL THEN ''
                    ELSE '#' || json_extract(t.json, '$.pr.number') || ' '
                         || COALESCE(json_extract(t.json, '$.pr.title'), '') END,
               COALESCE(json_extract(t.json, '$.sidebar.shelf.shelf'), 'active') = 'archived'
        FROM search_titles_old o LEFT JOIN threads t ON t.id = o.thread
        ORDER BY o.rowid;
    DROP TABLE search_titles_old;
    ",
        // 6 (usage, N3): one final counter per run. Only runs started here count: a transfer
        // can copy a whole transcript to another machine. Preserve the model at run start.
        "
    CREATE TABLE usage_by_run (run TEXT PRIMARY KEY, model TEXT, usage TEXT, ended INTEGER);
    CREATE INDEX usage_by_end ON usage_by_run (ended) WHERE usage IS NOT NULL;
    WITH starts AS (
        SELECT thread, seq, json_extract(json, '$.run.id') AS run
        FROM events WHERE shell AND json_extract(json, '$.event') = 'run.started'
    )
    INSERT OR IGNORE INTO usage_by_run (run, model, usage, ended)
        SELECT s.run,
            (SELECT CASE json_extract(e.json, '$.event')
                WHEN 'thread.created' THEN json_extract(e.json, '$.thread.model')
                WHEN 'thread.configured' THEN json_extract(e.json, '$.model')
                WHEN 'thread.imported' THEN json_extract(e.json, '$.thread.model') END
             FROM events e WHERE e.thread=s.thread AND e.seq<s.seq AND e.shell
               AND json_extract(e.json, '$.event') IN ('thread.created','thread.configured','thread.imported')
             ORDER BY e.seq DESC LIMIT 1),
            NULL, json_extract(r.json, '$.ended_at')
        FROM starts s JOIN runs r ON r.id=s.run;
    UPDATE usage_by_run SET usage = json_extract(i.json, '$.body.usage')
        FROM items i WHERE i.run=usage_by_run.run AND json_extract(i.json, '$.body.type')='usage';
    ",
        // 7: backfill the start of the current archive, not the last rename or pin.
        // Earlier projects without a colour get the protocol default on read.
        "
    WITH changes AS (
        SELECT seq, at, json_extract(json, '$.project.id') AS id,
               coalesce(json_extract(json, '$.project.sidebar.archived'), 0) AS archived
        FROM events WHERE shell AND thread IS NULL
            AND json_extract(json, '$.event') IN ('project.added', 'project.updated')
    ), transitions AS (
        SELECT *, lag(archived, 1, 0) OVER (PARTITION BY id ORDER BY seq) AS previous
        FROM changes
    ), starts AS (
        SELECT id, at, row_number() OVER (PARTITION BY id ORDER BY seq DESC) AS latest
        FROM transitions WHERE archived AND NOT previous
    )
    UPDATE projects SET json = json_set(projects.json, '$.sidebar.archived_at', starts.at)
    FROM starts WHERE projects.id = starts.id AND starts.latest = 1
        AND json_extract(projects.json, '$.sidebar.archived')
        AND json_extract(projects.json, '$.sidebar.archived_at') IS NULL;
    ",
    ],
    // Legacy 1 had the log's step 1; 2 added streamed text; 3 touched only the satellite's tables;
    // 4 added search.
    legacy: &[0, 1, 2, 2, 3],
};

fn newer(what: String) -> StoreError {
    StoreError::Invalid(format!("{what}, newer than this build of FTLL knows"))
}

/// Brings `subjects` up to date, in order. [`LOG`] must be first.
pub fn migrate(conn: &mut Connection, subjects: &[&Subject]) -> Result<()> {
    debug_assert_eq!(subjects.first().map(|subject| subject.name), Some(LOG.name));
    let user_version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    match user_version {
        PER_SUBJECT => {}
        0..=LEGACY_LATEST => {
            // A new database, or one from before subjects: each subject reads its version off the
            // one number, in the same transaction that retires it.
            let index = usize::try_from(user_version).unwrap_or_default();
            let tx = conn.transaction()?;
            tx.execute_batch(
                "CREATE TABLE schema_versions (subject TEXT PRIMARY KEY, version INTEGER NOT NULL);",
            )?;
            for subject in subjects {
                let version = subject.legacy.get(index).copied().unwrap_or(0);
                tx.execute(
                    "INSERT INTO schema_versions (subject, version) VALUES (?1, ?2)",
                    params![subject.name, version],
                )?;
            }
            tx.pragma_update(None, "user_version", PER_SUBJECT)?;
            tx.commit()?;
        }
        other => return Err(newer(format!("the database is at schema {other}"))),
    }
    for subject in subjects {
        let current: Option<usize> = conn
            .query_row(
                "SELECT version FROM schema_versions WHERE subject = ?1",
                [subject.name],
                |row| row.get(0),
            )
            .optional()?;
        let current = current.unwrap_or(0);
        if current > subject.steps.len() {
            return Err(newer(format!(
                "its {} tables are at version {current}",
                subject.name
            )));
        }
        for (index, sql) in subject.steps.iter().enumerate().skip(current) {
            let tx = conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.execute(
                "INSERT INTO schema_versions (subject, version) VALUES (?1, ?2)
                 ON CONFLICT (subject) DO UPDATE SET version = excluded.version",
                params![subject.name, index + 1],
            )?;
            tx.commit()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const OTHER: Subject = Subject {
        name: "other",
        steps: &["CREATE TABLE other_a (id INTEGER PRIMARY KEY);"],
        legacy: &[],
    };
    const OTHER_LATER: Subject = Subject {
        name: "other",
        steps: &[
            "CREATE TABLE other_a (id INTEGER PRIMARY KEY);",
            "CREATE TABLE other_b (id INTEGER PRIMARY KEY);",
        ],
        legacy: &[],
    };
    const THIRD: Subject = Subject {
        name: "third",
        steps: &["CREATE TABLE third_a (id INTEGER PRIMARY KEY);"],
        legacy: &[],
    };

    fn versions(conn: &Connection) -> Vec<(String, i64)> {
        let mut statement = conn
            .prepare("SELECT subject, version FROM schema_versions ORDER BY subject")
            .unwrap();
        statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    fn log_latest() -> i64 {
        i64::try_from(LOG.steps.len()).unwrap()
    }

    #[test]
    fn a_new_database_gets_every_subject_at_its_latest() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn, &[&LOG, &OTHER]).unwrap();
        assert_eq!(
            versions(&conn),
            [("log".into(), log_latest()), ("other".into(), 1)]
        );
        let user_version: i64 = conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(user_version, PER_SUBJECT);
    }

    #[test]
    fn subjects_grow_independently_and_a_new_one_joins_later() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn, &[&LOG, &OTHER]).unwrap();
        // Another unit adds a step to its subject, and a third subject arrives.
        migrate(&mut conn, &[&LOG, &OTHER_LATER, &THIRD]).unwrap();
        assert_eq!(
            versions(&conn),
            [
                ("log".into(), log_latest()),
                ("other".into(), 2),
                ("third".into(), 1)
            ]
        );
        // Opening again changes nothing, and a build without a subject leaves its tables alone.
        migrate(&mut conn, &[&LOG]).unwrap();
        assert_eq!(versions(&conn).len(), 3);
        let tables: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name IN ('other_a', 'other_b', 'third_a')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(tables, 3);
    }

    #[test]
    fn a_subject_newer_than_this_build_is_refused() {
        let mut conn = Connection::open_in_memory().unwrap();
        migrate(&mut conn, &[&LOG, &OTHER_LATER]).unwrap();
        let refused = migrate(&mut conn, &[&LOG, &OTHER]).unwrap_err();
        assert!(
            refused.to_string().contains("its other tables are at version 2"),
            "{refused}"
        );
    }

    #[test]
    fn a_user_version_from_the_future_is_refused() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "user_version", 7).unwrap();
        let refused = migrate(&mut conn, &[&LOG]).unwrap_err();
        assert!(refused.to_string().contains("schema 7"), "{refused}");
    }

    #[test]
    fn a_failed_step_leaves_the_subject_where_it_was() {
        const BROKEN: Subject = Subject {
            name: "broken",
            steps: &[
                "CREATE TABLE broken_a (id INTEGER PRIMARY KEY);",
                "CREATE TABLE broken_b (id INTEGER PRIMARY KEY); NOT SQL;",
            ],
            legacy: &[],
        };
        let mut conn = Connection::open_in_memory().unwrap();
        assert!(migrate(&mut conn, &[&LOG, &BROKEN]).is_err());
        assert!(versions(&conn).contains(&("broken".into(), 1)));
        let half: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name = 'broken_b'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(half, 0, "the failed step's transaction rolled back");
    }
}
