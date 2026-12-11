//! The setup subject's table: where onboarding is.

use ftll_protocol::Millis;
use ftll_protocol::setup::Progress;
use ftll_store::Subject;
use rusqlite::{Connection, OptionalExtension, params};

use crate::Result;

/// The setup subject, migrated after the commander's own. A step on main never changes.
pub const SETUP: Subject = Subject {
    name: "setup",
    steps: &[
        // 1: one row: onboarding's progress, as the app last saved it.
        "
    CREATE TABLE setup_progress (
        id INTEGER PRIMARY KEY CHECK (id = 1),
        json TEXT NOT NULL,
        at INTEGER NOT NULL
    );
    ",
    ],
    legacy: &[],
};

/// The progress last saved, if it ever was.
pub fn load(conn: &Connection) -> Result<Option<Progress>> {
    let row: Option<(String, i64)> = conn
        .query_row("SELECT json, at FROM setup_progress WHERE id = 1", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()?;
    let Some((json, at)) = row else {
        return Ok(None);
    };
    let mut progress: Progress = serde_json::from_str(&json)?;
    progress.saved = Some(at);
    Ok(Some(progress))
}

pub fn save(conn: &Connection, progress: &Progress, at: Millis) -> Result<()> {
    let mut kept = progress.clone();
    kept.saved = None;
    // Dogfood follow-ups (F3): where the commander is, never what a client said it was.
    kept.folder = None;
    conn.execute(
        "INSERT INTO setup_progress (id, json, at) VALUES (1, ?1, ?2)
         ON CONFLICT (id) DO UPDATE SET json = excluded.json, at = excluded.at",
        params![serde_json::to_string(&kept)?, at],
    )?;
    Ok(())
}
