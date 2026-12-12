//! Devices and pairing codes, in the commander's database ([`super::TRUST`]).
//!
//! Neither a token nor a code is ever stored: rows hold [`pairing::hash`]es. Every change runs in
//! one transaction under the [`super::Trust`] lock, so a code is redeemed once however many
//! devices race for it, and a revocation can't interleave with an admission's attach.

use std::time::Duration;

use ftll_link::pairing::{self, Fingerprint};
use ftll_protocol::Millis;
use ftll_protocol::link::{Refusal, RefusalCode, Role};
use ftll_protocol::machine::{Device, DeviceId, DeviceStatus, Scope};
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};

use super::{Identity, scopes};

/// How long a pairing link lasts unless asked otherwise.
pub const DEFAULT_TTL_SECS: u32 = 15 * 60;
/// The longest a pairing link may last.
pub const MAX_TTL: Duration = Duration::from_secs(24 * 60 * 60);
/// Devices waiting for approval at once; more are refused until some are approved or revoked.
pub const MAX_PENDING: usize = 16;
/// Unused, unexpired pairing codes at once.
pub const MAX_OPEN_CODES: usize = 64;
/// A pending device is forgotten after this long unapproved.
const PENDING_FOR: Millis = 24 * 60 * 60 * 1000;
/// Used or expired codes are kept this long, to tell a late joiner which it was.
const KEEP_CODES: Millis = 24 * 60 * 60 * 1000;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("database: {0}")]
    Sql(#[from] rusqlite::Error),
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Refused(String),
}

type Result<T, E = Error> = std::result::Result<T, E>;

pub struct Devices {
    conn: Connection,
    /// The commander's iroh key: phrases for devices that asked over iroh come from it.
    commander_key: Option<[u8; 32]>,
}

/// A device's iroh key, when it links over iroh.
pub type Key = [u8; 32];

fn role_name(role: Role) -> &'static str {
    match role {
        Role::Client => "client",
        Role::Satellite => "satellite",
        Role::Commander => "commander",
    }
}

fn role_of(text: &str) -> Role {
    match text {
        "satellite" => Role::Satellite,
        "commander" => Role::Commander,
        _ => Role::Client,
    }
}

fn a(role: Role) -> &'static str {
    match role {
        Role::Client => "a client",
        Role::Satellite => "a satellite",
        Role::Commander => "a commander",
    }
}

fn scope_text(scopes: &[Scope]) -> String {
    scopes
        .iter()
        .map(|scope| scope.name())
        .collect::<Vec<_>>()
        .join(",")
}

fn scopes_of(text: &str) -> Vec<Scope> {
    text.split(',').filter_map(Scope::parse).collect()
}

/// A device row: id, name, role, scopes, status, token hash, created, last seen, iroh key, and
/// who let it in when no person did.
const COLUMNS: &str = "id, name, role, scopes, status, token_hash, created, last_seen, endpoint, approved_by";

struct DeviceRow {
    device: Device,
    token_hash: Vec<u8>,
    endpoint: Option<Key>,
}

fn device_row(row: &Row<'_>) -> rusqlite::Result<DeviceRow> {
    let role: String = row.get(2)?;
    let scopes: String = row.get(3)?;
    let status: String = row.get(4)?;
    Ok(DeviceRow {
        device: Device {
            id: DeviceId(row.get(0)?),
            name: row.get(1)?,
            role: role_of(&role),
            scopes: scopes_of(&scopes),
            status: if status == "pending" {
                DeviceStatus::Pending
            } else {
                DeviceStatus::Active
            },
            created: row.get(6)?,
            last_seen: row.get(7)?,
            phrase: None,
            links: 0,
            endpoint: None,
            approved_by: row.get(9)?,
        },
        token_hash: row.get(5)?,
        endpoint: row
            .get::<_, Option<Vec<u8>>>(8)?
            .and_then(|bytes| bytes.try_into().ok()),
    })
    .map(|mut row: DeviceRow| {
        row.device.endpoint = row.endpoint.map(|key| hex(&key));
        row
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn identity(device: &Device) -> Identity {
    Identity::Device {
        id: device.id.clone(),
        name: device.name.clone(),
        role: device.role,
        scopes: if device.role == Role::Client {
            device.scopes.clone()
        } else {
            Vec::new()
        },
    }
}

fn refused(code: RefusalCode, reason: impl Into<String>) -> Refusal {
    Refusal::new(code, reason)
}

fn unavailable(error: impl std::fmt::Display) -> Refusal {
    tracing::error!(%error, "the trust database failed");
    refused(
        RefusalCode::Auth,
        format!("the commander couldn't check the credential: {error}"),
    )
}

fn waiting(device: &Device, phrase: Option<&str>) -> Refusal {
    let phrase = phrase.unwrap_or("?");
    refused(
        RefusalCode::Pending,
        format!(
            "waiting for a person to approve this device ({id}). On the commander, run `ftll devices`, check that \
             it shows the phrase \"{phrase}\" for {id}, then run `ftll devices approve {id}`",
            id = device.id
        ),
    )
}

fn new_id() -> DeviceId {
    DeviceId(format!(
        "dev_{}",
        pairing::base32::encode(&pairing::random::<5>())
    ))
}

impl Devices {
    /// Opens the trust tables in the commander's database at `path`, already migrated.
    ///
    /// The database is shared with the rest of the commander, so every transaction here that
    /// writes takes the write lock at its start (`BEGIN IMMEDIATE`). A deferred one that reads
    /// first fails with "database is locked" when another connection commits in between, and
    /// the busy timeout doesn't help it; an immediate one waits its turn (S5).
    pub fn open(path: &std::path::Path, commander_key: Option<Key>) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.busy_timeout(Duration::from_secs(5))?;
        Ok(Self { conn, commander_key })
    }

    /// The phrase both screens show for a pending device: from both iroh keys when it asked over
    /// iroh, else from the certificate and its token.
    fn phrase_of(&self, row: &DeviceRow, fingerprint: &Fingerprint) -> Option<String> {
        if let (Some(device), Some(commander)) = (row.endpoint, self.commander_key) {
            return Some(pairing::phrase_keys(&commander, &device));
        }
        let key: [u8; 32] = row.token_hash.as_slice().try_into().ok()?;
        Some(pairing::phrase_text(fingerprint, &key))
    }

    /// Every iroh key a revoked device held. Refused right after QUIC's handshake.
    pub fn revoked_keys(&self) -> Result<Vec<Key>> {
        let mut statement = self.conn.prepare("SELECT endpoint FROM revoked_keys")?;
        let keys = statement.query_map([], |row| row.get::<_, Vec<u8>>(0))?;
        Ok(keys
            .filter_map(|key| key.ok().and_then(|key| key.try_into().ok()))
            .collect())
    }

    /// Whether `key` belongs to a device paired or waiting here.
    pub fn knows_key(&self, key: &Key) -> bool {
        self.conn
            .query_row(
                "SELECT 1 FROM devices WHERE endpoint = ?1",
                [key.as_slice()],
                |_| Ok(()),
            )
            .optional()
            .ok()
            .flatten()
            .is_some()
    }

    /// Whether `hash` is a pairing code's hash that is open now.
    pub fn is_open_code(&self, hash: &[u8; 32], now: Millis) -> bool {
        self.conn
            .query_row(
                "SELECT 1 FROM pairing_codes WHERE hash = ?1 AND used_at IS NULL AND expires > ?2",
                params![hash.as_slice(), now],
                |_| Ok(()),
            )
            .optional()
            .ok()
            .flatten()
            .is_some()
    }

    fn by_hash(&self, hash: &[u8; 32]) -> Result<Option<DeviceRow>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM devices WHERE token_hash = ?1"),
                [hash.as_slice()],
                device_row,
            )
            .optional()?)
    }

    fn by_id(&self, id: &DeviceId) -> Result<Option<DeviceRow>> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM devices WHERE id = ?1"),
                [id.as_str()],
                device_row,
            )
            .optional()?)
    }

    /// A paired device connecting with its token, over iroh from the key `key`.
    pub fn login(
        &self,
        token: &str,
        role: Role,
        now: Millis,
        fingerprint: &Fingerprint,
        key: Option<&Key>,
    ) -> Result<Identity, Refusal> {
        if !pairing::is_token(token) {
            return Err(refused(RefusalCode::Auth, "the device token is malformed"));
        }
        let row = self.by_hash(&pairing::hash(token)).map_err(unavailable)?.ok_or_else(|| {
            refused(
                RefusalCode::Auth,
                "this commander doesn't know this device's token: it was revoked, or the device paired with \
                 another commander. Pair it again with `ftll pair` on the commander and `ftll join` here",
            )
        })?;
        if row.device.role != role {
            return Err(refused(
                RefusalCode::Role,
                format!(
                    "this device paired as {}, so it can't link as {}",
                    a(row.device.role),
                    a(role)
                ),
            ));
        }
        if let (Some(bound), Some(key)) = (row.endpoint, key)
            && bound != *key
        {
            return Err(refused(
                RefusalCode::Auth,
                "this device's token belongs to another device key; pair this machine again with `ftll pair` \
                 and `ftll join`",
            ));
        }
        if row.device.status == DeviceStatus::Pending {
            return Err(waiting(&row.device, self.phrase_of(&row, fingerprint).as_deref()));
        }
        // A device paired over TCP keeps the first iroh key it links from.
        let bind = key.filter(|_| row.endpoint.is_none());
        self.conn
            .execute(
                "UPDATE devices SET last_seen = ?1, endpoint = COALESCE(endpoint, ?3) WHERE id = ?2",
                params![now, row.device.id.as_str(), bind.map(|key| key.to_vec())],
            )
            .map_err(unavailable)?;
        Ok(identity(&row.device))
    }

    /// A device presenting a pairing code with the token it made. Retrying with the same pair
    /// after the answer was lost admits the device the first try made.
    #[allow(clippy::too_many_arguments)]
    pub fn redeem(
        &mut self,
        code: &str,
        token: &str,
        role: Role,
        name: &str,
        now: Millis,
        fingerprint: &Fingerprint,
        key: Option<&Key>,
    ) -> Result<Identity, Refusal> {
        if !pairing::is_code(code) || !pairing::is_token(token) {
            return Err(refused(
                RefusalCode::Auth,
                "the pairing code or token is malformed; copy the whole link again",
            ));
        }
        let token_hash = pairing::hash(token);
        if self.by_hash(&token_hash).map_err(unavailable)?.is_some() {
            return self.login(token, role, now, fingerprint, key);
        }
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(unavailable)?;
        let code_hash = pairing::hash(code);
        let found: Option<(String, String, Millis, Option<Millis>)> = tx
            .query_row(
                "SELECT role, scopes, expires, used_at FROM pairing_codes WHERE hash = ?1",
                [code_hash.as_slice()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()
            .map_err(unavailable)?;
        let Some((code_role, code_scopes, expires, used_at)) = found else {
            return Err(refused(
                RefusalCode::Auth,
                "this pairing code isn't one this commander issued; copy the whole link again, or ask for a \
                 new one with `ftll pair`",
            ));
        };
        if used_at.is_some() {
            return Err(refused(
                RefusalCode::Auth,
                "this pairing code was already used; ask for a new one with `ftll pair`",
            ));
        }
        if expires <= now {
            return Err(refused(
                RefusalCode::Auth,
                "this pairing code expired; ask for a new one with `ftll pair`",
            ));
        }
        let code_role = role_of(&code_role);
        if code_role != role {
            return Err(refused(
                RefusalCode::Role,
                format!(
                    "this pairing code is for {}, not {}; join with `--role {}`",
                    a(code_role),
                    a(role),
                    role_name(code_role)
                ),
            ));
        }
        let device = Device {
            id: new_id(),
            name: name.to_owned(),
            role,
            scopes: scopes_of(&code_scopes),
            status: DeviceStatus::Active,
            created: now,
            last_seen: Some(now),
            phrase: None,
            links: 0,
            endpoint: None,
            approved_by: None,
        };
        insert(&tx, &device, &token_hash, key).map_err(unavailable)?;
        tx.execute(
            "UPDATE pairing_codes SET used_at = ?1, device = ?2 WHERE hash = ?3",
            params![now, device.id.as_str(), code_hash.as_slice()],
        )
        .map_err(unavailable)?;
        tx.commit().map_err(unavailable)?;
        tracing::info!(device = %device.id, name, role = role_name(role), "paired a device with a code");
        Ok(identity(&device))
    }

    /// A device asking to join with no code: recorded as pending, refused until approved.
    pub fn ask(
        &mut self,
        token: &str,
        role: Role,
        name: &str,
        now: Millis,
        fingerprint: &Fingerprint,
        key: Option<&Key>,
    ) -> Result<Identity, Refusal> {
        if !pairing::is_token(token) {
            return Err(refused(RefusalCode::Auth, "the device token is malformed"));
        }
        let token_hash = pairing::hash(token);
        if self.by_hash(&token_hash).map_err(unavailable)?.is_some() {
            return self.login(token, role, now, fingerprint, key);
        }
        if role == Role::Commander {
            return Err(refused(RefusalCode::Role, "a fleet has only one commander"));
        }
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(unavailable)?;
        tx.execute(
            "DELETE FROM devices WHERE status = 'pending' AND created < ?1",
            [now.saturating_sub(PENDING_FOR)],
        )
        .map_err(unavailable)?;
        let pending: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM devices WHERE status = 'pending'",
                [],
                |row| row.get(0),
            )
            .map_err(unavailable)?;
        if usize::try_from(pending).unwrap_or(usize::MAX) >= MAX_PENDING {
            return Err(refused(
                RefusalCode::Auth,
                "too many devices are waiting for approval; approve or revoke some with `ftll devices` first",
            ));
        }
        let device = Device {
            id: new_id(),
            name: name.to_owned(),
            role,
            scopes: Vec::new(),
            status: DeviceStatus::Pending,
            created: now,
            last_seen: Some(now),
            phrase: None,
            links: 0,
            endpoint: None,
            approved_by: None,
        };
        insert(&tx, &device, &token_hash, key).map_err(unavailable)?;
        tx.commit().map_err(unavailable)?;
        tracing::info!(device = %device.id, name, role = role_name(role), "a device asked to join");
        let phrase = match (key, self.commander_key) {
            (Some(key), Some(commander)) => pairing::phrase_keys(&commander, key),
            _ => pairing::phrase_text(fingerprint, &token_hash),
        };
        Err(waiting(&device, Some(&phrase)))
    }

    /// Whether `id` is a device that may link now.
    pub fn is_active(&self, id: &DeviceId) -> bool {
        matches!(self.by_id(id), Ok(Some(row)) if row.device.status == DeviceStatus::Active)
    }

    /// Every device, pending first, then by name. Pending ones carry their phrase.
    pub fn list(&self, fingerprint: &Fingerprint) -> Result<Vec<Device>> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM devices ORDER BY status = 'active', name, id"
        ))?;
        let rows = statement.query_map([], device_row)?;
        let mut devices = Vec::new();
        for row in rows {
            let row = row?;
            let phrase = (row.device.status == DeviceStatus::Pending)
                .then(|| self.phrase_of(&row, fingerprint))
                .flatten();
            devices.push(Device { phrase, ..row.device });
        }
        Ok(devices)
    }

    /// A new one-time code for `role` with `scopes`, valid until `expires`.
    pub fn issue(&mut self, role: Role, scopes: &[Scope], now: Millis, expires: Millis) -> Result<String> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "DELETE FROM pairing_codes WHERE expires < ?1",
            [now.saturating_sub(KEEP_CODES)],
        )?;
        let open: i64 = tx.query_row(
            "SELECT COUNT(*) FROM pairing_codes WHERE used_at IS NULL AND expires > ?1",
            [now],
            |row| row.get(0),
        )?;
        if usize::try_from(open).unwrap_or(usize::MAX) >= MAX_OPEN_CODES {
            return Err(Error::Refused(format!(
                "{MAX_OPEN_CODES} pairing links are already waiting to be used; use them or let them expire first"
            )));
        }
        let code = pairing::new_code();
        tx.execute(
            "INSERT INTO pairing_codes (hash, role, scopes, created, expires) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                pairing::hash(&code).as_slice(),
                role_name(role),
                scope_text(scopes),
                now,
                expires
            ],
        )?;
        tx.commit()?;
        Ok(code)
    }

    /// The device `wanted` names: its id, or a name only one device has.
    pub fn resolve(&self, wanted: &DeviceId) -> Result<DeviceId> {
        if self.by_id(wanted)?.is_some() {
            return Ok(wanted.clone());
        }
        let mut statement = self.conn.prepare("SELECT id FROM devices WHERE name = ?1")?;
        let ids: Vec<String> = statement
            .query_map([wanted.as_str()], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        match ids.as_slice() {
            [id] => Ok(DeviceId(id.clone())),
            [] => Err(Error::NotFound(format!(
                "no device is called {wanted}; `ftll devices` lists them"
            ))),
            _ => Err(Error::Refused(format!(
                "{} devices are called {wanted}; name one by its id (`ftll devices` lists them)",
                ids.len()
            ))),
        }
    }

    pub fn approve(&mut self, id: &DeviceId, scopes: Option<Vec<Scope>>) -> Result<Device> {
        let row = self
            .by_id(id)?
            .ok_or_else(|| Error::NotFound(format!("no device {id}")))?;
        if row.device.status == DeviceStatus::Active {
            return Err(Error::Refused(format!("{id} is already approved")));
        }
        let scopes = match (row.device.role, scopes) {
            (Role::Client, scopes) => scopes::normalize(scopes.unwrap_or_else(|| scopes::DEFAULT.to_vec())),
            (_, None) => Vec::new(),
            (_, Some(scopes)) if scopes.is_empty() => Vec::new(),
            (_, Some(_)) => {
                return Err(Error::Refused(
                    "satellites have one fixed set of abilities; scopes are for clients".into(),
                ));
            }
        };
        self.conn.execute(
            "UPDATE devices SET status = 'active', scopes = ?1 WHERE id = ?2",
            params![scope_text(&scopes), id.as_str()],
        )?;
        tracing::info!(device = %id, name = %row.device.name, "approved a device");
        Ok(Device {
            status: DeviceStatus::Active,
            scopes,
            ..row.device
        })
    }

    /// N3/S5: lets in the pending device whose token is `token`, approved by `by` rather than a
    /// person (Tailscale vouching for it), with a client's default scopes. Returns it as it is now.
    pub fn approve_by(&mut self, token: &str, by: &str) -> Result<Device> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let hash = pairing::hash(token);
        let id: Option<String> = tx
            .query_row(
                "SELECT id FROM devices WHERE token_hash = ?1 AND status = 'pending'",
                [hash.as_slice()],
                |row| row.get(0),
            )
            .optional()?;
        let Some(id) = id else {
            return Err(Error::NotFound("no device waits with that token".into()));
        };
        let role: String = tx.query_row("SELECT role FROM devices WHERE id = ?1", [&id], |row| row.get(0))?;
        let scopes = match role_of(&role) {
            Role::Client => scopes::normalize(scopes::DEFAULT.to_vec()),
            _ => Vec::new(),
        };
        tx.execute(
            "UPDATE devices SET status = 'active', scopes = ?1, approved_by = ?2 WHERE id = ?3",
            params![scope_text(&scopes), by, id],
        )?;
        tx.commit()?;
        tracing::info!(device = %id, %by, "approved a device without a person");
        let row = self
            .by_id(&DeviceId(id))?
            .ok_or_else(|| Error::NotFound("the device went".into()))?;
        Ok(row.device)
    }

    /// Deletes `id`, its token hash with it, and returns it as it was. Its iroh key, if any, is
    /// kept as revoked, so it is refused before any link starts.
    pub fn revoke(
        &mut self,
        id: &DeviceId,
        fingerprint: &Fingerprint,
        now: Millis,
    ) -> Result<(Device, Option<Key>)> {
        let row = self
            .by_id(id)?
            .ok_or_else(|| Error::NotFound(format!("no device {id}")))?;
        let phrase = (row.device.status == DeviceStatus::Pending)
            .then(|| self.phrase_of(&row, fingerprint))
            .flatten();
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM devices WHERE id = ?1", [id.as_str()])?;
        if let Some(key) = row.endpoint {
            tx.execute(
                "INSERT OR REPLACE INTO revoked_keys (endpoint, device, revoked) VALUES (?1, ?2, ?3)",
                params![key.as_slice(), id.as_str(), now],
            )?;
        }
        tx.commit()?;
        Ok((Device { phrase, ..row.device }, row.endpoint))
    }

    /// For tests: whether any row holds `secret` itself rather than its hash.
    #[cfg(test)]
    pub fn stores_plaintext(&self, secret: &str) -> bool {
        let dump: Vec<Vec<u8>> = ["devices", "pairing_codes"]
            .iter()
            .flat_map(|table| {
                let mut statement = self.conn.prepare(&format!("SELECT * FROM {table}")).unwrap();
                let columns = statement.column_count();
                statement
                    .query_map([], |row| {
                        let mut bytes = Vec::new();
                        for column in 0..columns {
                            match row.get_ref(column)? {
                                rusqlite::types::ValueRef::Text(text)
                                | rusqlite::types::ValueRef::Blob(text) => bytes.extend_from_slice(text),
                                _ => {}
                            }
                        }
                        Ok(bytes)
                    })
                    .unwrap()
                    .collect::<rusqlite::Result<Vec<_>>>()
                    .unwrap()
            })
            .collect();
        dump.iter().any(|bytes| {
            bytes
                .windows(secret.len())
                .any(|window| window == secret.as_bytes())
        })
    }
}

fn insert(
    tx: &rusqlite::Transaction<'_>,
    device: &Device,
    token_hash: &[u8; 32],
    key: Option<&Key>,
) -> rusqlite::Result<()> {
    tx.execute(
        "INSERT INTO devices (id, name, role, scopes, status, token_hash, created, last_seen, endpoint)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            device.id.as_str(),
            device.name,
            role_name(device.role),
            scope_text(&device.scopes),
            match device.status {
                DeviceStatus::Pending => "pending",
                DeviceStatus::Active => "active",
            },
            token_hash.as_slice(),
            device.created,
            device.last_seen,
            key.map(|key| key.to_vec()),
        ],
    )?;
    Ok(())
}
