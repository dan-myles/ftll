//! The executor subject's table: the mode the user chose, and the port a managed Executor keeps.

use ftll_protocol::Millis;
use ftll_protocol::executor::Mode;
use ftll_store::Subject;
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::Result;

/// The executor subject, migrated after the commander's own. A step on main never changes.
pub const EXECUTOR: Subject = Subject {
    name: "executor",
    steps: &[
        // 1: one row: the mode (a projection of `executor.configured`), and the port a managed
        // Executor listens on, chosen once so apps registered with it keep working.
        "
    CREATE TABLE executor_settings (
        id INTEGER PRIMARY KEY CHECK (id = 1),
        mode TEXT,
        port INTEGER,
        at INTEGER NOT NULL
    );
    ",
    ],
    legacy: &[],
};

/// The mode chosen, if one ever was, and the managed port.
pub fn settings(conn: &Connection) -> Result<(Option<Mode>, Option<u16>)> {
    let row: Option<(Option<String>, Option<i64>)> = conn
        .query_row(
            "SELECT mode, port FROM executor_settings WHERE id = 1",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((mode, port)) = row else {
        return Ok((None, None));
    };
    let mode = mode.map(|text| serde_json::from_str(&text)).transpose()?;
    Ok((mode, port.and_then(|port| u16::try_from(port).ok())))
}

pub fn save_mode(tx: &Transaction<'_>, mode: &Mode, at: Millis) -> Result<()> {
    tx.execute(
        "INSERT INTO executor_settings (id, mode, at) VALUES (1, ?1, ?2)
         ON CONFLICT (id) DO UPDATE SET mode = excluded.mode, at = excluded.at",
        params![serde_json::to_string(mode)?, at],
    )?;
    Ok(())
}

pub fn save_port(conn: &Connection, port: u16, at: Millis) -> Result<()> {
    conn.execute(
        "INSERT INTO executor_settings (id, port, at) VALUES (1, ?1, ?2)
         ON CONFLICT (id) DO UPDATE SET port = excluded.port",
        params![port, at],
    )?;
    Ok(())
}
