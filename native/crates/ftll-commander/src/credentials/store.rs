//! The credentials subject's tables: the vault (each account with its value sealed), which
//! account is active where, how each machine's copy stands, logins a machine handed up and must
//! still remove, what each machine was last pushed, and receipts for changes. No value is ever
//! stored unsealed, and receipts hold replies, which carry none.

use std::collections::BTreeMap;

use ftll_protocol::credential::{AccountId, Applied, Endpoint, Kind, Scope, State};
use ftll_protocol::{MachineId, Millis, RequestId};
use ftll_store::Subject;
use rusqlite::{Connection, OptionalExtension, params};

use crate::Result;

/// The credentials subject. A step on main never changes.
pub const CREDENTIALS: Subject = Subject {
    name: "credentials",
    steps: &[
        // 1: the vault; the active account per provider, everywhere ('') or on a machine; each
        // machine's copy; local logins to release; the last push per machine; receipts.
        "
    CREATE TABLE credentials (
        id TEXT PRIMARY KEY,
        integration TEXT NOT NULL,
        method TEXT,
        label TEXT NOT NULL,
        kind TEXT NOT NULL,
        scope TEXT NOT NULL,
        sealed BLOB NOT NULL,
        version INTEGER NOT NULL,
        state TEXT NOT NULL,
        expires_at INTEGER,
        endpoint TEXT,
        origin TEXT,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL,
        last_used_at INTEGER
    );
    CREATE TABLE credential_active (
        integration TEXT NOT NULL,
        machine TEXT NOT NULL DEFAULT '',
        account TEXT NOT NULL,
        PRIMARY KEY (integration, machine)
    );
    CREATE TABLE credential_machines (
        account TEXT NOT NULL,
        machine TEXT NOT NULL,
        version INTEGER NOT NULL,
        state TEXT NOT NULL,
        at INTEGER NOT NULL,
        PRIMARY KEY (account, machine)
    );
    CREATE TABLE credential_releases (
        machine TEXT NOT NULL,
        local TEXT NOT NULL,
        account TEXT NOT NULL,
        at INTEGER NOT NULL,
        PRIMARY KEY (machine, local)
    );
    CREATE TABLE credential_pushed (machine TEXT PRIMARY KEY, hash TEXT NOT NULL, at INTEGER NOT NULL);
    CREATE TABLE credential_receipts (request TEXT PRIMARY KEY, reply TEXT NOT NULL, at INTEGER NOT NULL);
    CREATE INDEX credential_receipts_by_age ON credential_receipts (at);
    ",
    ],
    legacy: &[],
};

/// How long a change's receipt is kept for resends.
const KEEP: Millis = 7 * 24 * 60 * 60 * 1000;

/// One account as the vault keeps it.
#[derive(Debug, Clone)]
pub struct Row {
    pub id: AccountId,
    pub integration: String,
    pub method: Option<String>,
    pub label: String,
    pub kind: Kind,
    pub scope: Scope,
    pub sealed: Vec<u8>,
    pub version: u64,
    pub state: State,
    pub expires_at: Option<Millis>,
    pub endpoint: Option<Endpoint>,
    pub origin: Option<MachineId>,
    pub created_at: Millis,
    pub updated_at: Millis,
    pub last_used_at: Option<Millis>,
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Key => "key",
        Kind::Oauth => "oauth",
        Kind::Endpoint => "endpoint",
    }
}

fn kind_of(name: &str) -> Kind {
    match name {
        "oauth" => Kind::Oauth,
        "endpoint" => Kind::Endpoint,
        _ => Kind::Key,
    }
}

fn int(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

pub fn accounts(conn: &Connection) -> Result<BTreeMap<AccountId, Row>> {
    let mut statement = conn.prepare(
        "SELECT id, integration, method, label, kind, scope, sealed, version, state, expires_at, endpoint,
                origin, created_at, updated_at, last_used_at
         FROM credentials ORDER BY created_at, id",
    )?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, Option<String>>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
            row.get::<_, String>(5)?,
            row.get::<_, Vec<u8>>(6)?,
            row.get::<_, i64>(7)?,
            row.get::<_, String>(8)?,
            row.get::<_, Option<i64>>(9)?,
            row.get::<_, Option<String>>(10)?,
            row.get::<_, Option<String>>(11)?,
            (
                row.get::<_, i64>(12)?,
                row.get::<_, i64>(13)?,
                row.get::<_, Option<i64>>(14)?,
            ),
        ))
    })?;
    let mut out = BTreeMap::new();
    for row in rows {
        let (
            id,
            integration,
            method,
            label,
            kind,
            scope,
            sealed,
            version,
            state,
            expires_at,
            endpoint,
            origin,
            times,
        ) = row?;
        let id = AccountId(id);
        out.insert(
            id.clone(),
            Row {
                id,
                integration,
                method,
                label,
                kind: kind_of(&kind),
                scope: serde_json::from_str(&scope)?,
                sealed,
                version: u64::try_from(version).unwrap_or_default(),
                state: serde_json::from_str(&state)?,
                expires_at,
                endpoint: endpoint.map(|text| serde_json::from_str(&text)).transpose()?,
                origin: origin.map(MachineId),
                created_at: times.0,
                updated_at: times.1,
                last_used_at: times.2,
            },
        );
    }
    Ok(out)
}

pub fn put(conn: &Connection, row: &Row) -> Result<()> {
    conn.execute(
        "INSERT INTO credentials (id, integration, method, label, kind, scope, sealed, version, state, expires_at,
                                  endpoint, origin, created_at, updated_at, last_used_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
         ON CONFLICT (id) DO UPDATE SET integration = ?2, method = ?3, label = ?4, kind = ?5, scope = ?6,
             sealed = ?7, version = ?8, state = ?9, expires_at = ?10, endpoint = ?11, origin = ?12,
             updated_at = ?14, last_used_at = ?15",
        params![
            row.id.as_str(),
            row.integration,
            row.method,
            row.label,
            kind_name(row.kind),
            serde_json::to_string(&row.scope)?,
            row.sealed,
            int(row.version),
            serde_json::to_string(&row.state)?,
            row.expires_at,
            row.endpoint.as_ref().map(serde_json::to_string).transpose()?,
            row.origin.as_ref().map(MachineId::as_str),
            row.created_at,
            row.updated_at,
            row.last_used_at,
        ],
    )?;
    Ok(())
}

/// Moves `id`'s last use up to `at`, never back.
pub fn used(conn: &Connection, id: &AccountId, at: Millis) -> Result<()> {
    conn.execute(
        "UPDATE credentials SET last_used_at = ?2
         WHERE id = ?1 AND (last_used_at IS NULL OR last_used_at < ?2)",
        params![id.as_str(), at],
    )?;
    Ok(())
}

/// Removes an account and everything about it but its release rows: a login a machine handed up
/// for it must still go from that machine.
pub fn delete(conn: &Connection, id: &AccountId) -> Result<()> {
    conn.execute("DELETE FROM credentials WHERE id = ?1", [id.as_str()])?;
    conn.execute("DELETE FROM credential_active WHERE account = ?1", [id.as_str()])?;
    conn.execute(
        "DELETE FROM credential_machines WHERE account = ?1",
        [id.as_str()],
    )?;
    Ok(())
}

/// The active account per provider: `(integration, machine or None for everywhere)`.
pub fn active(conn: &Connection) -> Result<BTreeMap<(String, Option<MachineId>), AccountId>> {
    let mut statement = conn.prepare("SELECT integration, machine, account FROM credential_active")?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    let mut out = BTreeMap::new();
    for row in rows {
        let (integration, machine, account) = row?;
        let machine = (!machine.is_empty()).then_some(MachineId(machine));
        out.insert((integration, machine), AccountId(account));
    }
    Ok(out)
}

pub fn set_active(
    conn: &Connection,
    integration: &str,
    machine: Option<&MachineId>,
    account: &AccountId,
) -> Result<()> {
    conn.execute(
        "INSERT INTO credential_active (integration, machine, account) VALUES (?1, ?2, ?3)
         ON CONFLICT (integration, machine) DO UPDATE SET account = ?3",
        params![
            integration,
            machine.map_or("", MachineId::as_str),
            account.as_str()
        ],
    )?;
    Ok(())
}

/// Machine choices for `account` on machines it no longer reaches.
pub fn drop_active_off(conn: &Connection, account: &AccountId, scope: &Scope) -> Result<()> {
    if let Scope::Machines { machines } = scope {
        let mut statement =
            conn.prepare("SELECT machine FROM credential_active WHERE account = ?1 AND machine != ''")?;
        let on: Vec<String> = statement
            .query_map([account.as_str()], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        for machine in on {
            if !machines.iter().any(|m| m.as_str() == machine) {
                conn.execute(
                    "DELETE FROM credential_active WHERE account = ?1 AND machine = ?2",
                    params![account.as_str(), machine],
                )?;
            }
        }
    }
    Ok(())
}

/// How each machine's copy of each account stands: `(account, machine) -> (version, state)`.
pub fn machines(conn: &Connection) -> Result<BTreeMap<(AccountId, MachineId), (u64, Applied)>> {
    let mut statement = conn.prepare("SELECT account, machine, version, state FROM credential_machines")?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, i64>(2)?,
            row.get::<_, String>(3)?,
        ))
    })?;
    let mut out = BTreeMap::new();
    for row in rows {
        let (account, machine, version, state) = row?;
        out.insert(
            (AccountId(account), MachineId(machine)),
            (
                u64::try_from(version).unwrap_or_default(),
                serde_json::from_str(&state)?,
            ),
        );
    }
    Ok(out)
}

pub fn set_machine(
    conn: &Connection,
    account: &AccountId,
    machine: &MachineId,
    version: u64,
    state: &Applied,
    at: Millis,
) -> Result<()> {
    conn.execute(
        "INSERT INTO credential_machines (account, machine, version, state, at) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (account, machine) DO UPDATE SET version = ?3, state = ?4, at = ?5",
        params![
            account.as_str(),
            machine.as_str(),
            int(version),
            serde_json::to_string(state)?,
            at
        ],
    )?;
    Ok(())
}

pub fn forget_machine(conn: &Connection, account: &AccountId, machine: &MachineId) -> Result<()> {
    conn.execute(
        "DELETE FROM credential_machines WHERE account = ?1 AND machine = ?2",
        params![account.as_str(), machine.as_str()],
    )?;
    Ok(())
}

/// The account a login `local` on `machine` was taken into, if it was.
pub fn released_to(conn: &Connection, machine: &MachineId, local: &str) -> Result<Option<AccountId>> {
    Ok(conn
        .query_row(
            "SELECT account FROM credential_releases WHERE machine = ?1 AND local = ?2",
            params![machine.as_str(), local],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .map(AccountId))
}

pub fn add_release(
    conn: &Connection,
    machine: &MachineId,
    local: &str,
    account: &AccountId,
    at: Millis,
) -> Result<()> {
    conn.execute(
        "INSERT OR IGNORE INTO credential_releases (machine, local, account, at) VALUES (?1, ?2, ?3, ?4)",
        params![machine.as_str(), local, account.as_str(), at],
    )?;
    Ok(())
}

/// The logins `machine` handed up that it must still remove.
pub fn releases(conn: &Connection, machine: &MachineId) -> Result<Vec<String>> {
    let mut statement =
        conn.prepare("SELECT local FROM credential_releases WHERE machine = ?1 ORDER BY local")?;
    let rows = statement.query_map([machine.as_str()], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn released(conn: &Connection, machine: &MachineId, local: &str) -> Result<()> {
    conn.execute(
        "DELETE FROM credential_releases WHERE machine = ?1 AND local = ?2",
        params![machine.as_str(), local],
    )?;
    Ok(())
}

pub fn pushed(conn: &Connection, machine: &MachineId) -> Result<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT hash FROM credential_pushed WHERE machine = ?1",
            [machine.as_str()],
            |row| row.get(0),
        )
        .optional()?)
}

pub fn set_pushed(conn: &Connection, machine: &MachineId, hash: &str, at: Millis) -> Result<()> {
    conn.execute(
        "INSERT INTO credential_pushed (machine, hash, at) VALUES (?1, ?2, ?3)
         ON CONFLICT (machine) DO UPDATE SET hash = ?2, at = ?3",
        params![machine.as_str(), hash, at],
    )?;
    Ok(())
}

pub fn receipt(conn: &Connection, request: &RequestId) -> Result<Option<ftll_protocol::Reply>> {
    let reply: Option<String> = conn
        .query_row(
            "SELECT reply FROM credential_receipts WHERE request = ?1",
            [request.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    Ok(reply.map(|text| serde_json::from_str(&text)).transpose()?)
}

pub fn save_receipt(
    conn: &Connection,
    request: &RequestId,
    reply: &ftll_protocol::Reply,
    at: Millis,
) -> Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO credential_receipts (request, reply, at) VALUES (?1, ?2, ?3)",
        params![request.as_str(), serde_json::to_string(reply)?, at],
    )?;
    conn.execute("DELETE FROM credential_receipts WHERE at < ?1", [at - KEEP])?;
    Ok(())
}
