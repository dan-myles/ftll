//! The settings subject's tables: every value set, at its level; the revision every change
//! makes; and receipts for changes by request id.

use ftll_protocol::settings::{Entry, Level, Values};
use ftll_protocol::{Millis, RequestId};
use ftll_store::Subject;
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::Result;

/// The settings subject, migrated after the commander's own. A step on main never changes.
pub const SETTINGS: Subject = Subject {
    name: "settings",
    steps: &[
        // 1: values by key and level (the level as its JSON); one row holding the revision;
        // receipts for changes.
        "
    CREATE TABLE settings_values (
        key TEXT NOT NULL,
        level TEXT NOT NULL,
        value TEXT NOT NULL,
        PRIMARY KEY (key, level)
    );
    CREATE TABLE settings_rev (id INTEGER PRIMARY KEY CHECK (id = 1), rev INTEGER NOT NULL);
    CREATE TABLE settings_receipts (request TEXT PRIMARY KEY, reply TEXT NOT NULL, at INTEGER NOT NULL);
    CREATE INDEX settings_receipts_by_age ON settings_receipts (at);
    ",
        // 2 (T1): Tailscale vouching is gone; its switch goes with it.
        "DELETE FROM settings_values WHERE key = 'machines.tailscale_approve';",
    ],
    legacy: &[],
};

/// How long a change's receipt is kept for resends.
const KEEP: Millis = 7 * 24 * 60 * 60 * 1000;

/// Every value set, and the revision.
pub fn load(conn: &Connection) -> Result<Values> {
    let rev: Option<i64> = conn
        .query_row("SELECT rev FROM settings_rev WHERE id = 1", [], |row| row.get(0))
        .optional()?;
    let mut statement = conn.prepare("SELECT key, level, value FROM settings_values ORDER BY key, level")?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    let mut entries = Vec::new();
    for row in rows {
        let (key, level, value) = row?;
        entries.push(Entry {
            key,
            level: serde_json::from_str(&level)?,
            value: serde_json::from_str(&value)?,
        });
    }
    Ok(Values {
        rev: rev.and_then(|rev| u64::try_from(rev).ok()).unwrap_or(0),
        entries,
    })
}

/// Sets `key` at `level` (removes it with `None`) and moves the revision to `rev`.
pub fn put(
    tx: &Transaction<'_>,
    key: &str,
    level: &Level,
    value: Option<&serde_json::Value>,
    rev: u64,
) -> Result<()> {
    let level = serde_json::to_string(level)?;
    match value {
        Some(value) => tx.execute(
            "INSERT INTO settings_values (key, level, value) VALUES (?1, ?2, ?3)
             ON CONFLICT (key, level) DO UPDATE SET value = excluded.value",
            params![key, level, serde_json::to_string(value)?],
        )?,
        None => tx.execute(
            "DELETE FROM settings_values WHERE key = ?1 AND level = ?2",
            params![key, level],
        )?,
    };
    tx.execute(
        "INSERT INTO settings_rev (id, rev) VALUES (1, ?1) ON CONFLICT (id) DO UPDATE SET rev = excluded.rev",
        params![i64::try_from(rev).unwrap_or(i64::MAX)],
    )?;
    Ok(())
}

/// Sets `key` at `level` on `core` in a transaction of its own, as a settings change does.
#[doc(hidden)]
pub fn put_on(core: &crate::Core, key: &str, level: &Level, value: &serde_json::Value) -> Result<()> {
    let tx = core.conn().unchecked_transaction()?;
    let rev = load(&tx)?.rev + 1;
    put(&tx, key, level, Some(value), rev)?;
    tx.commit()?;
    Ok(())
}

/// The reply a change under `request` gave, if it was made.
pub fn receipt(conn: &Connection, request: &RequestId) -> Result<Option<Values>> {
    let reply: Option<String> = conn
        .query_row(
            "SELECT reply FROM settings_receipts WHERE request = ?1",
            params![request.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    Ok(match reply {
        Some(reply) => Some(serde_json::from_str(&reply)?),
        None => None,
    })
}

pub fn save_receipt(tx: &Transaction<'_>, request: &RequestId, values: &Values, at: Millis) -> Result<()> {
    tx.execute(
        "INSERT OR REPLACE INTO settings_receipts (request, reply, at) VALUES (?1, ?2, ?3)",
        params![request.as_str(), serde_json::to_string(values)?, at],
    )?;
    tx.execute(
        "DELETE FROM settings_receipts WHERE at < ?1",
        params![at.saturating_sub(KEEP)],
    )?;
    Ok(())
}
