//! The core serializes policy changes, revocation and authorization. Only a loadout reference
//! grants agent access. Provider credentials and other commander records are private.
use crate::{Commander, Core, loadout::store};
use ftll_protocol::secret::{Environment, Use};
use ftll_protocol::{ErrorCode, MachineId, Reply, RpcError, ThreadId, config, secret};
use ftll_secrets::{
    Metadata, SecretError, SecretName, SecretRef, SecretStore, SecretValue,
    vault::{Scope, VaultStore},
};
use rusqlite::{OptionalExtension, params};
use std::collections::BTreeMap;

fn missing(name: &str) -> RpcError {
    RpcError::new(
        ErrorCode::NotFound,
        format!("Secret {name} is missing or was removed. Set it with `ftll secret set {name}`."),
    )
}

fn forbidden() -> RpcError {
    RpcError::new(
        ErrorCode::Forbidden,
        "The secret's scope does not allow this use.",
    )
}

fn vault(core: &Core) -> Result<&VaultStore, RpcError> {
    core.vault
        .get_or_init(|| VaultStore::open(core.dir()).map_err(|error| error.to_string()))
        .as_ref()
        .map_err(RpcError::internal)
}

fn key(name: &str) -> Result<SecretName, RpcError> {
    if !config::is_secret_name(name) {
        return Err(RpcError::new(
            ErrorCode::BadRequest,
            "Use a secret name made of letters, digits and underscores.",
        ));
    }
    SecretName::new(name).map_err(super::refused)
}

/// Legacy rows are never a fallback. A new value becomes usable only after its reference commits.
fn current(core: &Core, name: &str) -> Result<(SecretRef, Scope, SecretValue), RpcError> {
    let name = key(name)?;
    let held: Option<String> = core
        .conn()
        .query_row(
            "SELECT r.reference FROM config_secrets c JOIN secret_refs r ON c.name = r.name
         WHERE c.name = ?1 AND length(c.sealed) = 0 AND r.scheme = 'vault'",
            [name.as_str()],
            |row| row.get(0),
        )
        .optional()
        .map_err(RpcError::internal)?;
    let held: SecretRef =
        serde_json::from_str(&held.ok_or_else(|| missing(name.as_str()))?).map_err(RpcError::internal)?;
    let row = vault(core)?.scoped(&name).map_err(super::refused)?;
    if row.0.version != held.version || !row.0.same_secret(&held) {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            format!("The vault and reference for {name} disagree. Set it again."),
        ));
    }
    Ok(row)
}

fn policy_scope(scope: secret::Scope) -> Scope {
    Scope {
        projects: scope.projects,
        machines: scope.machines,
        kinds: scope.kinds,
    }
}

/// A provider reference can predate the agent namespace. Neither a CLI upsert nor a
/// private-input answer can claim that name, even when the provider uses another store.
fn check_agent_name(core: &Core, name: &str) -> Result<(), RpcError> {
    let reserved = core
        .conn()
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM secret_refs WHERE name = ?1)
             AND NOT EXISTS(SELECT 1 FROM config_secrets WHERE name = ?1 AND length(sealed) = 0)",
            [name],
            |row| row.get::<_, bool>(0),
        )
        .map_err(RpcError::internal)?;
    if reserved {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "A private key uses this name. Choose another name.",
        ));
    }
    Ok(())
}

/// The same core lock covers the name check, the first seal and publication of the reference.
pub(crate) fn create(
    core: &Core,
    name: &str,
    value: &str,
    scope: secret::Scope,
) -> Result<SecretRef, RpcError> {
    let key = key(name)?;
    check_agent_name(core, name)?;
    vault(core)?
        .put_scoped(
            &key,
            &SecretValue::new(value),
            Metadata {
                owner: "loadout".into(),
                ..Metadata::default()
            },
            &policy_scope(scope),
        )
        .map_err(super::refused)
}

/// A rotation must never fall back to creating a row with default access if the
/// authenticated row has gone missing.
pub(crate) fn replace(core: &Core, name: &str, value: &str) -> Result<Option<SecretRef>, RpcError> {
    let (reference, _, old) = current(core, name)?;
    if old.expose() == value {
        return Ok(None);
    }
    vault(core)?
        .rotate(&reference, &SecretValue::new(value))
        .map(Some)
        .map_err(super::refused)
}

pub(crate) fn save(
    core: &Core,
    name: &str,
    value: &str,
    create_only: bool,
) -> Result<Option<SecretRef>, RpcError> {
    let key = key(name)?;
    check_agent_name(core, name)?;
    let vault = vault(core)?;
    let value = SecretValue::new(value);
    let metadata = Metadata {
        owner: "loadout".into(),
        ..Metadata::default()
    };
    match vault.put(&key, &value, metadata) {
        Ok(reference) => Ok(Some(reference)),
        Err(SecretError::Exists { .. }) => {
            let (reference, _, old) = vault.scoped(&key).map_err(super::refused)?;
            if reference.metadata.owner != "loadout" || (create_only && old.expose() != value.expose()) {
                return Err(RpcError::new(
                    ErrorCode::Conflict,
                    "This name already exists in the vault.",
                ));
            }
            if old.expose() == value.expose() {
                return match current(core, name) {
                    Ok(_) => Ok(None),
                    Err(error) if matches!(error.code, ErrorCode::NotFound | ErrorCode::Conflict) => {
                        Ok(Some(reference))
                    }
                    Err(error) => Err(error),
                };
            }
            vault.rotate(&reference, &value).map(Some).map_err(super::refused)
        }
        Err(error) => Err(super::refused(error)),
    }
}

/// Return only the references owned by this loadout. A legacy clash has no claim on the
/// other vault entry, and an unrelated helper with the same name must survive.
pub(crate) fn remove(core: &Core, name: &str) -> Result<Vec<SecretRef>, RpcError> {
    let rows = store::secrets(core.conn()).map_err(RpcError::internal)?;
    let row = rows.get(name).ok_or_else(|| missing(name))?;
    if !row.sealed.is_empty() {
        return Ok(Vec::new());
    }
    let vault = vault(core)?;
    let owned: Vec<_> = super::references(core.conn())
        .map_err(RpcError::internal)?
        .into_iter()
        .filter(|old| old.name.as_str() == name && vault.accepts(old))
        .collect();
    for old in &owned {
        if old.scheme == ftll_secrets::Scheme::File {
            ftll_secrets::keychain::KeychainStore::file(core.dir())
                .delete(old)
                .map_err(super::refused)?;
        }
    }
    match vault.scoped(&key(name)?) {
        Ok((reference, ..)) => vault.delete(&reference).map_err(super::refused)?,
        Err(SecretError::NotFound { .. }) => {}
        Err(error) => return Err(super::refused(error)),
    }
    Ok(owned)
}

fn wire(scope: Scope) -> secret::Scope {
    secret::Scope {
        projects: scope.projects,
        machines: scope.machines,
        kinds: scope.kinds,
    }
}

pub(crate) fn narrow(core: &Core, name: &str, scope: secret::Scope) -> Result<Option<SecretRef>, RpcError> {
    let (reference, previous, _) = current(core, name)?;
    let scope = policy_scope(scope);
    if scope == previous {
        return Ok(None);
    }
    let vault = vault(core)?;
    vault.set_scope(&reference.name, &scope).map_err(super::refused)?;
    Ok(Some(vault.scoped(&reference.name).map_err(super::refused)?.0))
}

pub(crate) fn revision(core: &Core, name: &str) -> Result<Option<u64>, RpcError> {
    core.conn()
        .query_row(
            "SELECT version FROM config_secrets WHERE name = ?1 AND length(sealed) = 0",
            [name],
            |row| row.get(0),
        )
        .optional()
        .map_err(RpcError::internal)
}

pub(super) async fn policy(commander: &Commander, name: String) -> Result<Reply, RpcError> {
    commander
        .read(move |core| {
            let scope = match current(core, &name) {
                Ok((_, scope, _)) => Some(wire(scope)),
                Err(error) if error.code == ErrorCode::NotFound => None,
                Err(error) => return Err(error),
            };
            let mut stmt = core
                .conn()
                .prepare("SELECT details FROM secret_uses WHERE name = ?1 ORDER BY id DESC LIMIT 100")
                .map_err(RpcError::internal)?;
            let rows = stmt
                .query_map([&name], |row| row.get::<_, String>(0))
                .map_err(RpcError::internal)?;
            let mut recent = Vec::new();
            for row in rows {
                recent.push(
                    serde_json::from_str(&row.map_err(RpcError::internal)?).map_err(RpcError::internal)?,
                );
            }
            let revision = revision(core, &name)?;
            Ok(Reply::Secret(secret::Reply::Policy {
                name,
                revision,
                scope,
                recent,
            }))
        })
        .await
}

/// The caller and its role are looked up again at dispatch, after any approval or queue wait.
pub(super) fn agent(
    core: &Core,
    thread: &ThreadId,
    caller: &MachineId,
    host: &MachineId,
    action: &str,
) -> Result<Use, RpcError> {
    let log = core.thread_log(thread).ok_or_else(forbidden)?;
    if core.machine_of(log) != Some(caller) {
        return Err(forbidden());
    }
    let thread = core
        .mirror_store(log)
        .ok_or_else(forbidden)?
        .thread(thread)
        .map_err(RpcError::internal)?
        .ok_or_else(forbidden)?;
    let kind = if crate::chief::is_chief(core.conn(), &thread.id).map_err(RpcError::internal)? {
        "commander"
    } else if crate::captain::captain_of(core.conn(), &thread.id)
        .map_err(RpcError::internal)?
        .is_some()
    {
        "captain"
    } else if crate::hub::load(core.conn(), &thread.project)
        .map_err(RpcError::internal)?
        .is_some_and(|hub| hub.pm.as_ref() == Some(&thread.id))
    {
        "pm"
    } else {
        "worker"
    };
    Ok(Use {
        at: ftll_store::now(),
        machine: host.to_string(),
        thread: Some(thread.id),
        project: Some(thread.project),
        kind: kind.into(),
        action: action.into(),
    })
}

fn allows(scope: &Scope, who: &Use) -> bool {
    (scope.projects.is_empty()
        || who
            .project
            .as_ref()
            .is_some_and(|p| scope.projects.iter().any(|id| id == p.as_str())))
        && (scope.machines.is_empty() || scope.machines.contains(&who.machine))
        && (scope.kinds.is_empty() || (who.thread.is_some() && scope.kinds.contains(&who.kind)))
}

fn audit(conn: &rusqlite::Connection, name: &str, who: &Use) -> Result<(), RpcError> {
    append_use(conn, name, who).map_err(RpcError::internal)
}

fn append_use(conn: &rusqlite::Connection, name: &str, who: &Use) -> rusqlite::Result<()> {
    let details = serde_json::to_string(who)
        .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
    conn.execute(
        "INSERT INTO secret_uses(name, details) VALUES (?1, ?2)",
        params![name, details],
    )?;
    Ok(())
}

/// Keep provider activity separate from each agent secret's history. The
/// reserved prefix can't be an environment variable. Never log the arguments.
pub(super) fn helper_key(choice: &secret::Store) -> Option<String> {
    use sha2::{Digest, Sha256};
    let secret::Store::Helper { argv } = choice else {
        return None;
    };
    let mut hash = Sha256::new();
    for arg in argv {
        hash.update((arg.len() as u64).to_le_bytes());
        hash.update(arg.as_bytes());
    }
    Some(format!("@helper/{:x}", hash.finalize()))
}

pub(super) fn helper_used(conn: &rusqlite::Connection, key: &str, host: &str) -> rusqlite::Result<()> {
    append_use(conn, key, &service(host, "helper"))
}

pub(super) fn previous_host(
    conn: &rusqlite::Connection,
    choice: &secret::Store,
    host: &str,
) -> rusqlite::Result<Option<secret::PreviousHost>> {
    let Some(key) = helper_key(choice) else {
        return Ok(None);
    };
    let last = conn
        .query_row(
            "SELECT details FROM secret_uses WHERE name=?1 ORDER BY id DESC LIMIT 1",
            [key],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    let Some(last) = last else { return Ok(None) };
    let usage: Use = serde_json::from_str(&last).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(error))
    })?;
    Ok((usage.machine != host).then_some(secret::PreviousHost {
        name: usage.machine,
        last_used_at: usage.at,
    }))
}

fn service(machine: &str, action: &str) -> Use {
    Use {
        at: ftll_store::now(),
        machine: machine.into(),
        thread: None,
        project: None,
        kind: "service".into(),
        action: action.into(),
    }
}

pub(crate) fn local(core: &Core, name: &str, action: &str) -> Result<String, RpcError> {
    let who = service("commander", action);
    let (_, scope, value) = current(core, name)?;
    if !allows(&scope, &who) {
        return Err(forbidden());
    }
    audit(core.conn(), name, &who)?;
    Ok(value.expose().to_owned())
}

/// Omit denied and revoked values so the satellite disables the server and drops its old env.
pub(crate) fn loadout(core: &Core, name: &str, machine: &MachineId) -> Result<Option<String>, RpcError> {
    let who = service(machine.as_str(), "loadout");
    match current(core, name) {
        Ok((_, scope, value)) if allows(&scope, &who) => {
            audit(core.conn(), name, &who)?;
            Ok(Some(value.expose().to_owned()))
        }
        Ok(_) => Ok(None),
        Err(error) if error.code == ErrorCode::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// The issue scrubber must cover loadouts even when the operator selected a separate helper.
pub(crate) fn values(core: &Core) -> Result<Vec<zeroize::Zeroizing<String>>, RpcError> {
    store::secrets(core.conn())
        .map_err(RpcError::internal)?
        .into_keys()
        .map(|name| {
            current(core, &name).map(|(_, _, value)| zeroize::Zeroizing::new(value.expose().to_owned()))
        })
        .collect()
}

pub(super) fn list(core: &Core, who: &Use) -> Result<BTreeMap<String, secret::Scope>, RpcError> {
    let mut out = BTreeMap::new();
    for (name, row) in store::secrets(core.conn()).map_err(RpcError::internal)? {
        if !row.sealed.is_empty() {
            continue;
        }
        let (_, scope, _) = current(core, &name)?;
        if allows(&scope, who) {
            out.insert(name, wire(scope));
        }
    }
    Ok(out)
}

/// A claimed dispatch is never repeated after a lost reply or crash. The claim and audit
/// commit together before serialization, and the audit holds no arguments or shell text.
pub(super) fn dispatch(
    core: &Core,
    who: Use,
    request: &str,
    vars: &[(String, String)],
) -> Result<Environment, RpcError> {
    let mut env = Environment::new();
    let mut names = std::collections::BTreeSet::new();
    for (variable, reference) in vars {
        let Some(name) = reference.strip_prefix("secret:") else {
            continue;
        };
        let (_, scope, value) = current(core, name)?;
        if !allows(&scope, &who) {
            return Err(forbidden());
        }
        if value.expose().contains('\0') {
            return Err(RpcError::new(
                ErrorCode::BadRequest,
                "A secret containing NUL cannot be used in an environment.",
            ));
        }
        names.insert(name);
        env.insert(
            variable.clone(),
            ftll_protocol::credential::Secret::new(value.expose()),
        );
    }
    if env.is_empty() {
        return Err(RpcError::new(ErrorCode::BadRequest, "Name at least one secret."));
    }
    let tx = core.conn().unchecked_transaction().map_err(RpcError::internal)?;
    if tx
        .execute(
            "INSERT OR IGNORE INTO secret_dispatch(request, at) VALUES (?1, ?2)",
            params![request, who.at],
        )
        .map_err(RpcError::internal)?
        == 0
    {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "Already dispatched. The command may have run. Check its effects before making a new call.",
        ));
    }
    for name in names {
        audit(&tx, name, &who)?;
    }
    tx.commit().map_err(RpcError::internal)?;
    Ok(env)
}

pub(crate) fn build(core: &Core, machine: &MachineId, id: &str) -> Result<Environment, RpcError> {
    use ftll_protocol::fleet::BuildState;
    let row = crate::build::queue::get(core.conn(), id)
        .map_err(RpcError::internal)?
        .ok_or_else(forbidden)?;
    let build = row.build;
    if build.host.as_ref() != Some(machine)
        || build.cancelling
        || !matches!(build.state, BuildState::Syncing | BuildState::Running)
    {
        return Err(forbidden());
    }
    let who = agent(core, &build.thread, &row.caller, machine, "build")?;
    if who.project.as_ref() != Some(&build.project) {
        return Err(forbidden());
    }
    dispatch(core, who, &format!("build/{id}"), &row.spec.env)
}

/// Try the old key once. On denial or a name clash the encrypted row stays recoverable, but
/// can't accidentally resolve to someone else's value. Private names stay reserved.
pub(crate) async fn migrate(commander: &Commander) {
    let pending = commander
        .read(|core| -> crate::Result<_> {
            let count = core.conn().execute(
                "UPDATE config_secrets SET attempted = 1 WHERE length(sealed) > 0 AND attempted = 0",
                [],
            )?;
            Ok(count > 0)
        })
        .await;
    if !matches!(pending, Ok(true)) {
        return;
    }
    let Some(sealer) = commander.loadouts().legacy_key().await else {
        tracing::warn!("Could not open the old loadout key. Set the affected secrets again.");
        return;
    };
    let result = commander
        .read(move |core| -> Result<(), RpcError> {
            for (name, row) in store::secrets(core.conn()).map_err(RpcError::internal)? {
                if row.sealed.is_empty() {
                    continue;
                }
                let migrated = (|| -> Result<(), RpcError> {
                    let value = zeroize::Zeroizing::new(sealer.open(&name, &row.sealed).map_err(RpcError::internal)?);
                    let Some(reference) = save(core, &name, &value, true)? else {
                        return Ok(());
                    };
                    let tx = core.conn().unchecked_transaction().map_err(RpcError::internal)?;
                    store::put_secret(&tx, &reference, row.updated_at).map_err(RpcError::internal)?;
                    tx.commit().map_err(RpcError::internal)
                })();
                if migrated.is_err() {
                    tracing::warn!(%name, "Could not migrate a loadout secret. Set it again, using a new name if a private key already uses this one.");
                }
            }
            Ok(())
        })
        .await;
    if result.is_err() {
        tracing::warn!("Could not migrate loadout secrets.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn legacy_loadouts_migrate_once_and_a_clash_never_uses_the_other_value() {
        let dir = tempfile::tempdir().unwrap();
        let commander = Commander::open(dir.path(), "hq").await.unwrap();
        let files = ftll_keychain::Keychain::file(dir.path());
        commander.loadouts().set_keychain(files.clone());
        let sealer = commander.loadouts().sealer().await.unwrap();
        commander
            .read(move |core| {
                for name in ["_TOKEN", "CLASH"] {
                    let sealed = sealer.seal(name, "old-canary").unwrap();
                    core.conn()
                        .execute(
                            "INSERT INTO config_secrets(name, sealed, version, created_at, updated_at)
                     VALUES(?1, ?2, 3, 1, 2)",
                            params![name, sealed],
                        )
                        .unwrap();
                }
                vault(core)
                    .unwrap()
                    .put(
                        &key("CLASH").unwrap(),
                        &SecretValue::new("unrelated"),
                        Metadata::default(),
                    )
                    .unwrap();
            })
            .await;
        migrate(&commander).await;
        let account = crate::loadout::secrets_account(commander.log());
        files.delete(&account).unwrap();
        drop(commander);

        let reopened = Commander::open(dir.path(), "hq").await.unwrap();
        assert!(files.get(&account).unwrap().is_none());
        reopened
            .read(|core| {
                assert_eq!(local(core, "_TOKEN", "catalog").unwrap(), "old-canary");
                assert!(local(core, "CLASH", "catalog").is_err());
                // A CLI upsert must also leave the unrelated Vault row alone.
                assert!(save(core, "CLASH", "replacement", false).is_err());
                let (_, _, held) = vault(core).unwrap().scoped(&key("CLASH").unwrap()).unwrap();
                assert!(held.expose() == "unrelated");
                let rows = store::secrets(core.conn()).unwrap();
                assert!(rows["_TOKEN"].sealed.is_empty());
                assert!(!rows["CLASH"].sealed.is_empty());
            })
            .await;
    }
}
