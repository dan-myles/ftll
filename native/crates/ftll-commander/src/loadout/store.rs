//! The config subject's tables: loadouts, assignments, sealed secrets, revisions, what each
//! machine applied, and receipts for changes. Rows are projections of the `config.*` events,
//! written in the same transaction as them.

use std::collections::{BTreeMap, HashMap};

use ftll_protocol::config::{Assignment, Loadout, McpServer, Reply, Rev, Scope, Took};
use ftll_protocol::{MachineId, Millis, RequestId};
use ftll_store::Subject;
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};

use crate::Result;

/// The config subject, migrated after the commander's own. A step on main never changes.
pub const CONFIG: Subject = Subject {
    name: "config",
    steps: &[
        // 1: loadouts with the revision that last changed them; the MCP catalog; assignments;
        // secrets, sealed;
        // every revision with a snapshot of the config it made (no secret values); what each
        // machine last applied or failed to; and receipts for changes by request id.
        "
    CREATE TABLE config_loadouts (
        name TEXT PRIMARY KEY,
        json TEXT NOT NULL,
        revision INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    );
    CREATE TABLE config_assignments (
        loadout TEXT NOT NULL,
        scope TEXT NOT NULL,
        target TEXT NOT NULL DEFAULT '',
        PRIMARY KEY (loadout, scope, target)
    );
    CREATE TABLE config_secrets (
        name TEXT PRIMARY KEY,
        sealed BLOB NOT NULL,
        version INTEGER NOT NULL,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    );
    CREATE TABLE config_revisions (
        rev INTEGER PRIMARY KEY,
        at INTEGER NOT NULL,
        change TEXT NOT NULL,
        snapshot TEXT NOT NULL
    );
    CREATE TABLE config_machines (
        machine TEXT PRIMARY KEY,
        applied_rev INTEGER,
        applied_hash TEXT,
        applied_at INTEGER,
        took TEXT,
        deadbolt TEXT,
        error TEXT,
        error_hash TEXT,
        error_at INTEGER
    );
    CREATE TABLE config_mcp (
        name TEXT PRIMARY KEY,
        json TEXT NOT NULL,
        revision INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    );
    CREATE TABLE config_receipts (request TEXT PRIMARY KEY, reply TEXT NOT NULL, at INTEGER NOT NULL);
    CREATE INDEX config_receipts_by_age ON config_receipts (at);
    ",
        // 2: legacy ciphertext stays until the vault holds it. No prompt on a second start.
        "ALTER TABLE config_secrets ADD COLUMN attempted INTEGER NOT NULL DEFAULT 0;",
    ],
    legacy: &[],
};

/// How long a change's receipt is kept for resends.
const KEEP: Millis = 7 * 24 * 60 * 60 * 1000;

/// A loadout row.
#[derive(Debug, Clone)]
pub struct Row {
    pub loadout: Loadout,
    pub revision: Rev,
    pub updated_at: Millis,
}

pub fn loadouts(conn: &Connection) -> Result<BTreeMap<String, Row>> {
    let mut statement =
        conn.prepare("SELECT json, revision, updated_at FROM config_loadouts ORDER BY name")?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, i64>(2)?,
        ))
    })?;
    let mut out = BTreeMap::new();
    for row in rows {
        let (json, revision, updated_at) = row?;
        let loadout: Loadout = serde_json::from_str(&json)?;
        out.insert(
            loadout.name.clone(),
            Row {
                loadout,
                revision: Rev(u64::try_from(revision).unwrap_or_default()),
                updated_at,
            },
        );
    }
    Ok(out)
}

/// Loadouts by name, without their revisions.
/// `rows` with the built-in loadouts (Executor's) that no stored loadout of the same name hides.
pub fn with_builtins(mut rows: BTreeMap<String, Row>) -> BTreeMap<String, Row> {
    let builtin = crate::executor::builtin();
    rows.entry(builtin.name.clone()).or_insert(Row {
        loadout: builtin,
        revision: Rev(0),
        updated_at: 0,
    });
    rows
}

/// Every loadout by name, the built-in ones included.
pub fn catalog(rows: &BTreeMap<String, Row>) -> BTreeMap<String, Loadout> {
    let mut catalog: BTreeMap<String, Loadout> = rows
        .iter()
        .map(|(name, row)| (name.clone(), row.loadout.clone()))
        .collect();
    let builtin = crate::executor::builtin();
    catalog.entry(builtin.name.clone()).or_insert(builtin);
    catalog
}

fn scope_columns(scope: &Scope) -> (&'static str, &str) {
    match scope {
        Scope::Global => ("global", ""),
        Scope::Project { project } => ("project", project.as_str()),
        Scope::Machine { machine } => ("machine", machine.as_str()),
    }
}

pub fn assignments(conn: &Connection) -> Result<Vec<Assignment>> {
    let mut statement = conn
        .prepare("SELECT loadout, scope, target FROM config_assignments ORDER BY scope, target, loadout")?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (loadout, scope, target) = row?;
        let scope = match scope.as_str() {
            "global" => Scope::Global,
            "project" => Scope::Project {
                project: target.as_str().into(),
            },
            "machine" => Scope::Machine {
                machine: target.as_str().into(),
            },
            other => {
                tracing::warn!(scope = other, "skipped an assignment to an unknown scope");
                continue;
            }
        };
        out.push(Assignment { loadout, scope });
    }
    Ok(out)
}

/// A loadout reference. Only unmigrated rows still hold legacy ciphertext.
#[derive(Debug, Clone)]
pub struct SecretRow {
    pub sealed: Vec<u8>,
    pub version: u64,
    pub created_at: Millis,
    pub updated_at: Millis,
}

pub fn secrets(conn: &Connection) -> Result<BTreeMap<String, SecretRow>> {
    let mut statement = conn
        .prepare("SELECT name, sealed, version, created_at, updated_at FROM config_secrets ORDER BY name")?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            SecretRow {
                sealed: row.get(1)?,
                version: u64::try_from(row.get::<_, i64>(2)?).unwrap_or_default(),
                created_at: row.get(3)?,
                updated_at: row.get(4)?,
            },
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn rev(conn: &Connection) -> Result<Rev> {
    let rev: Option<i64> = conn.query_row("SELECT MAX(rev) FROM config_revisions", [], |row| row.get(0))?;
    Ok(Rev(rev.and_then(|rev| u64::try_from(rev).ok()).unwrap_or(0)))
}

/// What one machine last reported.
#[derive(Debug, Clone, Default)]
pub struct Applied {
    pub rev: Option<Rev>,
    pub hash: Option<String>,
    pub at: Option<Millis>,
    pub took: Option<Took>,
    /// How its deadbolt answered, when its set uses deadbolt references.
    pub deadbolt: Option<String>,
    pub error: Option<String>,
    /// The hash whose apply failed.
    pub error_hash: Option<String>,
    pub error_at: Option<Millis>,
}

pub fn applied(conn: &Connection) -> Result<HashMap<MachineId, Applied>> {
    let mut statement = conn.prepare(
        "SELECT machine, applied_rev, applied_hash, applied_at, took, error, error_hash, error_at, deadbolt
         FROM config_machines",
    )?;
    let rows = statement.query_map([], |row| {
        let took: Option<String> = row.get(4)?;
        Ok((
            MachineId(row.get(0)?),
            Applied {
                rev: row
                    .get::<_, Option<i64>>(1)?
                    .and_then(|rev| u64::try_from(rev).ok())
                    .map(Rev),
                hash: row.get(2)?,
                at: row.get(3)?,
                took: took.and_then(|took| serde_json::from_str(&took).ok()),
                error: row.get(5)?,
                error_hash: row.get(6)?,
                error_at: row.get(7)?,
                deadbolt: row.get(8)?,
            },
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn receipt(conn: &Connection, request: &RequestId) -> Result<Option<Reply>> {
    let stored: Option<String> = conn
        .query_row(
            "SELECT reply FROM config_receipts WHERE request = ?1",
            [request.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    Ok(stored.map(|json| serde_json::from_str(&json)).transpose()?)
}

// Writes, inside the transaction of the events they project.

pub fn put_loadout(tx: &Transaction<'_>, loadout: &Loadout, rev: Rev, at: Millis) -> Result<()> {
    tx.execute(
        "INSERT INTO config_loadouts (name, json, revision, updated_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (name) DO UPDATE SET json = excluded.json, revision = excluded.revision,
         updated_at = excluded.updated_at",
        params![loadout.name, serde_json::to_string(loadout)?, rev_sql(rev), at],
    )?;
    Ok(())
}

pub fn delete_loadout(tx: &Transaction<'_>, name: &str) -> Result<()> {
    tx.execute("DELETE FROM config_loadouts WHERE name = ?1", [name])?;
    tx.execute("DELETE FROM config_assignments WHERE loadout = ?1", [name])?;
    Ok(())
}

pub fn assign(tx: &Transaction<'_>, assignment: &Assignment) -> Result<()> {
    let (scope, target) = scope_columns(&assignment.scope);
    tx.execute(
        "INSERT OR IGNORE INTO config_assignments (loadout, scope, target) VALUES (?1, ?2, ?3)",
        params![assignment.loadout, scope, target],
    )?;
    Ok(())
}

pub fn unassign(tx: &Transaction<'_>, assignment: &Assignment) -> Result<()> {
    let (scope, target) = scope_columns(&assignment.scope);
    tx.execute(
        "DELETE FROM config_assignments WHERE loadout = ?1 AND scope = ?2 AND target = ?3",
        params![assignment.loadout, scope, target],
    )?;
    Ok(())
}

pub fn put_secret(tx: &Transaction<'_>, reference: &ftll_secrets::SecretRef, at: Millis) -> Result<()> {
    crate::secrets::record(tx, reference)?;
    let name = reference.name.as_str();
    // A remove and re-add may coalesce into one push. Never reuse the old bundle hash.
    tx.execute(
        "INSERT INTO config_secrets (name, sealed, version, created_at, updated_at)
         VALUES (?1, x'', (SELECT COALESCE(MAX(rev), 0) + 1 FROM config_revisions), ?2, ?2)
         ON CONFLICT (name) DO UPDATE SET sealed = excluded.sealed,
         version = MAX(config_secrets.version + 1, excluded.version),
         updated_at = excluded.updated_at",
        params![name, at],
    )?;
    Ok(())
}

pub fn delete_secret(tx: &Transaction<'_>, name: &str) -> Result<()> {
    tx.execute("DELETE FROM config_secrets WHERE name = ?1", [name])?;
    Ok(())
}

/// An MCP catalog entry.
#[derive(Debug, Clone)]
pub struct McpRow {
    pub server: McpServer,
    pub revision: Rev,
    pub updated_at: Millis,
}

pub fn mcp(conn: &Connection) -> Result<BTreeMap<String, McpRow>> {
    let mut statement = conn.prepare("SELECT json, revision, updated_at FROM config_mcp ORDER BY name")?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?,
            row.get::<_, i64>(2)?,
        ))
    })?;
    let mut out = BTreeMap::new();
    for row in rows {
        let (json, revision, updated_at) = row?;
        let server: McpServer = serde_json::from_str(&json)?;
        out.insert(
            server.name.clone(),
            McpRow {
                server,
                revision: Rev(u64::try_from(revision).unwrap_or_default()),
                updated_at,
            },
        );
    }
    Ok(out)
}

pub fn put_mcp(tx: &Transaction<'_>, server: &McpServer, rev: Rev, at: Millis) -> Result<()> {
    tx.execute(
        "INSERT INTO config_mcp (name, json, revision, updated_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (name) DO UPDATE SET json = excluded.json, revision = excluded.revision,
         updated_at = excluded.updated_at",
        params![server.name, serde_json::to_string(server)?, rev_sql(rev), at],
    )?;
    Ok(())
}

pub fn delete_mcp(tx: &Transaction<'_>, name: &str) -> Result<()> {
    tx.execute("DELETE FROM config_mcp WHERE name = ?1", [name])?;
    Ok(())
}

/// The config a revision made, as kept with it: never a secret's value, only its version.
#[derive(Debug, Serialize, Deserialize)]
struct Snapshot {
    loadouts: Vec<Loadout>,
    #[serde(default)]
    mcp: Vec<McpServer>,
    assignments: Vec<Assignment>,
    secrets: BTreeMap<String, u64>,
}

/// Records revision `rev`, made by `change`, with a snapshot of the config as it now stands in
/// `tx`.
pub fn record_revision(tx: &Transaction<'_>, rev: Rev, change: &str, at: Millis) -> Result<()> {
    let snapshot = Snapshot {
        loadouts: loadouts(tx)?.into_values().map(|row| row.loadout).collect(),
        mcp: mcp(tx)?.into_values().map(|row| row.server).collect(),
        assignments: assignments(tx)?,
        secrets: secrets(tx)?
            .into_iter()
            .map(|(name, row)| (name, row.version))
            .collect(),
    };
    tx.execute(
        "INSERT INTO config_revisions (rev, at, change, snapshot) VALUES (?1, ?2, ?3, ?4)",
        params![rev_sql(rev), at, change, serde_json::to_string(&snapshot)?],
    )?;
    Ok(())
}

pub fn save_receipt(tx: &Transaction<'_>, request: &RequestId, reply: &Reply, at: Millis) -> Result<()> {
    tx.execute(
        "INSERT OR IGNORE INTO config_receipts (request, reply, at) VALUES (?1, ?2, ?3)",
        params![request.as_str(), serde_json::to_string(reply)?, at],
    )?;
    tx.execute("DELETE FROM config_receipts WHERE at < ?1", [at - KEEP])?;
    Ok(())
}

/// `deadbolt` is `None` to keep the note recorded before (a restart notice carries none).
#[allow(clippy::too_many_arguments)]
pub fn record_applied(
    tx: &Transaction<'_>,
    machine: &MachineId,
    rev: Rev,
    hash: &str,
    took: &Took,
    deadbolt: Option<Option<&str>>,
    at: Millis,
) -> Result<()> {
    tx.execute(
        "INSERT INTO config_machines (machine, applied_rev, applied_hash, applied_at, took) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (machine) DO UPDATE SET applied_rev = excluded.applied_rev,
         applied_hash = excluded.applied_hash, applied_at = excluded.applied_at, took = excluded.took,
         error = NULL, error_hash = NULL, error_at = NULL",
        params![machine.as_str(), rev_sql(rev), hash, at, serde_json::to_string(took)?],
    )?;
    if let Some(deadbolt) = deadbolt {
        tx.execute(
            "UPDATE config_machines SET deadbolt = ?2 WHERE machine = ?1",
            params![machine.as_str(), deadbolt],
        )?;
    }
    Ok(())
}

pub fn record_failure(
    tx: &Transaction<'_>,
    machine: &MachineId,
    hash: &str,
    error: &str,
    at: Millis,
) -> Result<()> {
    tx.execute(
        "INSERT INTO config_machines (machine, error, error_hash, error_at) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (machine) DO UPDATE SET error = excluded.error, error_hash = excluded.error_hash,
         error_at = excluded.error_at",
        params![machine.as_str(), error, hash, at],
    )?;
    Ok(())
}

fn rev_sql(rev: Rev) -> i64 {
    i64::try_from(rev.0).unwrap_or(i64::MAX)
}
