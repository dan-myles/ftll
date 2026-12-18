//! Loadouts: agent config owned here and pushed to every satellite. See `docs/COMMANDER.md` §2.6
//! and `ftll_protocol::config`.
//!
//! - [`store`]: the config subject's tables, projections of the `config.*` events.
//! - [`resolve`]: loadouts and assignments to effective items, pure.
//! - The FTLL Vault holds named secrets. The old sealer still serves accounts and webhooks.
//! - [`push`]: one task per satellite link that sends `config.apply` on link-up and after every
//!   change, and records what the satellite applied.
//!
//! Every change runs under the core's lock: it re-reads what it checks, commits its events, rows,
//! a new revision and its receipt in one transaction, and only then wakes the pushes. A request id
//! answers every repeat with its first outcome.

pub mod import;
pub mod mcp;
pub mod push;
pub mod resolve;
pub mod seal;
pub mod store;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use ftll_protocol::config::{
    self, Assignment, Bundle, Effective, Expect, Item, Kind, Loadout, MAX_LOADOUTS, MAX_SECRET, MAX_SECRETS,
    MachineState, Reply, Rev, Saved, Scope, SecretInfo, SecretRef, Secrets, Summary, is_secret_name,
};
use ftll_protocol::lane::BlobId;
use ftll_protocol::{ErrorCode, Event, MachineId, ProjectId, RequestId, RpcError};
use sha2::{Digest, Sha256};
use tokio::sync::{OnceCell, watch};

use crate::Commander;
use crate::blobs::Blobs;
use crate::core::Core;
use seal::Sealer;
pub use store::CONFIG;

/// Loadouts' live state beside the core: the blob store skills live in, the secrets key once
/// loaded, a signal bumped after every change, and machines a sync asked to rewrite.
pub struct Loadouts {
    blobs: Blobs,
    keychain: Mutex<ftll_keychain::Keychain>,
    account: String,
    sealer: OnceCell<Arc<Sealer>>,
    changes: watch::Sender<u64>,
    forced: Mutex<HashSet<MachineId>>,
}

/// The keychain account the commander whose log is `log` files its secrets key under.
pub fn secrets_account(log: &ftll_protocol::LogId) -> String {
    format!("config-secrets:{log}")
}

impl Loadouts {
    /// For the commander whose data is in `dir` and whose log is `log`: its key is filed under an
    /// account naming the log, so two commanders on one machine keep theirs apart.
    pub fn new(dir: &Path, log: &ftll_protocol::LogId) -> Self {
        Self {
            blobs: Blobs::new(dir.join(crate::blobs::FOLDER)),
            keychain: Mutex::new(ftll_keychain::Keychain::open(dir)),
            account: secrets_account(log),
            sealer: OnceCell::new(),
            changes: watch::channel(0).0,
            forced: Mutex::default(),
        }
    }

    pub fn blobs(&self) -> &Blobs {
        &self.blobs
    }

    /// Keeps the secrets key in `keychain` instead (a file store, in tests). Only before the key
    /// is first used.
    pub fn set_keychain(&self, keychain: ftll_keychain::Keychain) {
        *self.keychain.lock().unwrap_or_else(PoisonError::into_inner) = keychain;
    }

    /// Told after every committed change.
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    pub(crate) fn changed(&self) {
        self.changes.send_modify(|n| *n = n.wrapping_add(1));
    }

    fn force(&self, machine: &MachineId) {
        self.forced
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(machine.clone());
    }

    /// Whether a sync asked to rewrite `machine`'s files, taking the request.
    pub(crate) fn take_force(&self, machine: &MachineId) -> bool {
        self.forced
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(machine)
    }

    /// Try the legacy key once for migration. A missing key must stay missing.
    pub(crate) async fn legacy_key(&self) -> Option<Sealer> {
        let keychain = self
            .keychain
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let account = self.account.clone();
        tokio::task::spawn_blocking(move || Sealer::existing(&keychain, &account))
            .await
            .ok()?
            .ok()?
    }

    /// The secrets key, loaded (or made) once, off the async workers.
    pub async fn sealer(&self) -> Result<Arc<Sealer>, RpcError> {
        self.sealer
            .get_or_try_init(|| async {
                let keychain = self
                    .keychain
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone();
                let account = self.account.clone();
                tokio::task::spawn_blocking(move || Sealer::load(&keychain, &account))
                    .await
                    .map_err(RpcError::internal)?
                    .map(Arc::new)
                    .map_err(|error| RpcError::internal(format!("the secrets key: {error}")))
            })
            .await
            .cloned()
    }
}

/// Answers one `config.*` command from a client.
pub async fn command(
    commander: &Arc<Commander>,
    id: RequestId,
    command: config::Command,
) -> Result<ftll_protocol::Reply, RpcError> {
    use config::Command as C;
    let reply = match command {
        C::Apply { .. } => {
            return Err(RpcError::bad_request(
                "only a construct sends config.apply, to its own satellites",
            ));
        }
        C::LoadoutList => commander.read(list).await?,
        C::LoadoutGet { name } => commander.read(move |core| get(core, &name)).await?,
        C::Resolve { machine, project } => {
            commander
                .read(move |core| preview(core, machine.as_ref(), project.as_ref()))
                .await?
        }
        C::Status => commander.read(status).await?,
        C::SecretList => commander.read(secret_list).await?,
        // MCP catalog
        C::McpList => commander.read(mcp::list_reply).await?,
        C::McpGet { name } => commander.read(move |core| mcp::get_reply(core, &name)).await?,
        C::McpPut { server, expect } => change(commander, id, Change::McpPut { server, expect }).await?,
        C::McpDelete { name } => change(commander, id, Change::McpDelete { name }).await?,
        C::Sync { machine } => sync(commander, machine).await?,
        C::SecretSet { name, value } => {
            if !is_secret_name(&name) {
                return Err(RpcError::bad_request(format!(
                    "{name:?} can't name a secret: use letters, digits and '_', starting with a letter or '_'"
                )));
            }
            if value.expose().is_empty() || value.expose().len() > MAX_SECRET {
                return Err(RpcError::bad_request(format!(
                    "a secret's value is 1 to {MAX_SECRET} bytes"
                )));
            }
            change(
                commander,
                id,
                Change::SecretSet {
                    name,
                    value,
                    write: SecretWrite::Set,
                },
            )
            .await?
        }
        C::SecretRemove { name } => {
            change(commander, id, Change::SecretRemove { name, expect: None }).await?
        }
        C::LoadoutPut { loadout, expect } => change(commander, id, Change::Put { loadout, expect }).await?,
        C::LoadoutDelete { name } => change(commander, id, Change::Delete { name }).await?,
        C::Assign { assignment } => change(commander, id, Change::Assign(assignment)).await?,
        C::Unassign { assignment } => change(commander, id, Change::Unassign(assignment)).await?,
    };
    Ok(ftll_protocol::Reply::Config(reply))
}

// Changes

pub(crate) enum SecretWrite {
    Set,
    Create(ftll_protocol::secret::Scope),
    Replace(u64),
}

enum Change {
    Put {
        loadout: Loadout,
        expect: Expect,
    },
    Delete {
        name: String,
    },
    Assign(Assignment),
    Unassign(Assignment),
    SecretSet {
        name: String,
        value: config::SecretValue,
        write: SecretWrite,
    },
    Scope {
        name: String,
        scope: ftll_protocol::secret::Scope,
        expect: u64,
    },
    SecretRemove {
        name: String,
        expect: Option<u64>,
    },
    // MCP catalog
    McpPut {
        server: config::McpServer,
        expect: Expect,
    },
    McpDelete {
        name: String,
    },
}

/// Writes a change's rows in its transaction.
type Rows = Box<dyn FnOnce(&rusqlite::Transaction<'_>) -> crate::Result<()> + Send>;

/// What a change will write: its events and rows, or nothing when things already are so.
struct Planned {
    events: Vec<config::Event>,
    rows: Rows,
    describe: String,
}

pub(crate) async fn write_secret(
    commander: &Arc<Commander>,
    id: RequestId,
    name: String,
    value: ftll_protocol::credential::Secret,
    write: SecretWrite,
) -> Result<(), RpcError> {
    let value = config::SecretValue(value.expose().to_owned());
    change(commander, id, Change::SecretSet { name, value, write })
        .await
        .map(drop)
}

pub(crate) async fn remove_secret(
    commander: &Arc<Commander>,
    id: RequestId,
    name: String,
    expect: u64,
) -> Result<(), RpcError> {
    change(
        commander,
        id,
        Change::SecretRemove {
            name,
            expect: Some(expect),
        },
    )
    .await
    .map(drop)
}

pub(crate) async fn set_scope(
    commander: &Arc<Commander>,
    id: RequestId,
    name: String,
    scope: ftll_protocol::secret::Scope,
    expect: u64,
) -> Result<(), RpcError> {
    change(commander, id, Change::Scope { name, scope, expect })
        .await
        .map(drop)
}

async fn change(commander: &Arc<Commander>, id: RequestId, change: Change) -> Result<Reply, RpcError> {
    let blobs = commander.loadouts().blobs().clone();
    let (reply, committed) = commander
        .with(move |inner| -> Result<(Reply, bool), RpcError> {
            let core = &mut inner.core;
            if let Some(reply) = store::receipt(core.conn(), &id).map_err(RpcError::internal)? {
                return Ok((reply, false));
            }
            let current = store::rev(core.conn()).map_err(RpcError::internal)?;
            let next = Rev(current.0 + 1);
            let now = ftll_store::now();
            let Some(planned) = plan_change(core, &blobs, change, next, now)? else {
                let tx = core.conn().unchecked_transaction().map_err(RpcError::internal)?;
                store::save_receipt(
                    &tx,
                    &id,
                    &Reply::Changed {
                        rev: current,
                        changed: false,
                    },
                    now,
                )
                .map_err(RpcError::internal)?;
                tx.commit().map_err(RpcError::internal)?;
                return Ok((
                    Reply::Changed {
                        rev: current,
                        changed: false,
                    },
                    false,
                ));
            };
            let reply = Reply::Changed {
                rev: next,
                changed: true,
            };
            let events = planned.events.into_iter().map(Event::Config).collect();
            let (rows, describe, receipt) = (planned.rows, planned.describe, reply.clone());
            core.write(events, move |tx| {
                rows(tx)?;
                store::record_revision(tx, next, &describe, now)?;
                store::save_receipt(tx, &id, &receipt, now)
            })
            .map_err(RpcError::internal)?;
            Ok((reply, true))
        })
        .await?;
    if committed {
        commander.loadouts().changed();
    }
    Ok(reply)
}

fn check_revision(core: &Core, name: &str, expect: u64) -> Result<(), RpcError> {
    if crate::secrets::delivery::revision(core, name)? != Some(expect) {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "This secret changed. Reopen Secrets to review its current settings.",
        ));
    }
    Ok(())
}

fn plan_change(
    core: &Core,
    blobs: &Blobs,
    change: Change,
    rev: Rev,
    now: ftll_protocol::Millis,
) -> Result<Option<Planned>, RpcError> {
    let conn = core.conn();
    let rows = store::loadouts(conn).map_err(RpcError::internal)?;
    let assignments = store::assignments(conn).map_err(RpcError::internal)?;
    match change {
        Change::Put { loadout, expect } => {
            loadout.validate().map_err(RpcError::bad_request)?;
            // Executor: the built-in loadout is FTLL's.
            if loadout.name == crate::executor::BUILTIN {
                return Err(RpcError::bad_request(format!(
                    "{} is built in; make your own loadout that extends it instead",
                    loadout.name
                )));
            }
            let existing = rows.get(&loadout.name);
            match (expect, existing) {
                (Expect::New, Some(_)) => {
                    return Err(RpcError::new(
                        ErrorCode::Conflict,
                        format!("there is already a loadout {}", loadout.name),
                    ));
                }
                (Expect::At { revision }, Some(row)) if row.revision != revision => {
                    return Err(RpcError::new(
                        ErrorCode::Conflict,
                        format!(
                            "{} changed since it was read (it is at {} now, not {revision}); read it again",
                            loadout.name, row.revision
                        ),
                    ));
                }
                (Expect::At { .. }, None) => {
                    return Err(RpcError::new(
                        ErrorCode::Conflict,
                        format!("{} was deleted since it was read", loadout.name),
                    ));
                }
                _ => {}
            }
            if existing.is_some_and(|row| row.loadout == loadout) {
                return Ok(None);
            }
            if existing.is_none() && rows.len() >= MAX_LOADOUTS {
                return Err(RpcError::bad_request(format!(
                    "a construct keeps at most {MAX_LOADOUTS} loadouts"
                )));
            }
            let mut catalog = store::catalog(&rows);
            catalog.insert(loadout.name.clone(), loadout.clone());
            resolve::check(&catalog).map_err(RpcError::bad_request)?;
            // MCP catalog: a reference must name an entry, so a typo fails here, not on machines.
            let entries = store::mcp(conn).map_err(RpcError::internal)?;
            for item in &loadout.items {
                if let Item::McpRef(reference) = item
                    && !entries.contains_key(&reference.name)
                {
                    return Err(RpcError::bad_request(format!(
                        "mcp:{} names no MCP server in the catalog; add it with config.mcp_put first",
                        reference.name
                    )));
                }
            }
            for item in &loadout.items {
                if let Item::Skill(skill) = item {
                    for file in &skill.files {
                        if !blobs.has(&file.blob) {
                            return Err(RpcError::bad_request(format!(
                                "skill:{}: {} ({}) isn't on the construct yet; store it with blob.put first",
                                skill.name, file.path, file.blob
                            )));
                        }
                    }
                }
            }
            let describe = format!("saved loadout {}", loadout.name);
            let row = loadout.clone();
            Ok(Some(Planned {
                events: vec![config::Event::LoadoutSaved { loadout, rev }],
                rows: Box::new(move |tx| store::put_loadout(tx, &row, rev, now)),
                describe,
            }))
        }
        Change::Delete { name } => {
            if name == crate::executor::BUILTIN && !rows.contains_key(&name) {
                return Err(RpcError::bad_request(format!(
                    "{name} is built in; unassign it instead"
                )));
            }
            if !rows.contains_key(&name) {
                return Err(RpcError::new(
                    ErrorCode::NotFound,
                    format!("there is no loadout {name}"),
                ));
            }
            let children: Vec<&str> = rows
                .values()
                .filter(|row| row.loadout.extends.contains(&name))
                .map(|row| row.loadout.name.as_str())
                .collect();
            if !children.is_empty() {
                return Err(RpcError::new(
                    ErrorCode::Conflict,
                    format!("{} extend {name}; change them first", children.join(", ")),
                ));
            }
            let mut events: Vec<config::Event> = assignments
                .iter()
                .filter(|assignment| assignment.loadout == name)
                .map(|assignment| config::Event::Unassigned {
                    assignment: assignment.clone(),
                    rev,
                })
                .collect();
            events.push(config::Event::LoadoutDeleted {
                name: name.clone(),
                rev,
            });
            Ok(Some(Planned {
                events,
                describe: format!("deleted loadout {name}"),
                rows: Box::new(move |tx| store::delete_loadout(tx, &name)),
            }))
        }
        Change::Assign(assignment) => {
            if !rows.contains_key(&assignment.loadout) && assignment.loadout != crate::executor::BUILTIN {
                return Err(RpcError::new(
                    ErrorCode::NotFound,
                    format!("there is no loadout {}", assignment.loadout),
                ));
            }
            check_target(core, &assignment.scope)?;
            if assignments.contains(&assignment) {
                return Ok(None);
            }
            let describe = format!("assigned {} to {}", assignment.loadout, assignment.scope);
            let row = assignment.clone();
            Ok(Some(Planned {
                events: vec![config::Event::Assigned { assignment, rev }],
                rows: Box::new(move |tx| store::assign(tx, &row)),
                describe,
            }))
        }
        Change::Unassign(assignment) => {
            if !assignments.contains(&assignment) {
                return Err(RpcError::new(
                    ErrorCode::NotFound,
                    format!("{} isn't assigned to {}", assignment.loadout, assignment.scope),
                ));
            }
            let describe = format!("unassigned {} from {}", assignment.loadout, assignment.scope);
            let row = assignment.clone();
            Ok(Some(Planned {
                events: vec![config::Event::Unassigned { assignment, rev }],
                rows: Box::new(move |tx| store::unassign(tx, &row)),
                describe,
            }))
        }
        Change::SecretSet { name, value, write } => {
            let secrets = store::secrets(conn).map_err(RpcError::internal)?;
            if !secrets.contains_key(&name) && secrets.len() >= MAX_SECRETS {
                return Err(RpcError::bad_request(format!(
                    "a construct keeps at most {MAX_SECRETS} secrets"
                )));
            }
            use crate::secrets::delivery;
            let reference = match write {
                SecretWrite::Create(scope) => {
                    if secrets.contains_key(&name) {
                        return Err(RpcError::new(
                            ErrorCode::Conflict,
                            "This name is taken. Refresh and use Replace.",
                        ));
                    }
                    Some(delivery::create(core, &name, value.expose(), scope)?)
                }
                SecretWrite::Replace(expect) => {
                    check_revision(core, &name, expect)?;
                    delivery::replace(core, &name, value.expose())?
                }
                SecretWrite::Set => delivery::save(core, &name, value.expose(), false)?,
            };
            let Some(reference) = reference else {
                return Ok(None);
            };
            Ok(Some(Planned {
                events: vec![config::Event::SecretSet {
                    name: name.clone(),
                    rev,
                }],
                describe: format!("set secret {name}"),
                rows: Box::new(move |tx| store::put_secret(tx, &reference, now)),
            }))
        }
        Change::Scope { name, scope, expect } => {
            check_revision(core, &name, expect)?;
            let Some(reference) = crate::secrets::delivery::narrow(core, &name, scope)? else {
                return Ok(None);
            };
            Ok(Some(Planned {
                events: vec![config::Event::SecretSet {
                    name: name.clone(),
                    rev,
                }],
                describe: format!("changed scope of {name}"),
                rows: Box::new(move |tx| store::put_secret(tx, &reference, now)),
            }))
        }
        Change::SecretRemove { name, expect } => {
            if let Some(expect) = expect {
                check_revision(core, &name, expect)?;
            }
            let owned = crate::secrets::delivery::remove(core, &name)?;
            Ok(Some(Planned {
                events: vec![config::Event::SecretRemoved {
                    name: name.clone(),
                    rev,
                }],
                describe: format!("removed secret {name}"),
                rows: Box::new(move |tx| {
                    for reference in &owned {
                        crate::secrets::forget(tx, reference)?;
                    }
                    store::delete_secret(tx, &name)
                }),
            }))
        }
        // MCP catalog
        Change::McpPut { server, expect } => {
            Item::Mcp(server.clone())
                .validate()
                .map_err(RpcError::bad_request)?;
            let entries = store::mcp(conn).map_err(RpcError::internal)?;
            let existing = entries.get(&server.name);
            match (expect, existing) {
                (Expect::New, Some(_)) => {
                    return Err(RpcError::new(
                        ErrorCode::Conflict,
                        format!("the catalog already has mcp:{}", server.name),
                    ));
                }
                (Expect::At { revision }, Some(row)) if row.revision != revision => {
                    return Err(RpcError::new(
                        ErrorCode::Conflict,
                        format!(
                            "mcp:{} changed since it was read (it is at {} now, not {revision})",
                            server.name, row.revision
                        ),
                    ));
                }
                (Expect::At { .. }, None) => {
                    return Err(RpcError::new(
                        ErrorCode::Conflict,
                        format!("mcp:{} was removed since it was read", server.name),
                    ));
                }
                _ => {}
            }
            if existing.is_some_and(|row| row.server == server) {
                return Ok(None);
            }
            if existing.is_none() && entries.len() >= mcp::MAX_ENTRIES {
                return Err(RpcError::bad_request(format!(
                    "the catalog holds at most {} MCP servers",
                    mcp::MAX_ENTRIES
                )));
            }
            let describe = format!("saved mcp:{} in the catalog", server.name);
            let row = server.clone();
            Ok(Some(Planned {
                events: vec![config::Event::McpSaved { server, rev }],
                rows: Box::new(move |tx| store::put_mcp(tx, &row, rev, now)),
                describe,
            }))
        }
        Change::McpDelete { name } => {
            if !store::mcp(conn).map_err(RpcError::internal)?.contains_key(&name) {
                return Err(RpcError::new(
                    ErrorCode::NotFound,
                    format!("the catalog has no mcp:{name}"),
                ));
            }
            let users = mcp::used_by(&rows, &name);
            if !users.is_empty() {
                return Err(RpcError::new(
                    ErrorCode::Conflict,
                    format!(
                        "{} reference mcp:{name}; remove it from them first",
                        users.join(", ")
                    ),
                ));
            }
            Ok(Some(Planned {
                events: vec![config::Event::McpDeleted {
                    name: name.clone(),
                    rev,
                }],
                describe: format!("removed mcp:{name} from the catalog"),
                rows: Box::new(move |tx| store::delete_mcp(tx, &name)),
            }))
        }
    }
}

/// An assignment's project or machine must be one the commander knows, so a typo fails.
fn check_target(core: &Core, scope: &Scope) -> Result<(), RpcError> {
    match scope {
        Scope::Global => Ok(()),
        Scope::Project { project } => match core.project(project).map_err(RpcError::internal)? {
            Some(_) => Ok(()),
            None => Err(RpcError::new(
                ErrorCode::NotFound,
                format!("there is no project {project}"),
            )),
        },
        Scope::Machine { machine } => {
            if core.machines().iter().any(|known| known.id == *machine) {
                Ok(())
            } else {
                Err(RpcError::new(
                    ErrorCode::NotFound,
                    format!("this construct has never seen a machine {machine}"),
                ))
            }
        }
    }
}

// Reads

fn assigned_to(assignments: &[Assignment], name: &str) -> Vec<Scope> {
    assignments
        .iter()
        .filter(|assignment| assignment.loadout == name)
        .map(|assignment| assignment.scope.clone())
        .collect()
}

fn list(core: &Core) -> Result<Reply, RpcError> {
    let rows = store::with_builtins(store::loadouts(core.conn()).map_err(RpcError::internal)?);
    let assignments = store::assignments(core.conn()).map_err(RpcError::internal)?;
    let loadouts = rows
        .values()
        .map(|row| Summary {
            name: row.loadout.name.clone(),
            description: row.loadout.description.clone(),
            extends: row.loadout.extends.clone(),
            items: count(row.loadout.items.iter()),
            assigned: assigned_to(&assignments, &row.loadout.name),
            revision: row.revision,
        })
        .collect();
    Ok(Reply::Loadouts { loadouts })
}

fn count<'a>(items: impl Iterator<Item = &'a Item>) -> BTreeMap<Kind, u32> {
    let mut counts = BTreeMap::new();
    for item in items {
        *counts.entry(item.kind()).or_default() += 1;
    }
    counts
}

fn get(core: &Core, name: &str) -> Result<Reply, RpcError> {
    let rows = store::with_builtins(store::loadouts(core.conn()).map_err(RpcError::internal)?);
    let row = rows
        .get(name)
        .ok_or_else(|| RpcError::new(ErrorCode::NotFound, format!("there is no loadout {name}")))?;
    let assignments = store::assignments(core.conn()).map_err(RpcError::internal)?;
    Ok(Reply::Loadout {
        saved: Box::new(Saved {
            loadout: row.loadout.clone(),
            revision: row.revision,
            updated_at: row.updated_at,
            assigned: assigned_to(&assignments, name),
        }),
    })
}

/// The projects with a checkout on `machine`.
fn projects_on(core: &Core, machine: &MachineId) -> crate::Result<BTreeSet<ProjectId>> {
    Ok(core
        .projects()?
        .into_iter()
        .filter(|project| project.checkouts.iter().any(|held| held.machine == *machine))
        .map(|project| project.id)
        .collect())
}

/// The effective set for `machine` and, or, `project`.
fn resolve_for(
    core: &Core,
    machine: Option<&MachineId>,
    project: Option<&ProjectId>,
) -> Result<Effective, RpcError> {
    let conn = core.conn();
    let rows = store::loadouts(conn).map_err(RpcError::internal)?;
    let projects: BTreeSet<ProjectId> = match (machine, project) {
        (_, Some(project)) => BTreeSet::from([project.clone()]),
        (Some(machine), None) => projects_on(core, machine).map_err(RpcError::internal)?,
        (None, None) => BTreeSet::new(),
    };
    let applying: Vec<Assignment> = store::assignments(conn)
        .map_err(RpcError::internal)?
        .into_iter()
        .filter(|assignment| match &assignment.scope {
            Scope::Global => true,
            Scope::Project { project } => projects.contains(project),
            Scope::Machine { machine: on } => machine == Some(on),
        })
        .collect();
    let mut effective = resolve::effective(&applying, &store::catalog(&rows)).map_err(RpcError::internal)?;
    // MCP catalog: references become the catalog's definitions.
    let entries = store::mcp(conn).map_err(RpcError::internal)?;
    mcp::expand_effective(&mut effective, &entries);
    let secrets = store::secrets(conn).map_err(RpcError::internal)?;
    effective.missing_secrets = effective
        .items
        .iter()
        .flat_map(|resolved| resolved.item.secrets())
        .filter_map(|secret| match secret {
            SecretRef::Ftll(name) if !secrets.contains_key(&name) => Some(name),
            _ => None,
        })
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    Ok(effective)
}

fn preview(core: &Core, machine: Option<&MachineId>, project: Option<&ProjectId>) -> Result<Reply, RpcError> {
    if let Some(project) = project {
        check_target(
            core,
            &Scope::Project {
                project: project.clone(),
            },
        )?;
    }
    if let Some(machine) = machine {
        check_target(
            core,
            &Scope::Machine {
                machine: machine.clone(),
            },
        )?;
    }
    Ok(Reply::Effective {
        effective: Box::new(resolve_for(core, machine, project)?),
    })
}

/// What one machine should run: its items, the hash that names them with the versions of the
/// secrets they use, and those secrets' names.
pub struct Plan {
    pub rev: Rev,
    pub hash: String,
    pub effective: Effective,
    pub secrets: BTreeSet<String>,
    // Settings and providers
    pub settings: ftll_protocol::settings::MachineSettings,
}

pub fn plan(core: &Core, machine: &MachineId) -> Result<Plan, RpcError> {
    let effective = resolve_for(core, Some(machine), None)?;
    let versions = store::secrets(core.conn()).map_err(RpcError::internal)?;
    // Settings and providers
    let settings = crate::settings::for_machine(core, machine)?;
    let mut secrets: BTreeSet<String> = effective
        .items
        .iter()
        .flat_map(|resolved| resolved.item.secrets())
        .filter_map(|secret| match secret {
            SecretRef::Ftll(name) => Some(name),
            SecretRef::Deadbolt(_) => None,
        })
        .collect();
    secrets.extend(crate::settings::secrets(&settings));
    let items: Vec<&Item> = effective.items.iter().map(|resolved| &resolved.item).collect();
    let used: BTreeMap<&String, Option<u64>> = secrets
        .iter()
        .map(|name| (name, versions.get(name).map(|row| row.version)))
        .collect();
    // Settings and providers: hashed only when set, so a machine with none keeps its hash.
    let canonical = if settings.is_empty() {
        serde_json::to_vec(&serde_json::json!({ "items": items, "secrets": used }))
    } else {
        serde_json::to_vec(&serde_json::json!({ "items": items, "secrets": used, "settings": settings }))
    }
    .map_err(RpcError::internal)?;
    Ok(Plan {
        rev: store::rev(core.conn()).map_err(RpcError::internal)?,
        hash: crate::blobs::hex(&Sha256::digest(&canonical)),
        effective,
        secrets,
        settings,
    })
}

impl Plan {
    /// Shared servers can use only secrets allowed for this whole machine.
    pub fn bundle(&self, core: &Core, machine: &MachineId, force: bool) -> Result<Bundle, RpcError> {
        let mut secrets = Secrets::default();
        for name in &self.secrets {
            if let Some(value) = crate::secrets::delivery::loadout(core, name, machine)? {
                secrets.0.insert(name.clone(), config::SecretValue(value));
            }
        }
        Ok(Bundle {
            rev: self.rev,
            hash: self.hash.clone(),
            items: self
                .effective
                .items
                .iter()
                .map(|resolved| resolved.item.clone())
                .collect(),
            secrets,
            force,
            // Settings and providers
            settings: self.settings.clone(),
        })
    }
}

// Fleet UI
/// Every machine's loadout state, as `config.status` answers it: for the Machines screen's drift.
pub(crate) fn machine_states(core: &Core) -> Result<Vec<MachineState>, RpcError> {
    match status(core)? {
        Reply::Status { machines, .. } => Ok(machines),
        _ => Ok(Vec::new()),
    }
}

fn status(core: &Core) -> Result<Reply, RpcError> {
    let applied = store::applied(core.conn()).map_err(RpcError::internal)?;
    let mut machines = Vec::new();
    for machine in core.machines() {
        let plan = plan(core, &machine.id)?;
        let known = applied.get(&machine.id).cloned().unwrap_or_default();
        let in_sync = known.hash.as_deref() == Some(plan.hash.as_str());
        let mut error = known
            .error
            .clone()
            .filter(|_| known.error_hash.as_deref() == Some(plan.hash.as_str()));
        if !plan.effective.missing_secrets.is_empty() {
            let missing = format!(
                "secret{} {} {} not set",
                if plan.effective.missing_secrets.len() == 1 {
                    ""
                } else {
                    "s"
                },
                plan.effective.missing_secrets.join(", "),
                if plan.effective.missing_secrets.len() == 1 {
                    "is"
                } else {
                    "are"
                },
            );
            error = Some(match error {
                Some(error) => format!("{error}; {missing}"),
                None => missing,
            });
        }
        machines.push(MachineState {
            online: machine.status == ftll_protocol::machine::MachineStatus::Online,
            wanted: plan.rev,
            wanted_hash: plan.hash.clone(),
            applied: known.rev,
            applied_hash: known.hash,
            applied_at: known.at,
            took: known.took,
            deadbolt: known.deadbolt,
            in_sync,
            error_at: error.as_ref().and(known.error_at),
            error,
            items: count(plan.effective.items.iter().map(|resolved| &resolved.item)),
            machine: machine.id,
        });
    }
    Ok(Reply::Status {
        rev: store::rev(core.conn()).map_err(RpcError::internal)?,
        machines,
    })
}

fn secret_list(core: &Core) -> Result<Reply, RpcError> {
    let rows = store::loadouts(core.conn()).map_err(RpcError::internal)?;
    let entries = store::mcp(core.conn()).map_err(RpcError::internal)?;
    let secrets = store::secrets(core.conn())
        .map_err(RpcError::internal)?
        .into_iter()
        .map(|(name, row)| SecretInfo {
            used_by: rows
                .values()
                .filter(|row| {
                    row.loadout
                        .items
                        .iter()
                        .map(|item| mcp::expand(item, &entries))
                        .any(|item| item.secrets().contains(&SecretRef::Ftll(name.clone())))
                })
                .map(|row| row.loadout.name.clone())
                .collect(),
            name,
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
        .collect();
    Ok(Reply::Secrets { secrets })
}

async fn sync(commander: &Arc<Commander>, machine: Option<MachineId>) -> Result<Reply, RpcError> {
    let known: Vec<MachineId> = commander
        .read(|core| core.machines().into_iter().map(|machine| machine.id).collect())
        .await;
    let targets = match machine {
        Some(machine) if known.contains(&machine) => vec![machine],
        Some(machine) => {
            return Err(RpcError::new(
                ErrorCode::NotFound,
                format!("this construct has never seen a machine {machine}"),
            ));
        }
        None => known,
    };
    let (mut pushed, mut offline) = (Vec::new(), Vec::new());
    for machine in targets {
        if commander.is_online(&machine) {
            commander.loadouts().force(&machine);
            pushed.push(machine);
        } else {
            offline.push(machine);
        }
    }
    commander.loadouts().changed();
    Ok(Reply::Synced { pushed, offline })
}

/// Whether some loadout's skill names `blob`: the only blobs a satellite may fetch for config.
pub fn names_blob(core: &Core, blob: &BlobId) -> crate::Result<bool> {
    Ok(store::loadouts(core.conn())?.values().any(|row| {
        row.loadout.items.iter().any(|item| match item {
            Item::Skill(skill) => skill.files.iter().any(|file| file.blob == *blob),
            _ => false,
        })
    }))
}
