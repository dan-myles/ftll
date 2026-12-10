//! The catalog subject's tables: where each MCP catalog entry is registered in Executor (with the
//! token its gateway URL carries), the gateway's port, and receipts for registrations. The entries
//! themselves are loadouts' (`config_mcp`, `crate::loadout::store::mcp`).

use std::collections::BTreeMap;

use ftll_protocol::catalog::{Exposed, Reply};
use ftll_protocol::{Millis, RequestId};
use ftll_store::Subject;
use rusqlite::{Connection, OptionalExtension, Transaction, params};

use crate::Result;

/// The catalog subject, migrated after the commander's own. A step on main never changes.
pub const CATALOG: Subject = Subject {
    name: "catalog",
    steps: &[
        // 1: each entry's Executor app and the token its gateway URL carries (an empty app while a
        // registration is under way); the gateway's port, chosen once; and receipts for
        // registrations by request id.
        "
    CREATE TABLE catalog_exposed (
        name TEXT PRIMARY KEY,
        app TEXT NOT NULL,
        slug TEXT NOT NULL,
        token TEXT NOT NULL,
        at INTEGER NOT NULL
    );
    CREATE TABLE catalog_meta (id INTEGER PRIMARY KEY CHECK (id = 1), gateway_port INTEGER);
    CREATE TABLE catalog_receipts (request TEXT PRIMARY KEY, reply TEXT NOT NULL, at INTEGER NOT NULL);
    CREATE INDEX catalog_receipts_by_age ON catalog_receipts (at);
    ",
    ],
    legacy: &[],
};

/// How long a registration's receipt is kept for resends.
const KEEP: Millis = 7 * 24 * 60 * 60 * 1000;

/// Where an entry is in Executor, with the token its gateway URL carries.
#[derive(Debug, Clone)]
pub struct ExposedRow {
    pub exposed: Exposed,
    pub token: String,
}

impl ExposedRow {
    /// Whether Executor has the app: a token is kept before Executor is asked.
    pub fn registered(&self) -> bool {
        !self.exposed.app.is_empty()
    }
}

pub fn exposed(conn: &Connection) -> Result<BTreeMap<String, ExposedRow>> {
    let mut statement =
        conn.prepare("SELECT name, app, slug, token, at FROM catalog_exposed ORDER BY name")?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            ExposedRow {
                exposed: Exposed {
                    app: row.get(1)?,
                    slug: row.get(2)?,
                    at: row.get(4)?,
                },
                token: row.get(3)?,
            },
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn gateway_port(conn: &Connection) -> Result<Option<u16>> {
    let port: Option<Option<i64>> = conn
        .query_row("SELECT gateway_port FROM catalog_meta WHERE id = 1", [], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(port.flatten().and_then(|port| u16::try_from(port).ok()))
}

pub fn save_gateway_port(conn: &Connection, port: u16) -> Result<()> {
    conn.execute(
        "INSERT INTO catalog_meta (id, gateway_port) VALUES (1, ?1)
         ON CONFLICT (id) DO UPDATE SET gateway_port = excluded.gateway_port",
        [port],
    )?;
    Ok(())
}

pub fn expose(tx: &Transaction<'_>, name: &str, exposed: &Exposed, token: &str) -> Result<()> {
    tx.execute(
        "INSERT INTO catalog_exposed (name, app, slug, token, at) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (name) DO UPDATE SET app = excluded.app, slug = excluded.slug,
             token = excluded.token, at = excluded.at",
        params![name, exposed.app, exposed.slug, token, exposed.at],
    )?;
    Ok(())
}

pub fn receipt(conn: &Connection, request: &RequestId) -> Result<Option<Reply>> {
    let reply: Option<String> = conn
        .query_row(
            "SELECT reply FROM catalog_receipts WHERE request = ?1",
            [request.0.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    Ok(reply.map(|reply| serde_json::from_str(&reply)).transpose()?)
}

pub fn save_receipt(tx: &Transaction<'_>, request: &RequestId, reply: &Reply, at: Millis) -> Result<()> {
    tx.execute(
        "INSERT OR REPLACE INTO catalog_receipts (request, reply, at) VALUES (?1, ?2, ?3)",
        params![request.0, serde_json::to_string(reply)?, at],
    )?;
    tx.execute(
        "DELETE FROM catalog_receipts WHERE at < ?1",
        [at.saturating_sub(KEEP)],
    )?;
    Ok(())
}
