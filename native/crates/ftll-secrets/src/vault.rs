//! The FTLL Vault (`vault` scheme, `docs/SECRETS.md` §8): FTLL's own store, held by the commander,
//! opened with no passphrase and never prompting.
//!
//! - **At rest:** each secret is sealed with XChaCha20-Poly1305 (RustCrypto `chacha20poly1305`,
//!   audited by NCC Group) under a fresh random 24-byte nonce. The sealing key is
//!   HKDF-SHA256(master key, vault id, `ftll vault v1 seal`). The additional data binds the vault
//!   id, the name, the version and the scope, so a row moved, rolled back or rescoped on disk
//!   doesn't open.
//! - **The key** is a 0600 file in a 0700 folder, written once (exclusive create, sync, hard link
//!   into place) and refused when other users can read it. It relies on FileVault or LUKS at rest:
//!   the threat model says what that does and doesn't cover.
//! - **Aliases:** after the migration copies a keychain or file secret in, the vault answers that
//!   old reference by name ([`SecretStore::accepts`]), so references made before it keep working.
//!
//! Every call blocks (SQLite, the file system): call it from a blocking thread.

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::{
    Metadata, Scheme, SecretError, SecretName, SecretRef, SecretStore, SecretValue, Status, check_value,
    now_ms,
};

/// The vault's folder under the commander's data folder.
pub const FOLDER: &str = "vault";
const KEY_FILE: &str = "key";
const DATABASE: &str = "vault.sqlite";
const KEY_HEADER: &str = "ftll-vault-key/1";
const AAD_TAG: &[u8] = b"ftll-vault/1";
const HKDF_INFO: &[u8] = b"ftll vault v1 seal";
const HKDF_ALIAS: &[u8] = b"ftll vault v1 alias";
const ID_LEN: usize = 16;
const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 24;

// `secure_delete` overwrites freed pages, so a rotated or removed value's ciphertext doesn't
// linger in the file or in an export's online copy of it.
const SCHEMA: &str = "PRAGMA journal_mode = WAL;
     PRAGMA secure_delete = ON;
     CREATE TABLE IF NOT EXISTS secrets (
        name TEXT PRIMARY KEY,
        version INTEGER NOT NULL,
        scope TEXT NOT NULL,
        label TEXT NOT NULL,
        owner TEXT NOT NULL,
        created_ms INTEGER NOT NULL,
        updated_ms INTEGER NOT NULL,
        nonce BLOB NOT NULL,
        sealed BLOB NOT NULL
     );
     CREATE TABLE IF NOT EXISTS aliases (
        scheme TEXT NOT NULL,
        name TEXT NOT NULL,
        tag BLOB NOT NULL,
        PRIMARY KEY (scheme, name)
     );
     CREATE TABLE IF NOT EXISTS migration_tried (
        scheme TEXT NOT NULL,
        name TEXT NOT NULL,
        PRIMARY KEY (scheme, name)
     );";

/// Who may use a secret. Empty lists mean no narrowing: fleet-wide, the default.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scope {
    /// Project ids it may be used in.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<String>,
    /// Machines it may be sent to.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub machines: Vec<String>,
    /// Kinds of agent: `commander`, `pm`, `captain`, `worker`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kinds: Vec<String>,
}

impl Scope {
    pub fn is_fleet_wide(&self) -> bool {
        self.projects.is_empty() && self.machines.is_empty() && self.kinds.is_empty()
    }

    /// The scope as bound into a seal: canonical (sorted, no duplicates) JSON.
    fn canonical(&self) -> String {
        let mut scope = self.clone();
        for list in [&mut scope.projects, &mut scope.machines, &mut scope.kinds] {
            list.sort();
            list.dedup();
        }
        serde_json::to_string(&scope).expect("a scope serializes")
    }
}

struct Keys {
    id: [u8; ID_LEN],
    seal: Zeroizing<[u8; KEY_LEN]>,
    /// Authenticates alias rows: an alias written outside FTLL doesn't count.
    alias: Zeroizing<[u8; KEY_LEN]>,
}

/// The vault, open.
pub struct VaultStore {
    dir: PathBuf,
    keys: Keys,
    conn: Mutex<Connection>,
}

impl std::fmt::Debug for VaultStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "VaultStore({})", self.dir.display())
    }
}

fn failed(what: &str, error: impl std::fmt::Display) -> SecretError {
    SecretError::Failed {
        reason: format!("the vault's {what}: {error}"),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}

fn random<const N: usize>() -> Result<[u8; N], SecretError> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(|error| failed("randomness", error))?;
    Ok(bytes)
}

/// Refuses a path other users can read or write: the vault never falls back to a looser one.
fn private(path: &Path, dir: bool) -> Result<(), SecretError> {
    use std::os::unix::fs::MetadataExt as _;
    let metadata = fs::symlink_metadata(path).map_err(|error| failed("folder", error))?;
    if metadata.file_type().is_symlink() {
        return Err(SecretError::Unavailable {
            reason: format!(
                "{} is a symbolic link; the vault uses only its own files",
                path.display()
            ),
        });
    }
    if metadata.uid() != rustix::process::geteuid().as_raw() {
        return Err(SecretError::Unavailable {
            reason: format!(
                "{} belongs to another user of this machine; the vault uses only files its own user owns",
                path.display()
            ),
        });
    }
    let mode = metadata.permissions().mode();
    if mode & 0o077 != 0 {
        return Err(SecretError::Unavailable {
            reason: format!(
                "{} can be read by other users of this machine (mode {:o}); run `chmod {} {}` and start FTLL again",
                path.display(),
                mode & 0o777,
                if dir { "700" } else { "600" },
                path.display()
            ),
        });
    }
    Ok(())
}

/// Reads the key file, making it first if there is none and no secret is sealed yet. A race
/// between two openers ends with both reading the one that was linked into place first.
fn load_keys(dir: &Path, sealed: bool) -> Result<Keys, SecretError> {
    let path = dir.join(KEY_FILE);
    if !path.exists() && sealed {
        // Never a new key over secrets sealed under the old one: that would mix keys for good.
        return Err(SecretError::Unavailable {
            reason: format!(
                "the vault's key file {} is missing, so FTLL can't open its secrets; put it back from where you keep a copy, or import an export",
                path.display()
            ),
        });
    }
    if !path.exists() {
        let id: [u8; ID_LEN] = random()?;
        let master = Zeroizing::new(random::<KEY_LEN>()?);
        let text = Zeroizing::new(format!("{KEY_HEADER}\n{}\n{}\n", hex(&id), hex(master.as_ref())));
        let staged = dir.join(format!(".key-{}", hex(&random::<8>()?)));
        {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&staged)
                .map_err(|error| failed("key file", error))?;
            file.write_all(text.as_bytes())
                .map_err(|error| failed("key file", error))?;
            file.sync_all().map_err(|error| failed("key file", error))?;
        }
        // A hard link never replaces an existing key: the loser of a race keeps the winner's.
        let linked = fs::hard_link(&staged, &path);
        let _ = fs::remove_file(&staged);
        match linked {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(failed("key file", error)),
        }
        // The link survives a crash only once the folder is synced.
        fs::File::open(dir)
            .and_then(|folder| folder.sync_all())
            .map_err(|error| failed("folder", error))?;
    }
    private(&path, false)?;
    let text = Zeroizing::new(fs::read_to_string(&path).map_err(|error| failed("key file", error))?);
    let mut lines = text.lines();
    let damaged = || SecretError::Unavailable {
        reason: format!(
            "the vault's key file {} is damaged, so FTLL can't open the vault; restore it from where you keep a copy, or import an export",
            path.display()
        ),
    };
    if lines.next() != Some(KEY_HEADER) {
        return Err(damaged());
    }
    let id = lines
        .next()
        .and_then(unhex)
        .filter(|id| id.len() == ID_LEN)
        .ok_or_else(damaged)?;
    let master = Zeroizing::new(
        lines
            .next()
            .and_then(unhex)
            .filter(|key| key.len() == KEY_LEN)
            .ok_or_else(damaged)?,
    );
    let mut id_bytes = [0u8; ID_LEN];
    id_bytes.copy_from_slice(&id);
    // The sealing key: HKDF-SHA256 over the master key, salted with the vault's id.
    let salt = aws_lc_rs::hkdf::Salt::new(aws_lc_rs::hkdf::HKDF_SHA256, &id_bytes);
    let prk = salt.extract(&master);
    let okm = prk
        .expand(&[HKDF_INFO], aws_lc_rs::hkdf::HKDF_SHA256)
        .map_err(|_| failed("key", "HKDF failed"))?;
    let mut seal = Zeroizing::new([0u8; KEY_LEN]);
    okm.fill(seal.as_mut())
        .map_err(|_| failed("key", "HKDF failed"))?;
    let okm = prk
        .expand(&[HKDF_ALIAS], aws_lc_rs::hkdf::HKDF_SHA256)
        .map_err(|_| failed("key", "HKDF failed"))?;
    let mut alias = Zeroizing::new([0u8; KEY_LEN]);
    okm.fill(alias.as_mut())
        .map_err(|_| failed("key", "HKDF failed"))?;
    Ok(Keys {
        id: id_bytes,
        seal,
        alias,
    })
}

/// Whether `db` already holds a sealed secret. Read-only, so it never makes the file.
fn holds_secrets(db: &Path) -> bool {
    let Ok(conn) = Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY) else {
        return false;
    };
    conn.query_row("SELECT EXISTS (SELECT 1 FROM secrets)", [], |row| {
        row.get::<_, bool>(0)
    })
    .unwrap_or(false)
}

/// The message an alias tag covers: the vault, the old store and the name.
fn alias_message(id: &[u8; ID_LEN], scheme: Scheme, name: &str) -> Vec<u8> {
    let mut message = Vec::with_capacity(ID_LEN + name.len() + 16);
    message.extend_from_slice(id);
    message.push(0);
    message.extend_from_slice(scheme.as_str().as_bytes());
    message.push(0);
    message.extend_from_slice(name.as_bytes());
    message
}

fn aad(id: &[u8; ID_LEN], name: &str, version: u64, scope: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(AAD_TAG.len() + ID_LEN + name.len() + scope.len() + 16);
    out.extend_from_slice(AAD_TAG);
    out.push(0);
    out.extend_from_slice(id);
    out.push(0);
    out.extend_from_slice(name.as_bytes());
    out.push(0);
    out.extend_from_slice(&version.to_be_bytes());
    out.push(0);
    out.extend_from_slice(scope.as_bytes());
    out
}

impl VaultStore {
    /// Opens the vault in `<data>/vault`, making the folder, the key and the database on first use.
    pub fn open(data: &Path) -> Result<Self, SecretError> {
        let dir = data.join(FOLDER);
        if !dir.exists() {
            fs::create_dir_all(data).map_err(|error| failed("folder", error))?;
            match fs::DirBuilder::new().mode(0o700).create(&dir) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(failed("folder", error)),
            }
        }
        private(&dir, true)?;
        // At every open, not only the first: a vault that came in an import is excluded too.
        exclude_from_backups(&dir);
        let db = dir.join(DATABASE);
        let keys = load_keys(&dir, db.exists() && holds_secrets(&db))?;
        if !db.exists() {
            let _ = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&db);
        }
        private(&db, false)?;
        let conn = Connection::open(&db).map_err(|error| failed("database", error))?;
        conn.busy_timeout(std::time::Duration::from_secs(10))
            .map_err(|error| failed("database", error))?;
        // Setting WAL mode takes the database exclusively and doesn't wait on the busy timeout, so
        // openers racing on a fresh vault retry it, for at most the busy timeout.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            match conn.execute_batch(SCHEMA) {
                Ok(()) => break,
                Err(rusqlite::Error::SqliteFailure(error, _))
                    if error.code == rusqlite::ErrorCode::DatabaseBusy
                        && std::time::Instant::now() < deadline =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                Err(error) => return Err(failed("database", error)),
            }
        }
        // The WAL and shared-memory files SQLite makes beside it start 0600 too.
        for extra in ["-wal", "-shm"] {
            let path = dir.join(format!("{DATABASE}{extra}"));
            if path.exists() {
                let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
            }
        }
        Ok(Self {
            dir,
            keys,
            conn: Mutex::new(conn),
        })
    }

    /// The folder it lives in.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn conn(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn alias_key(&self) -> aws_lc_rs::hmac::Key {
        aws_lc_rs::hmac::Key::new(aws_lc_rs::hmac::HMAC_SHA256, self.keys.alias.as_ref())
    }

    fn cipher(&self) -> XChaCha20Poly1305 {
        XChaCha20Poly1305::new_from_slice(self.keys.seal.as_ref()).expect("a 32-byte key")
    }

    fn seal(
        &self,
        name: &str,
        version: u64,
        scope: &str,
        value: &SecretValue,
    ) -> Result<(Vec<u8>, Vec<u8>), SecretError> {
        let nonce: [u8; NONCE_LEN] = random()?;
        let aad = aad(&self.keys.id, name, version, scope);
        let sealed = self
            .cipher()
            .encrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: value.expose().as_bytes(),
                    aad: &aad,
                },
            )
            .map_err(|_| failed("cipher", "sealing failed"))?;
        Ok((nonce.to_vec(), sealed))
    }

    fn open_row(
        &self,
        name: &str,
        version: u64,
        scope: &str,
        nonce: &[u8],
        sealed: &[u8],
    ) -> Result<SecretValue, SecretError> {
        let tampered = || SecretError::Unavailable {
            reason: format!(
                "the vault's copy of {name} doesn't open: it was changed outside FTLL, or the key file isn't the one it was sealed with. Set it again."
            ),
        };
        let nonce: [u8; NONCE_LEN] = nonce.try_into().map_err(|_| tampered())?;
        let aad = aad(&self.keys.id, name, version, scope);
        let plain = Zeroizing::new(
            self.cipher()
                .decrypt(
                    &XNonce::from(nonce),
                    Payload {
                        msg: sealed,
                        aad: &aad,
                    },
                )
                .map_err(|_| tampered())?,
        );
        let text = std::str::from_utf8(&plain).map_err(|_| tampered())?;
        Ok(SecretValue::new(text))
    }

    fn row(&self, name: &str) -> Result<Option<Row>, SecretError> {
        self.conn()
            .query_row(
                "SELECT version, scope, label, owner, created_ms, updated_ms, nonce, sealed FROM secrets WHERE name = ?1",
                [name],
                |row| {
                    Ok(Row {
                        version: row.get::<_, i64>(0)? as u64,
                        scope: row.get(1)?,
                        label: row.get(2)?,
                        owner: row.get(3)?,
                        created_ms: row.get::<_, i64>(4)? as u64,
                        updated_ms: row.get::<_, i64>(5)? as u64,
                        nonce: row.get(6)?,
                        sealed: row.get(7)?,
                    })
                },
            )
            .optional()
            .map_err(|error| failed("database", error))
    }

    fn reference(&self, name: &SecretName, row: &Row) -> SecretRef {
        SecretRef {
            scheme: Scheme::Vault,
            name: name.clone(),
            version: row.version,
            metadata: Metadata {
                label: row.label.clone(),
                owner: row.owner.clone(),
                created_ms: row.created_ms,
                updated_ms: row.updated_ms,
            },
        }
    }

    /// Copies a secret in from another store, and answers that store's reference to it by name
    /// from now on. A name the vault already has is aliased only when the values are the same:
    /// otherwise the old reference would quietly get another secret, so it's refused
    /// ([`SecretError::Exists`]) and left to the user. Running it twice changes nothing.
    pub fn import(&self, from: &SecretRef, value: &SecretValue) -> Result<SecretRef, SecretError> {
        let reference = match self.put(&from.name, value, from.metadata.clone()) {
            Ok(reference) => reference,
            Err(SecretError::Exists { .. }) => {
                let row = self
                    .row(from.name.as_str())?
                    .ok_or_else(|| SecretError::NotFound {
                        name: from.name.clone(),
                    })?;
                let held = self.open_row(
                    from.name.as_str(),
                    row.version,
                    &row.scope,
                    &row.nonce,
                    &row.sealed,
                )?;
                if held.expose() != value.expose() {
                    return Err(SecretError::Exists {
                        name: from.name.clone(),
                    });
                }
                self.reference(&from.name, &row)
            }
            Err(error) => return Err(error),
        };
        if from.scheme != Scheme::Vault {
            let tag = aws_lc_rs::hmac::sign(
                &self.alias_key(),
                &alias_message(&self.keys.id, from.scheme, from.name.as_str()),
            );
            self.conn()
                .execute(
                    "INSERT OR REPLACE INTO aliases (scheme, name, tag) VALUES (?1, ?2, ?3)",
                    params![from.scheme.as_str(), from.name.as_str(), tag.as_ref()],
                )
                .map_err(|error| failed("database", error))?;
        }
        Ok(reference)
    }

    /// Whether the migration already tried `reference`, so it never asks the keychain twice.
    pub fn tried(&self, reference: &SecretRef) -> bool {
        self.conn()
            .query_row(
                "SELECT 1 FROM migration_tried WHERE scheme = ?1 AND name = ?2",
                params![reference.scheme.as_str(), reference.name.as_str()],
                |_| Ok(()),
            )
            .optional()
            .ok()
            .flatten()
            .is_some()
    }

    /// Records that the migration tried `reference`.
    pub fn mark_tried(&self, reference: &SecretRef) -> Result<(), SecretError> {
        self.conn()
            .execute(
                "INSERT OR IGNORE INTO migration_tried (scheme, name) VALUES (?1, ?2)",
                params![reference.scheme.as_str(), reference.name.as_str()],
            )
            .map(drop)
            .map_err(|error| failed("database", error))
    }

    /// Read the reference, policy and value from one authenticated row. A change between
    /// separate scope and value reads must never authorize a different value.
    pub fn scoped(&self, name: &SecretName) -> Result<(SecretRef, Scope, SecretValue), SecretError> {
        let row = self
            .row(name.as_str())?
            .ok_or_else(|| SecretError::NotFound { name: name.clone() })?;
        let value = self.open_row(name.as_str(), row.version, &row.scope, &row.nonce, &row.sealed)?;
        let scope = serde_json::from_str(&row.scope).map_err(|error| failed("scope", error))?;
        Ok((self.reference(name, &row), scope, value))
    }

    /// Bind access to the first seal, before the value can be used.
    pub fn put_scoped(
        &self,
        name: &SecretName,
        value: &SecretValue,
        metadata: Metadata,
        scope: &Scope,
    ) -> Result<SecretRef, SecretError> {
        check_value(value)?;
        let now = now_ms();
        let scope = scope.canonical();
        let (nonce, sealed) = self.seal(name.as_str(), 1, &scope, value)?;
        let inserted = self
            .conn()
            .execute(
                "INSERT OR IGNORE INTO secrets (name, version, scope, label, owner, created_ms, updated_ms, nonce, sealed)
                 VALUES (?1, 1, ?2, ?3, ?4, ?5, ?5, ?6, ?7)",
                params![name.as_str(), scope, metadata.label, metadata.owner, now as i64, nonce, sealed],
            )
            .map_err(|error| failed("database", error))?;
        if inserted == 0 {
            return Err(SecretError::Exists { name: name.clone() });
        }
        Ok(SecretRef {
            scheme: Scheme::Vault,
            name: name.clone(),
            version: 1,
            metadata: Metadata {
                created_ms: now,
                updated_ms: now,
                ..metadata
            },
        })
    }

    /// Who may use the named secret.
    pub fn scope(&self, name: &SecretName) -> Result<Scope, SecretError> {
        self.scoped(name).map(|(_, scope, _)| scope)
    }

    /// Narrows or widens who may use `name`. The value is sealed again, bound to the new scope.
    pub fn set_scope(&self, name: &SecretName, scope: &Scope) -> Result<(), SecretError> {
        let row = self
            .row(name.as_str())?
            .ok_or_else(|| SecretError::NotFound { name: name.clone() })?;
        let value = self.open_row(name.as_str(), row.version, &row.scope, &row.nonce, &row.sealed)?;
        let canonical = scope.canonical();
        // A new version, so the row from before the change can't be put back and still be current.
        let version = row.version + 1;
        let (nonce, sealed) = self.seal(name.as_str(), version, &canonical, &value)?;
        let changed = self
            .conn()
            .execute(
                "UPDATE secrets SET version = ?7, scope = ?2, nonce = ?3, sealed = ?4, updated_ms = ?5 WHERE name = ?1 AND version = ?6",
                params![name.as_str(), canonical, nonce, sealed, now_ms() as i64, row.version as i64, version as i64],
            )
            .map_err(|error| failed("database", error))?;
        if changed == 0 {
            return Err(SecretError::Failed {
                reason: format!("{name} changed while its scope was being set; try again"),
            });
        }
        Ok(())
    }

    /// Every secret's reference and scope, by name. Never a value.
    pub fn list(&self) -> Result<Vec<(SecretRef, Scope)>, SecretError> {
        let names: Vec<String> = {
            let conn = self.conn();
            let mut statement = conn
                .prepare("SELECT name FROM secrets ORDER BY name")
                .map_err(|error| failed("database", error))?;
            let rows = statement
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(|error| failed("database", error))?;
            rows.collect::<rusqlite::Result<_>>()
                .map_err(|error| failed("database", error))?
        };
        let mut out = Vec::new();
        for name in names {
            let Ok(name) = SecretName::new(name) else { continue };
            if let Some(row) = self.row(name.as_str())? {
                self.open_row(name.as_str(), row.version, &row.scope, &row.nonce, &row.sealed)?;
                let scope = serde_json::from_str(&row.scope).map_err(|error| failed("scope", error))?;
                out.push((self.reference(&name, &row), scope));
            }
        }
        Ok(out)
    }

    fn aliased(&self, reference: &SecretRef) -> bool {
        let tag: Option<Vec<u8>> = self
            .conn()
            .query_row(
                "SELECT tag FROM aliases WHERE scheme = ?1 AND name = ?2",
                params![reference.scheme.as_str(), reference.name.as_str()],
                |row| row.get(0),
            )
            .optional()
            .ok()
            .flatten();
        tag.is_some_and(|tag| {
            let message = alias_message(&self.keys.id, reference.scheme, reference.name.as_str());
            aws_lc_rs::hmac::verify(&self.alias_key(), &message, &tag).is_ok()
        })
    }

    fn check(&self, reference: &SecretRef) -> Result<(), SecretError> {
        if self.accepts(reference) {
            Ok(())
        } else {
            Err(SecretError::WrongStore {
                reference: reference.to_string(),
                wanted: reference.scheme,
                store: Scheme::Vault,
            })
        }
    }
}

/// Refuses a row older than a reference already handed out: the vault was rolled back.
fn rolled_back(reference: &SecretRef, row: &Row) -> Result<(), SecretError> {
    if reference.version > row.version {
        return Err(SecretError::Unavailable {
            reason: format!(
                "the vault holds version {} of {} but version {} was handed out: the vault was rolled back. Set it again.",
                row.version, reference.name, reference.version
            ),
        });
    }
    Ok(())
}

struct Row {
    version: u64,
    scope: String,
    label: String,
    owner: String,
    created_ms: u64,
    updated_ms: u64,
    nonce: Vec<u8>,
    sealed: Vec<u8>,
}

/// Keeps the vault out of Time Machine: its secrets travel only sealed in an export. Best effort,
/// and on its own thread: `tmutil` can take seconds, and opening the vault never waits for it.
fn exclude_from_backups(dir: &Path) {
    if cfg!(target_os = "macos") {
        let dir = dir.to_owned();
        std::thread::spawn(move || {
            let _ = std::process::Command::new("tmutil")
                .arg("addexclusion")
                .arg(&dir)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        });
    }
}

impl SecretStore for VaultStore {
    fn scheme(&self) -> Scheme {
        Scheme::Vault
    }

    fn describe(&self) -> String {
        "the FTLL Vault (key file on this machine)".into()
    }

    fn status(&self) -> Status {
        match self.conn().query_row("SELECT 1", [], |_| Ok(())) {
            Ok(()) => Status::Ok,
            Err(error) => Status::Unavailable {
                reason: format!("the vault's database: {error}"),
            },
        }
    }

    fn accepts(&self, reference: &SecretRef) -> bool {
        reference.scheme == Scheme::Vault
            || (matches!(reference.scheme, Scheme::Keychain | Scheme::File) && self.aliased(reference))
    }

    fn resolve(&self, reference: &SecretRef) -> Result<SecretValue, SecretError> {
        self.check(reference)?;
        let row = self
            .row(reference.name.as_str())?
            .ok_or_else(|| SecretError::NotFound {
                name: reference.name.clone(),
            })?;
        rolled_back(reference, &row)?;
        self.open_row(
            reference.name.as_str(),
            row.version,
            &row.scope,
            &row.nonce,
            &row.sealed,
        )
    }

    fn put(
        &self,
        name: &SecretName,
        value: &SecretValue,
        metadata: Metadata,
    ) -> Result<SecretRef, SecretError> {
        self.put_scoped(name, value, metadata, &Scope::default())
    }

    fn rotate(&self, reference: &SecretRef, value: &SecretValue) -> Result<SecretRef, SecretError> {
        self.check(reference)?;
        check_value(value)?;
        let name = reference.name.as_str();
        let row = self.row(name)?.ok_or_else(|| SecretError::NotFound {
            name: reference.name.clone(),
        })?;
        rolled_back(reference, &row)?;
        // A rotation must never carry an edited policy into a new, genuine seal.
        self.open_row(name, row.version, &row.scope, &row.nonce, &row.sealed)?;
        let version = row.version + 1;
        let now = now_ms();
        let (nonce, sealed) = self.seal(name, version, &row.scope, value)?;
        // Only from the version read: two rotations racing can't both land on the same version.
        let changed = self
            .conn()
            .execute(
                "UPDATE secrets SET version = ?2, nonce = ?3, sealed = ?4, updated_ms = ?5 WHERE name = ?1 AND version = ?6",
                params![name, version as i64, nonce, sealed, now as i64, row.version as i64],
            )
            .map_err(|error| failed("database", error))?;
        if changed == 0 {
            return Err(SecretError::Failed {
                reason: format!("{name} was replaced at the same moment; try again"),
            });
        }
        let mut next = self.reference(
            &reference.name,
            &Row {
                version,
                updated_ms: now,
                ..row
            },
        );
        next.scheme = reference.scheme;
        Ok(next)
    }

    fn delete(&self, reference: &SecretRef) -> Result<(), SecretError> {
        if !self.accepts(reference) && reference.scheme != Scheme::Vault {
            return self.check(reference);
        }
        let conn = self.conn();
        conn.execute("DELETE FROM secrets WHERE name = ?1", [reference.name.as_str()])
            .map_err(|error| failed("database", error))?;
        conn.execute("DELETE FROM aliases WHERE name = ?1", [reference.name.as_str()])
            .map_err(|error| failed("database", error))?;
        Ok(())
    }
}
