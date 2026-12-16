//! The commander's secret store (K2, `docs/SECRETS.md`): where secrets kept by reference live.
//!
//! - The operator's choice of store (FTLL Vault or an external helper) is a row
//!   in the `secrets` subject, so it moves with the commander's database.
//! - Every reference made through [`Commander::secrets`] is recorded there too (never a value), so
//!   Settings › Secrets can list them and a moved commander can say which it can't read.
//!
//! Callers keep a [`SecretRef`] in their own state and resolve it from a blocking thread, only for
//! as long as one use needs it, and **never while holding the commander's lock**: the recording
//! takes it.

pub(crate) mod delivery;
pub(crate) mod tool;

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

use ftll_protocol::placement::Delivery;
use ftll_protocol::secret::{Command, Info, Overview, Readable, Reply, Status, Store};
use ftll_protocol::{ErrorCode, RpcError};
use ftll_secrets::deadbolt::{DeadboltConfig, DeadboltStore};
use ftll_secrets::helper::{HelperConfig, HelperStore};
use ftll_secrets::keychain::KeychainStore;
use ftll_secrets::{Metadata, SecretError, SecretName, SecretRef, SecretStore, SecretValue};
use ftll_store::Subject;
use rusqlite::{Connection, OptionalExtension, params};

use crate::Commander;
use crate::server::Inner;

/// The secrets subject. A step on main never changes.
pub const SECRETS: Subject = Subject {
    name: "secrets",
    steps: &[
        // 1: the store the operator chose (one row; none is the keychain), and every reference.
        "
    CREATE TABLE secret_store (id INTEGER PRIMARY KEY CHECK (id = 1), store TEXT NOT NULL);
    CREATE TABLE secret_refs (
        scheme TEXT NOT NULL,
        name TEXT NOT NULL,
        reference TEXT NOT NULL,
        PRIMARY KEY (scheme, name)
    );
    ",
        // 2: a use names a dispatch, never its payload. Claims survive a commander restart.
        "CREATE TABLE secret_uses (
             id INTEGER PRIMARY KEY, name TEXT NOT NULL, details TEXT NOT NULL
         );
         CREATE INDEX secret_uses_by_name ON secret_uses(name, id);
         CREATE TABLE secret_dispatch (request TEXT PRIMARY KEY, at INTEGER NOT NULL);",
    ],
    legacy: &[],
};

/// The store the operator chose, from the database.
pub fn chosen(conn: &Connection) -> rusqlite::Result<Store> {
    let text: Option<String> = conn
        .query_row("SELECT store FROM secret_store WHERE id = 1", [], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(text
        .and_then(|text| serde_json::from_str(&text).ok())
        // Leave old references visible for re-entry without launching a retired helper.
        .filter(|store| !matches!(store, Store::Deadbolt { .. } | Store::Keychain))
        // The FTLL Vault (K3) is the default: a commander that never chose a store uses it.
        .unwrap_or(Store::Vault))
}

fn choose(conn: &Connection, store: &Store) -> rusqlite::Result<()> {
    let text = serde_json::to_string(store).expect("a store serializes");
    conn.execute(
        "INSERT INTO secret_store (id, store) VALUES (1, ?1) ON CONFLICT (id) DO UPDATE SET store = ?1",
        params![text],
    )?;
    Ok(())
}

fn references(conn: &Connection) -> rusqlite::Result<Vec<SecretRef>> {
    let mut statement = conn.prepare("SELECT reference FROM secret_refs ORDER BY name, scheme")?;
    let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        // A row this build can't read (a newer scheme) is left alone, not dropped.
        if let Ok(reference) = serde_json::from_str(&row?) {
            out.push(reference);
        }
    }
    Ok(out)
}

pub(crate) fn record(conn: &Connection, reference: &SecretRef) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT INTO secret_refs (scheme, name, reference) VALUES (?1, ?2, ?3)
         ON CONFLICT (scheme, name) DO UPDATE SET reference = ?3",
        params![
            reference.scheme.as_str(),
            reference.name.as_str(),
            serde_json::to_string(reference).expect("a reference serializes")
        ],
    )?;
    Ok(())
}

pub(crate) fn forget(conn: &Connection, reference: &SecretRef) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM secret_refs WHERE scheme = ?1 AND name = ?2",
        params![reference.scheme.as_str(), reference.name.as_str()],
    )?;
    Ok(())
}

/// The store `choice` names, with the keychain's file store under `dir`.
pub fn open(choice: &Store, dir: &Path) -> Arc<dyn SecretStore> {
    match choice {
        // The FTLL Vault (K3). A vault that won't open fails closed, saying why.
        #[cfg(unix)]
        Store::Vault => match ftll_secrets::vault::VaultStore::open(dir) {
            Ok(vault) => Arc::new(vault),
            Err(error) => Arc::new(Unopened(error.to_string())),
        },
        #[cfg(not(unix))]
        Store::Vault => Arc::new(Unopened("the FTLL Vault needs macOS or Linux".into())),
        Store::Keychain => Arc::new(KeychainStore::open(dir)),
        Store::Helper { argv } => Arc::new(HelperStore::new(HelperConfig { argv: argv.clone() })),
        Store::Deadbolt { program, vault } => Arc::new(DeadboltStore::new(DeadboltConfig {
            program: PathBuf::from(program),
            vault: vault.clone(),
            env: Vec::new(),
        })),
    }
}

/// A store that couldn't open: every call fails closed with why.
struct Unopened(String);

impl Unopened {
    fn error(&self) -> SecretError {
        SecretError::Unavailable {
            reason: self.0.clone(),
        }
    }
}

impl SecretStore for Unopened {
    fn scheme(&self) -> ftll_secrets::Scheme {
        ftll_secrets::Scheme::Vault
    }
    fn describe(&self) -> String {
        "the FTLL Vault".into()
    }
    fn status(&self) -> ftll_secrets::Status {
        ftll_secrets::Status::Unavailable {
            reason: self.0.clone(),
        }
    }
    fn resolve(&self, _: &SecretRef) -> Result<SecretValue, SecretError> {
        Err(self.error())
    }
    fn put(&self, _: &SecretName, _: &SecretValue, _: Metadata) -> Result<SecretRef, SecretError> {
        Err(self.error())
    }
    fn rotate(&self, _: &SecretRef, _: &SecretValue) -> Result<SecretRef, SecretError> {
        Err(self.error())
    }
    fn delete(&self, _: &SecretRef) -> Result<(), SecretError> {
        Err(self.error())
    }
}

/// The active store, and the lock the recording takes.
pub struct Secrets {
    dir: PathBuf,
    store: RwLock<(Store, Arc<dyn SecretStore>)>,
    provider_edit: Mutex<()>,
    host: Arc<str>,
    inner: Arc<Mutex<Inner>>,
}

impl Secrets {
    pub(crate) fn new(dir: &Path, choice: Store, inner: Arc<Mutex<Inner>>, host: &str) -> Self {
        let store = open(&choice, dir);
        Self {
            dir: dir.to_owned(),
            store: RwLock::new((choice, store)),
            provider_edit: Mutex::new(()),
            host: host.into(),
            inner,
        }
    }

    fn active(&self) -> (Store, Arc<dyn SecretStore>) {
        self.store.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The active store, recording every reference it makes, rotates or forgets.
    pub fn store(&self) -> Arc<dyn SecretStore> {
        let (choice, store) = self.active();
        Arc::new(Recorded {
            store,
            helper: delivery::helper_key(&choice),
            host: self.host.clone(),
            inner: self.inner.clone(),
        })
    }

    /// Makes `store` the active one, as `choice` (tests use a memory store).
    pub fn set(&self, choice: Store, store: Arc<dyn SecretStore>) {
        *self.store.write().unwrap_or_else(PoisonError::into_inner) = (choice, store);
    }

    fn run<T>(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T, SecretError> {
        let inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        f(inner.core.conn()).map_err(|error| SecretError::Failed {
            reason: format!("the construct's database: {error}"),
        })
    }

    /// The page: the store, its status and every secret's state. Blocking: it asks the store
    /// about each secret (each value is dropped at once).
    pub fn overview(&self) -> Result<Overview, SecretError> {
        let (choice, store) = self.active();
        let status = store.status();
        let blocked = SecretError::from_status(status.clone()).map(|error| error.to_string());
        let (references, revisions, previous_host) = self.run(|conn| {
            let mut stmt =
                conn.prepare("SELECT name, version FROM config_secrets WHERE length(sealed) = 0")?;
            let revisions = stmt
                .query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, u64>(1)?)))?
                .collect::<rusqlite::Result<std::collections::HashMap<_, _>>>()?;
            Ok((
                references(conn)?,
                revisions,
                delivery::previous_host(conn, &choice, &self.host)?,
            ))
        })?;
        // Choosing a provider helper never moves loadout secrets out of the Vault.
        let vault = (choice != Store::Vault && !revisions.is_empty()).then(|| open(&Store::Vault, &self.dir));
        let secrets = references
            .into_iter()
            .map(|reference| {
                let revision = if reference.scheme == ftll_secrets::Scheme::Vault {
                    revisions.get(reference.name.as_str()).copied()
                } else {
                    None
                };
                let agent_store = vault.as_ref().filter(|_| revision.is_some());
                let source = agent_store.unwrap_or(&store);
                let readable = if !source.accepts(&reference) {
                    Readable::Elsewhere
                } else if let Some(message) = blocked.as_ref().filter(|_| agent_store.is_none()) {
                    Readable::Blocked {
                        message: message.clone(),
                    }
                } else {
                    match source.resolve(&reference) {
                        Ok(_) => Readable::Ok,
                        Err(SecretError::NotFound { .. }) => Readable::Missing,
                        Err(error) => Readable::Blocked {
                            message: error.to_string(),
                        },
                    }
                };
                Info {
                    scheme: reference.scheme.to_string(),
                    name: reference.name.to_string(),
                    version: reference.version,
                    revision,
                    label: reference.metadata.label,
                    owner: reference.metadata.owner,
                    created_ms: reference.metadata.created_ms,
                    updated_ms: reference.metadata.updated_ms,
                    readable,
                }
            })
            .collect();
        Ok(Overview {
            portable: store.scheme().survives_a_move(),
            previous_host,
            store: choice,
            describe: store.describe(),
            status: match status {
                ftll_secrets::Status::Ok => Status::Ok,
                ftll_secrets::Status::Locked { hint } => Status::Locked { hint },
                ftll_secrets::Status::Unavailable { reason } => Status::Unavailable { reason },
                ftll_secrets::Status::NotAuthorized { hint } => Status::NotAuthorized { hint },
            },
            secrets,
        })
    }

    // Repos, not folders (G1)
    /// The value of the secret called `name` in the active store, if it has one. Blocking.
    pub fn value_of(&self, name: &str) -> Option<String> {
        let name = ftll_secrets::SecretName::new(name).ok()?;
        let store = self.store();
        let reference = self
            .run(references)
            .ok()?
            .into_iter()
            .find(|reference| reference.name == name && store.accepts(reference))?;
        store
            .resolve(&reference)
            .ok()
            .map(|value| value.expose().to_owned())
    }

    // Issues agents file (I1)
    /// The value of every secret recorded in the active store, to take out of what agents
    /// report. An error when there are some and the store won't answer.
    pub fn values(&self) -> Result<Vec<SecretValue>, SecretError> {
        let store = self.active().1;
        let held: Vec<SecretRef> = self
            .run(references)?
            .into_iter()
            .filter(|reference| store.accepts(reference))
            .collect();
        let mut out = Vec::new();
        for reference in &held {
            match store.resolve(reference) {
                Ok(value) => out.push(value),
                Err(SecretError::NotFound { .. }) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(out)
    }

    // The FTLL Vault (K3)
    /// Copies every keychain or file secret this commander has a reference to into the Vault,
    /// when the Vault is the active store (`docs/SECRETS.md` §8.6). The keychain entries stay. A
    /// secret already copied is skipped, so this runs at every start and does work once.
    /// Returns how many it copied and the names it couldn't read (never a value). Blocking.
    #[cfg(unix)]
    pub fn migrate(&self) -> (usize, Vec<String>) {
        use ftll_secrets::Scheme;
        if self.active().0 != Store::Vault {
            return (0, Vec::new());
        }
        let Ok(vault) = ftll_secrets::vault::VaultStore::open(&self.dir) else {
            return (0, Vec::new());
        };
        let Ok(known) = self.run(references) else {
            return (0, Vec::new());
        };
        let mut copied = 0;
        let mut left = Vec::new();
        for reference in known {
            // Each old secret is tried once, ever: a keychain read can ask the user, and a "Deny"
            // must not come back at every start. What wasn't copied shows in Settings › Secrets.
            if !matches!(reference.scheme, Scheme::Keychain | Scheme::File)
                || vault.accepts(&reference)
                || vault.tried(&reference)
            {
                continue;
            }
            if vault.mark_tried(&reference).is_err() {
                left.push(reference.name.to_string());
                continue;
            }
            let from = if reference.scheme == Scheme::File {
                KeychainStore::file(&self.dir)
            } else {
                KeychainStore::open(&self.dir)
            };
            match from
                .resolve(&reference)
                .and_then(|value| vault.import(&reference, &value))
            {
                Ok(_) => copied += 1,
                Err(error) => {
                    tracing::warn!(secret = %reference.name, "couldn't copy a secret into the vault: {error}");
                    left.push(reference.name.to_string());
                }
            }
        }
        (copied, left)
    }

    /// Keeps secrets in `choice` from now on, durably.
    pub fn use_store(&self, choice: Store) -> Result<(), SecretError> {
        if matches!(choice, Store::Deadbolt { .. } | Store::Keychain) {
            return Err(SecretError::Unavailable {
                reason: "This store has retired. Use the FTLL Vault.".into(),
            });
        }
        self.run(|conn| choose(conn, &choice))?;
        let store = open(&choice, &self.dir);
        self.set(choice, store);
        Ok(())
    }

    /// Sets `name` in the active store: rotates it if it's there, files it if not (keeping the
    /// label and owner of a reference kept elsewhere).
    pub fn set_value(&self, name: &SecretName, value: &SecretValue) -> Result<(), SecretError> {
        let store = self.store();
        let known = self.run(references)?;
        let here = known
            .iter()
            .find(|reference| reference.name == *name && store.accepts(reference));
        if let Some(reference) = here {
            match store.rotate(reference, value) {
                Err(SecretError::NotFound { .. }) => {}
                done => return done.map(drop),
            }
        }
        let metadata = known
            .iter()
            .find(|reference| reference.name == *name)
            .map(|reference| Metadata {
                label: reference.metadata.label.clone(),
                owner: reference.metadata.owner.clone(),
                ..Metadata::default()
            })
            .unwrap_or_default();
        match store.put(name, value, metadata.clone()) {
            // Filed by someone without a reference here (a crash before the row): replace it.
            Err(SecretError::Exists { .. }) => store
                .rotate(
                    &SecretRef {
                        scheme: store.scheme(),
                        name: name.clone(),
                        version: 1,
                        metadata,
                    },
                    value,
                )
                .map(drop),
            done => done.map(drop),
        }
    }

    /// Forgets every secret named `name`, wherever its reference points that this commander can
    /// reach, and drops the references.
    pub fn remove(&self, name: &SecretName) -> Result<(), SecretError> {
        let store = self.store();
        for reference in self.run(references)? {
            if reference.name != *name {
                continue;
            }
            if store.accepts(&reference) {
                store.delete(&reference)?;
                // The FTLL Vault (K3): a migrated file secret's original copy goes too, so a
                // removed value doesn't linger in the clear. (A keychain one stays: deleting it
                // can ask the user. Rotate it at its provider.)
                if reference.scheme == ftll_secrets::Scheme::File {
                    let _ = KeychainStore::file(&self.dir).delete(&reference);
                }
            } else {
                // Its store isn't this one: drop only the reference.
                self.run(|conn| forget(conn, &reference))?;
            }
        }
        Ok(())
    }
}

/// A store that records the references it makes in the commander's database.
struct Recorded {
    helper: Option<String>,
    host: Arc<str>,
    store: Arc<dyn SecretStore>,
    inner: Arc<Mutex<Inner>>,
}

impl Recorded {
    fn write(&self, f: impl FnOnce(&Connection) -> rusqlite::Result<()>) -> Result<(), SecretError> {
        let inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let conn = inner.core.conn();
        f(conn)
            .and_then(|()| match &self.helper {
                Some(key) => delivery::helper_used(conn, key, &self.host),
                None => Ok(()),
            })
            .map_err(|error| SecretError::Failed {
                reason: format!("the construct's database: {error}"),
            })
    }
}

impl SecretStore for Recorded {
    fn scheme(&self) -> ftll_secrets::Scheme {
        self.store.scheme()
    }

    fn describe(&self) -> String {
        self.store.describe()
    }

    fn status(&self) -> ftll_secrets::Status {
        self.store.status()
    }

    fn resolve(&self, reference: &SecretRef) -> Result<SecretValue, SecretError> {
        let value = self.store.resolve(reference)?;
        // Only consumers use this wrapper. Overview probes the underlying store
        // directly, so opening Settings cannot erase a move.
        if self.helper.is_some() {
            self.write(|_| Ok(()))?;
        }
        Ok(value)
    }

    fn accepts(&self, reference: &SecretRef) -> bool {
        self.store.accepts(reference)
    }

    fn put(
        &self,
        name: &SecretName,
        value: &SecretValue,
        metadata: Metadata,
    ) -> Result<SecretRef, SecretError> {
        let reference = self.store.put(name, value, metadata)?;
        self.write(|conn| record(conn, &reference))?;
        Ok(reference)
    }

    fn rotate(&self, reference: &SecretRef, value: &SecretValue) -> Result<SecretRef, SecretError> {
        let next = self.store.rotate(reference, value)?;
        self.write(|conn| record(conn, &next))?;
        Ok(next)
    }

    fn delete(&self, reference: &SecretRef) -> Result<(), SecretError> {
        self.store.delete(reference)?;
        self.write(|conn| forget(conn, reference))
    }
}

fn refused(error: SecretError) -> RpcError {
    let code = if error.is_access() {
        ErrorCode::Conflict
    } else {
        ErrorCode::BadRequest
    };
    RpcError::new(code, error.to_string())
}

/// Answers one `secret.*` command from an app.
pub async fn command(
    commander: &Arc<Commander>,
    id: ftll_protocol::RequestId,
    command: Command,
    delivery: Delivery,
) -> Result<ftll_protocol::Reply, RpcError> {
    if !delivery.is_now() {
        return Err(RpcError::new(
            ErrorCode::BadRequest,
            "secrets change only while the construct is reachable; this is never queued",
        ));
    }
    command
        .validate()
        .map_err(|error| RpcError::new(ErrorCode::BadRequest, error))?;
    // Settings and the CLI edit the same agent secrets. Internal names such as Boat's
    // provider/boat/api-key stay outside the environment namespace.
    use crate::loadout::SecretWrite;
    let command = match command {
        Command::Create { name, value, scope } => {
            if commander.secrets_state().active().0 != Store::Vault {
                return Err(RpcError::new(
                    ErrorCode::Conflict,
                    "Select the FTLL Vault to add an agent secret.",
                ));
            }
            crate::loadout::write_secret(commander, id, name, value, SecretWrite::Create(scope)).await?;
            Command::Overview
        }
        Command::Policy { name } => return delivery::policy(commander, name).await,
        Command::SetScope { name, scope, expect } => {
            crate::loadout::set_scope(commander, id, name.clone(), scope, expect).await?;
            return delivery::policy(commander, name).await;
        }
        Command::Set {
            name,
            value,
            expect: Some(revision),
        } => {
            crate::loadout::write_secret(commander, id, name, value, SecretWrite::Replace(revision)).await?;
            Command::Overview
        }
        Command::Remove {
            name,
            expect: Some(revision),
        } => {
            crate::loadout::remove_secret(commander, id, name, revision).await?;
            Command::Overview
        }
        other => other,
    };
    let commander = commander.clone();
    tokio::task::spawn_blocking(move || {
        let secrets = commander.secrets_state();
        let name = |name: &str| SecretName::new(name).map_err(refused);
        // Keep a legacy private reference reserved until its write finishes. A second
        // Settings client must not remove it between the check and the helper call.
        let edit = command.changes().then(|| {
            secrets
                .provider_edit
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
        });
        if let Command::Set { name, .. } | Command::Remove { name, .. } = &command
            && ftll_protocol::config::is_secret_name(name)
        {
            let private = secrets
                .run(|conn| {
                    conn.query_row(
                        "SELECT EXISTS(SELECT 1 FROM secret_refs WHERE name = ?1)
                         AND NOT EXISTS(SELECT 1 FROM config_secrets WHERE name = ?1)",
                        [name],
                        |row| row.get::<_, bool>(0),
                    )
                })
                .map_err(refused)?;
            if !private {
                return Err(RpcError::new(
                    ErrorCode::Conflict,
                    "Refresh Secrets before editing an agent secret.",
                ));
            }
        }
        match command {
            Command::Create { .. } | Command::SetScope { .. } | Command::Policy { .. } => unreachable!(),
            Command::Overview => {}
            Command::UseStore { store } => secrets.use_store(store).map_err(refused)?,
            Command::Set {
                name: which, value, ..
            } => {
                let secret = SecretValue::new(value.expose());
                // The protocol's copy zeroes itself as it goes.
                drop(value);
                secrets.set_value(&name(&which)?, &secret).map_err(refused)?;
            }
            Command::Remove { name: which, .. } => secrets.remove(&name(&which)?).map_err(refused)?,
        }
        drop(edit);
        secrets
            .overview()
            .map(|overview| ftll_protocol::Reply::Secret(Reply::Overview(overview)))
            .map_err(refused)
    })
    .await
    .map_err(|error| RpcError::new(ErrorCode::Internal, error.to_string()))?
}
