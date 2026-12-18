//! The vault's changes, each one synchronous on the core (run under its lock): read, check,
//! write rows and receipt in one transaction. The async callers in [`super`] seal values and talk
//! to machines first; the deterministic simulation calls these directly.

use std::collections::BTreeMap;

use ftll_protocol::credential::{
    AccountId, Applied, Info, Kind, MAX_ACCOUNTS, MAX_MACHINES, Reply, Scope, State, Where,
};
use ftll_protocol::{ErrorCode, MachineId, Millis, RequestId, RpcError};

use super::store::{self, Row};
use super::{accounts_in, not_found, wrap};
use crate::core::Core;

/// A change to one account.
#[derive(Debug, Clone)]
pub enum Change {
    Activate(Where),
    Rename(String),
    SetMachines(Scope),
    Remove,
}

/// Every account in the vault.
pub fn rows(core: &Core) -> crate::Result<BTreeMap<AccountId, Row>> {
    store::accounts(core.conn())
}

/// The active account per provider, everywhere (`None`) or per machine.
pub fn actives(core: &Core) -> crate::Result<BTreeMap<(String, Option<MachineId>), AccountId>> {
    store::active(core.conn())
}

/// The machines the commander knows.
fn known(core: &Core) -> Vec<MachineId> {
    core.machines().into_iter().map(|m| m.id).collect()
}

fn view(
    conn: &rusqlite::Connection,
    machines: &[MachineId],
    account: &AccountId,
    online: &[MachineId],
    now: Millis,
) -> ftll_protocol::Reply {
    match accounts_in(conn, machines, online, now)
        .ok()
        .and_then(|accounts| accounts.into_iter().find(|a| &a.id == account))
    {
        Some(account) => wrap(Reply::Account {
            account: Box::new(account),
        }),
        None => ftll_protocol::Reply::Accepted,
    }
}

pub(crate) fn check_scope(core: &Core, scope: &Scope) -> Result<(), RpcError> {
    if let Scope::Machines { machines } = scope {
        if machines.is_empty() || machines.len() > MAX_MACHINES {
            return Err(RpcError::bad_request(format!(
                "an account goes to every machine, or to 1 to {MAX_MACHINES} of them"
            )));
        }
        let known = known(core);
        if let Some(unknown) = machines.iter().find(|m| !known.contains(m)) {
            return Err(RpcError::new(
                ErrorCode::NotFound,
                format!("this construct has never seen a machine {unknown}"),
            ));
        }
    }
    Ok(())
}

/// Adds `row` (its value sealed already), answering a repeat of `request` from its receipt.
/// Returns the reply and whether anything was written.
pub fn add(
    core: &mut Core,
    request: &RequestId,
    row: Row,
    online: &[MachineId],
) -> Result<(ftll_protocol::Reply, bool), RpcError> {
    if let Some(reply) = store::receipt(core.conn(), request).map_err(RpcError::internal)? {
        return Ok((reply, false));
    }
    let rows = store::accounts(core.conn()).map_err(RpcError::internal)?;
    if rows.len() >= MAX_ACCOUNTS {
        return Err(RpcError::bad_request(format!(
            "a construct keeps at most {MAX_ACCOUNTS} accounts"
        )));
    }
    if let Some(endpoint) = &row.endpoint
        && let Some(other) = rows
            .values()
            .filter_map(|row| row.endpoint.as_ref())
            .find(|other| other.id == endpoint.id && other.base_url != endpoint.base_url)
    {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            format!(
                "the endpoint {} is already {}; name this one differently",
                other.id, other.base_url
            ),
        ));
    }
    check_scope(core, &row.scope)?;
    let machines = known(core);
    let (account, now) = (row.id.clone(), row.updated_at);
    let mut reply = None;
    core.write(Vec::new(), |tx| {
        store::put(tx, &row)?;
        let answer = view(tx, &machines, &account, online, now);
        store::save_receipt(tx, request, &answer, now)?;
        reply = Some(answer);
        Ok(())
    })
    .map_err(RpcError::internal)?;
    tracing::info!(account = %account, integration = %row.integration, "account added");
    Ok((reply.unwrap_or(ftll_protocol::Reply::Accepted), true))
}

/// Applies `change` to `account`, answering a repeat of `request` from its receipt.
pub fn change(
    core: &mut Core,
    request: &RequestId,
    account: &AccountId,
    change: Change,
    online: &[MachineId],
    now: Millis,
) -> Result<(ftll_protocol::Reply, bool), RpcError> {
    if let Some(reply) = store::receipt(core.conn(), request).map_err(RpcError::internal)? {
        return Ok((reply, false));
    }
    let rows = store::accounts(core.conn()).map_err(RpcError::internal)?;
    let row = rows.get(account).ok_or_else(|| not_found(account))?.clone();
    let machines = known(core);
    type Write = Box<dyn FnOnce(&rusqlite::Connection) -> crate::Result<()>>;
    let write: Option<Write> = match change {
        Change::Activate(on) => {
            if let Where::Machine { machine } = &on
                && !row.scope.includes(machine)
            {
                return Err(RpcError::bad_request(format!(
                    "{} isn't given to {machine}",
                    row.label
                )));
            }
            let machine = match on {
                Where::Everywhere => None,
                Where::Machine { machine } => Some(machine),
            };
            let current = store::active(core.conn()).map_err(RpcError::internal)?;
            if current.get(&(row.integration.clone(), machine.clone())) == Some(&row.id) {
                None
            } else {
                Some(Box::new(move |tx| {
                    store::set_active(tx, &row.integration, machine.as_ref(), &row.id)
                }))
            }
        }
        Change::Rename(label) => {
            let label = label.trim().to_owned();
            (row.label != label).then(|| -> Write {
                let mut row = row;
                row.label = label;
                row.updated_at = now;
                Box::new(move |tx| store::put(tx, &row))
            })
        }
        Change::SetMachines(scope) => {
            if scope != Scope::All {
                check_scope(core, &scope)?;
            }
            (row.scope != scope).then(|| -> Write {
                let mut row = row;
                row.scope = scope;
                row.updated_at = now;
                Box::new(move |tx| {
                    store::drop_active_off(tx, &row.id, &row.scope)?;
                    store::put(tx, &row)
                })
            })
        }
        Change::Remove => {
            let id = row.id;
            Some(Box::new(move |tx| store::delete(tx, &id)))
        }
    };
    let Some(write) = write else {
        return Ok((view(core.conn(), &machines, account, online, now), false));
    };
    let mut reply = None;
    core.write(Vec::new(), |tx| {
        write(tx)?;
        let answer = view(tx, &machines, account, online, now);
        store::save_receipt(tx, request, &answer, now)?;
        reply = Some(answer);
        Ok(())
    })
    .map_err(RpcError::internal)?;
    Ok((reply.unwrap_or(ftll_protocol::Reply::Accepted), true))
}

/// A login a machine handed up, its value sealed under `account`.
#[derive(Debug, Clone)]
pub struct Capture {
    pub machine: MachineId,
    /// The machine's id for it: a repeat of the same one is the account already made.
    pub origin: String,
    pub integration: String,
    pub local_label: String,
    pub info: Info,
    pub sealed: Vec<u8>,
    pub scope: Scope,
    pub label: Option<String>,
    /// A new value for this account rather than a new account.
    pub replace: Option<AccountId>,
    /// The new account's id, unless it replaces one.
    pub account: AccountId,
}

/// Keeps a login a machine handed up. Returns the account, its version, and whether anything
/// was written.
pub fn capture(core: &mut Core, capture: Capture, now: Millis) -> Result<(AccountId, u64, bool), RpcError> {
    let rows = store::accounts(core.conn()).map_err(RpcError::internal)?;
    if let Some(existing) =
        store::released_to(core.conn(), &capture.machine, &capture.origin).map_err(RpcError::internal)?
        && let Some(row) = rows.get(&existing)
    {
        return Ok((existing, row.version, false));
    }
    let Capture {
        machine,
        origin,
        integration,
        local_label,
        info,
        sealed,
        scope,
        label,
        replace,
        account,
    } = capture;
    let row = match &replace {
        Some(id) => {
            let mut row = rows.get(id).cloned().ok_or_else(|| not_found(id))?;
            if row.integration != integration {
                return Err(RpcError::bad_request(format!(
                    "{} is a {} account, and this sign-in was to {integration}",
                    row.label, row.integration
                )));
            }
            row.sealed = sealed;
            row.version += 1;
            row.state = State::Ok;
            row.expires_at = info.expires;
            row.method = info.method.clone().or(row.method);
            row.updated_at = now;
            row
        }
        None => {
            if rows.len() >= MAX_ACCOUNTS {
                return Err(RpcError::bad_request(format!(
                    "a construct keeps at most {MAX_ACCOUNTS} accounts"
                )));
            }
            if scope != Scope::All {
                check_scope(core, &scope)?;
            }
            let label = label
                .filter(|label| !label.trim().is_empty())
                .or_else(|| Some(local_label).filter(|label| !label.trim().is_empty()))
                .unwrap_or_else(|| integration.clone());
            Row {
                id: account,
                integration,
                method: info.method.clone(),
                label,
                kind: info.kind,
                scope,
                sealed,
                version: 1,
                state: State::Ok,
                expires_at: info.expires,
                endpoint: None,
                origin: Some(machine.clone()),
                created_at: now,
                updated_at: now,
                last_used_at: None,
            }
        }
    };
    core.write(Vec::new(), |tx| {
        store::put(tx, &row)?;
        // The login stays on its machine until its copy is in, then goes.
        store::add_release(tx, &machine, &origin, &row.id, now)
    })
    .map_err(RpcError::internal)?;
    tracing::info!(account = %row.id, %machine, version = row.version, "kept a login a machine handed up");
    Ok((row.id, row.version, true))
}

/// Takes a token `machine`'s OpenCode refreshed from `base_version`, only if that is the vault's
/// version: the first refresh of a version wins. Returns the reply and whether it was taken.
pub fn rotate(
    core: &mut Core,
    machine: &MachineId,
    id: &AccountId,
    base_version: u64,
    sealed: Vec<u8>,
    info: &Info,
    now: Millis,
) -> Result<(ftll_protocol::Reply, bool), RpcError> {
    let rows = store::accounts(core.conn()).map_err(RpcError::internal)?;
    let Some(row) = rows.get(id) else {
        return Err(not_found(id));
    };
    if !row.scope.includes(machine) {
        return Err(RpcError::new(
            ErrorCode::Forbidden,
            format!("{} isn't given to {machine}", row.id),
        ));
    }
    let same_kind = info.kind == row.kind || row.kind == Kind::Endpoint && info.kind == Kind::Key;
    if row.version != base_version || !same_kind {
        return Ok((
            wrap(Reply::Rotation {
                taken: false,
                version: row.version,
            }),
            false,
        ));
    }
    let mut next = row.clone();
    next.sealed = sealed;
    next.version += 1;
    next.state = State::Ok;
    next.expires_at = info.expires.or(next.expires_at);
    next.updated_at = now;
    let version = next.version;
    core.write(Vec::new(), |tx| {
        store::put(tx, &next)?;
        // The machine that refreshed it holds this version already.
        store::set_machine(tx, id, machine, version, &Applied::Applied, now)
    })
    .map_err(RpcError::internal)?;
    tracing::info!(account = %id, %machine, version, "took a refreshed login");
    Ok((wrap(Reply::Rotation { taken: true, version }), true))
}

/// Records that `machine` says `id`'s login at `version` is broken there. Once every machine
/// that took that version says so, the account needs a person. Returns whether anything changed.
pub fn broken(
    core: &mut Core,
    machine: &MachineId,
    id: &AccountId,
    version: u64,
    reason: &str,
    now: Millis,
) -> Result<bool, RpcError> {
    let rows = store::accounts(core.conn()).map_err(RpcError::internal)?;
    let Some(row) = rows.get(id) else {
        return Ok(false);
    };
    if row.version != version || !row.scope.includes(machine) {
        return Ok(false);
    }
    let failed = Applied::Failed {
        reason: reason.chars().take(500).collect(),
    };
    let mut copies = store::machines(core.conn()).map_err(RpcError::internal)?;
    copies.insert((id.clone(), machine.clone()), (version, failed.clone()));
    let mut next = row.clone();
    if let Some(state) = broken_state(row, &copies) {
        next.state = state;
    }
    core.write(Vec::new(), |tx| {
        store::set_machine(tx, id, machine, version, &failed, now)?;
        store::put(tx, &next)
    })
    .map_err(RpcError::internal)?;
    tracing::warn!(account = %id, %machine, "a machine says this login is broken");
    Ok(true)
}

/// Runs on `machine` used these accounts (S5). Only accounts in its scope count, and never a time
/// later than `now`.
pub fn used(
    core: &mut Core,
    machine: &MachineId,
    used: &[(AccountId, Millis)],
    now: Millis,
) -> Result<(), RpcError> {
    let rows = store::accounts(core.conn()).map_err(RpcError::internal)?;
    let used: Vec<(&AccountId, Millis)> = used
        .iter()
        .filter(|(id, _)| rows.get(id).is_some_and(|row| row.scope.includes(machine)))
        .map(|(id, at)| (id, (*at).min(now)))
        .collect();
    if used.is_empty() {
        return Ok(());
    }
    core.write(Vec::new(), |tx| {
        for (id, at) in &used {
            store::used(tx, id, *at)?;
        }
        Ok(())
    })
    .map_err(RpcError::internal)?;
    Ok(())
}

/// The account's state once every machine that took its current version says the login is
/// broken there: `None` while any doesn't.
fn broken_state(row: &Row, copies: &BTreeMap<(AccountId, MachineId), (u64, Applied)>) -> Option<State> {
    let at_version: Vec<&Applied> = copies
        .iter()
        .filter(|((account, machine), (version, _))| {
            account == &row.id && *version == row.version && row.scope.includes(machine)
        })
        .map(|(_, (_, applied))| applied)
        .collect();
    let reason = at_version.iter().find_map(|applied| match applied {
        Applied::Failed { reason } => Some(reason.clone()),
        _ => None,
    })?;
    if at_version
        .iter()
        .all(|applied| matches!(applied, Applied::Failed { .. }))
    {
        Some(match row.kind {
            Kind::Oauth => State::NeedsSignIn { reason },
            Kind::Key | Kind::Endpoint => State::Rejected { reason },
        })
    } else {
        None
    }
}

/// Records what `machine` took from a push: each copy's state (a broken login it reported stays
/// broken until a new version), copies of accounts it no longer has, the logins it released, and
/// the hash when everything went in.
pub fn record(
    core: &mut Core,
    machine: &MachineId,
    hash: &str,
    results: &[ftll_protocol::credential::Outcome],
    released: &[String],
    whole: bool,
    now: Millis,
) -> crate::Result<()> {
    let rows = store::accounts(core.conn())?;
    let copies = store::machines(core.conn())?;
    core.write(Vec::new(), |tx| {
        for result in results {
            let Some(row) = rows.get(&result.id) else { continue };
            if result.version != row.version {
                continue;
            }
            let known = copies.get(&(result.id.clone(), machine.clone()));
            let broken_here = known
                .is_some_and(|(v, applied)| *v == row.version && matches!(applied, Applied::Failed { .. }));
            if broken_here && result.applied == Applied::Applied {
                continue;
            }
            store::set_machine(tx, &result.id, machine, result.version, &result.applied, now)?;
        }
        for (account, on) in copies.keys() {
            if on == machine && rows.get(account).is_none_or(|row| !row.scope.includes(machine)) {
                store::forget_machine(tx, account, machine)?;
            }
        }
        for local in released {
            store::released(tx, machine, local)?;
        }
        if whole {
            store::set_pushed(tx, machine, hash, now)?;
        }
        Ok(())
    })?;
    Ok(())
}
