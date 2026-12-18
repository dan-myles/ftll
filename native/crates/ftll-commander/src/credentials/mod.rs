//! Accounts: the commander's credential vault, given to every machine (`docs/BYOK.md`).
//!
//! - [`store`]: the `credentials` subject's tables. Values are sealed with the loadouts' key
//!   (`loadout::seal`, AES-256-GCM, the key in the OS keychain), bound to `credential:<id>`.
//! - [`push`]: one task per satellite link that gives the machine exactly its accounts
//!   (`credentials.apply`) on link-up and after every change.
//!
//! Every change runs under the core's lock: it re-reads what it checks, writes its rows and its
//! receipt in one transaction, and only then wakes the pushes. A request id answers every repeat
//! with its first outcome. A refreshed token is taken only against the version it was refreshed
//! from (compare and swap), so two machines refreshing at once end on one token set.
//!
//! Commands that carry a value are answered on a live link only, never queued; values reach a
//! machine only in a push on the link it dialed, and are never in an event, a receipt, a log line
//! or `Debug` output.

pub mod push;
pub mod store;
mod usage;
pub mod vault;

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ftll_link::LinkError;
use ftll_protocol::credential::{
    Account, AccountId, Applied, Captured, Check, Command, Endpoint, Kind, OnMachine, Push, Reply, Scope,
    Secret, State, Uplink, Value,
};
use ftll_protocol::placement::Delivery;
use ftll_protocol::{ClientRequest, ErrorCode, MachineId, Millis, Request, RequestId, RpcError};
use tokio::sync::watch;

use crate::Commander;
use crate::core::Core;
use crate::loadout::seal::Sealer;
pub use store::CREDENTIALS;
use store::Row;

/// How long a machine has to check a key with its provider.
const CHECK_WAIT: Duration = Duration::from_secs(30);
/// How long a machine has to answer anything else asked of it here.
const ASK_WAIT: Duration = Duration::from_secs(60);
/// The most sign-ins waiting to be captured.
const MAX_SIGN_INS: usize = 64;

fn not_found(id: &AccountId) -> RpcError {
    RpcError::new(ErrorCode::NotFound, format!("there is no account {id}"))
}

fn wrap(reply: Reply) -> ftll_protocol::Reply {
    ftll_protocol::Reply::Account(reply)
}

/// What a sealed value is bound to: never a config secret's name, which can't hold ':'.
fn aad(id: &AccountId) -> String {
    format!("credential:{id}")
}

/// `value` sealed for account `id`.
pub fn seal(sealer: &Sealer, id: &AccountId, value: &Value) -> Result<Vec<u8>, RpcError> {
    sealer.seal(&aad(id), value.expose()).map_err(RpcError::internal)
}

/// The value of `row`.
pub fn open(sealer: &Sealer, row: &Row) -> Result<Value, RpcError> {
    sealer
        .open(&aad(&row.id), &row.sealed)
        .map(|text| Value(Secret::new(text)))
        .map_err(|_| {
            RpcError::internal(format!(
                "the account {} can't be opened with this construct's key",
                row.id
            ))
        })
}

fn new_id() -> AccountId {
    use aws_lc_rs::rand::SecureRandom;
    let mut bytes = [0u8; 8];
    let _ = aws_lc_rs::rand::SystemRandom::new().fill(&mut bytes);
    AccountId(format!("acc_{}", crate::blobs::hex(&bytes)))
}

/// A sign-in the app started, waiting for its machine to hand the login up.
#[derive(Debug, Clone)]
struct SignIn {
    scope: Scope,
    label: Option<String>,
    account: Option<AccountId>,
}

/// Accounts' live state beside the core: a signal bumped after every change, and sign-ins
/// waiting for their login.
pub struct Live {
    changes: watch::Sender<u64>,
    sign_ins: Mutex<HashMap<(MachineId, String), SignIn>>,
}

impl Default for Live {
    fn default() -> Self {
        Self {
            changes: watch::channel(0).0,
            sign_ins: Mutex::new(HashMap::new()),
        }
    }
}

impl Live {
    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    pub(crate) fn changed(&self) {
        self.changes.send_modify(|n| *n = n.wrapping_add(1));
    }
}

/// After a change: the pushes go, and the decision queue may show or drop an account's alert.
fn changed(commander: &Commander) {
    commander.credentials().changed();
    commander.queue_signal().bump();
}

/// Answers one `account.*` command from an app.
pub async fn command(
    commander: &Arc<Commander>,
    id: RequestId,
    command: Command,
    delivery: Delivery,
) -> Result<ftll_protocol::Reply, RpcError> {
    // Never queued: a key must not wait in the outbox, and every answer is about now.
    if !delivery.is_now() {
        return Err(RpcError::bad_request(
            "accounts change only while the construct is reachable; this is never queued",
        ));
    }
    command.validate().map_err(RpcError::bad_request)?;
    match command {
        Command::List => {
            let now = ftll_store::now();
            let online = online(commander).await;
            Ok(wrap(Reply::Accounts {
                accounts: commander.read(move |core| list(core, &online, now)).await?,
            }))
        }
        Command::Usage => usage::read(commander).await,
        Command::Local { machine } => ask(commander, &machine, Push::Local, ASK_WAIT).await,
        Command::AddKey {
            integration,
            label,
            key,
            scope,
        } => {
            let value = Value::key(key.expose().trim());
            drop(key);
            add(commander, id, integration, label, Kind::Key, value, scope, None).await
        }
        Command::AddEndpoint { endpoint, key, scope } => {
            let value = Value::key(key.expose().trim());
            drop(key);
            let endpoint = Endpoint {
                base_url: endpoint.base_url.trim().trim_end_matches('/').to_owned(),
                ..endpoint
            };
            let label = endpoint.name.clone();
            add(
                commander,
                id,
                endpoint.id.clone(),
                label,
                Kind::Endpoint,
                value,
                scope,
                Some(endpoint),
            )
            .await
        }
        Command::SignIn {
            integration,
            method,
            machine,
            answers,
            label,
            scope,
            account,
        } => {
            let machine = match machine {
                Some(machine) => machine,
                None => commander.read(|core| core.home_machine()).await?,
            };
            if let Some(account) = &account {
                let wanted = account.clone();
                let found = commander
                    .read(move |core| store::accounts(core.conn()).map(|rows| rows.contains_key(&wanted)))
                    .await
                    .map_err(RpcError::internal)?;
                if !found {
                    return Err(not_found(account));
                }
            }
            let push = Push::SignIn {
                integration,
                method,
                answers,
                label: label.clone(),
            };
            let reply = ask(commander, &machine, push, ASK_WAIT).await?;
            if let ftll_protocol::Reply::Provider(ftll_protocol::provider::Reply::SignIn { sign_in }) = &reply
            {
                let mut sign_ins = commander
                    .credentials()
                    .sign_ins
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                if sign_ins.len() >= MAX_SIGN_INS {
                    sign_ins.clear();
                }
                sign_ins.insert(
                    (machine, sign_in.attempt.clone()),
                    SignIn {
                        scope,
                        label,
                        account,
                    },
                );
            }
            Ok(reply)
        }
        Command::Import {
            machine,
            credentials,
            scope,
        } => {
            let reply = ask(commander, &machine, Push::Export { ids: credentials }, ASK_WAIT).await?;
            let ftll_protocol::Reply::Account(Reply::Exported { captured }) = reply else {
                return Err(RpcError::internal(
                    "the machine answered an export with something else",
                ));
            };
            let mut kept = Vec::new();
            for one in captured {
                let (account, _) = capture(commander, &machine, one, scope.clone(), None, None).await?;
                kept.push(account);
            }
            let now = ftll_store::now();
            let online = online(commander).await;
            let accounts = commander
                .read(move |core| list(core, &online, now))
                .await?
                .into_iter()
                .filter(|account| kept.contains(&account.id))
                .collect();
            Ok(wrap(Reply::Accounts { accounts }))
        }
        Command::Activate { id: account, on } => {
            change(commander, id, account, vault::Change::Activate(on)).await
        }
        Command::Rename { id: account, label } => {
            change(commander, id, account, vault::Change::Rename(label)).await
        }
        Command::SetMachines { id: account, scope } => {
            change(commander, id, account, vault::Change::SetMachines(scope)).await
        }
        Command::Remove { id: account } => change(commander, id, account, vault::Change::Remove)
            .await
            .map(|_| ftll_protocol::Reply::Accepted),
    }
}

/// The machines linked now.
async fn online(commander: &Arc<Commander>) -> Vec<MachineId> {
    commander
        .read(|core| core.machines())
        .await
        .into_iter()
        .map(|machine| machine.id)
        .filter(|machine| commander.is_online(machine))
        .collect()
}

/// Changes one account under the core's lock ([`vault::change`]), then wakes the pushes.
async fn change(
    commander: &Arc<Commander>,
    id: RequestId,
    account: AccountId,
    change: vault::Change,
) -> Result<ftll_protocol::Reply, RpcError> {
    let online = online(commander).await;
    let (reply, committed) = commander
        .with(move |inner| vault::change(&mut inner.core, &id, &account, change, &online, ftll_store::now()))
        .await?;
    if committed {
        changed(commander);
    }
    Ok(reply)
}

/// Every account, as apps see them.
pub fn list(core: &Core, online: &[MachineId], now: Millis) -> Result<Vec<Account>, RpcError> {
    let machines: Vec<MachineId> = core.machines().into_iter().map(|m| m.id).collect();
    accounts_in(core.conn(), &machines, online, now)
}

pub(crate) fn accounts_in(
    conn: &rusqlite::Connection,
    machines: &[MachineId],
    online: &[MachineId],
    now: Millis,
) -> Result<Vec<Account>, RpcError> {
    let rows = store::accounts(conn).map_err(RpcError::internal)?;
    let active = store::active(conn).map_err(RpcError::internal)?;
    let copies = store::machines(conn).map_err(RpcError::internal)?;
    let mut out = Vec::new();
    for row in rows.values() {
        let on: Vec<OnMachine> = machines
            .iter()
            .filter(|machine| row.scope.includes(machine))
            .map(|machine| {
                let applied = match copies.get(&(row.id.clone(), machine.clone())) {
                    Some((version, Applied::Failed { reason })) if *version == row.version => {
                        Applied::Failed {
                            reason: reason.clone(),
                        }
                    }
                    Some((version, Applied::Applied)) if *version == row.version => Applied::Applied,
                    _ => Applied::Pending,
                };
                OnMachine {
                    active: active_on(&rows, &active, &row.integration, machine).as_ref() == Some(&row.id),
                    machine: machine.clone(),
                    applied,
                }
            })
            .collect();
        let everywhere = active_everywhere(&rows, &active, &row.integration).as_ref() == Some(&row.id);
        // Display only: a login that expired a while ago with no machine online to refresh it.
        let state = match (&row.state, row.expires_at) {
            (State::Ok, Some(expires))
                if row.kind == Kind::Oauth
                    && expires + 60 * 60 * 1000 < now
                    && !on.iter().any(|m| online.contains(&m.machine)) =>
            {
                State::Expiring
            }
            (state, _) => state.clone(),
        };
        out.push(Account {
            id: row.id.clone(),
            integration: row.integration.clone(),
            method: row.method.clone(),
            label: row.label.clone(),
            kind: row.kind,
            scope: row.scope.clone(),
            state,
            version: row.version,
            created_at: row.created_at,
            updated_at: row.updated_at,
            last_used_at: row.last_used_at,
            expires_at: row.expires_at,
            active: everywhere,
            machines: on,
            endpoint: row.endpoint.clone(),
            origin: row.origin.clone(),
        });
    }
    Ok(out)
}

/// The account agents use for `integration` where no machine chooses: the one chosen
/// everywhere, else the oldest.
fn active_everywhere(
    rows: &BTreeMap<AccountId, Row>,
    active: &BTreeMap<(String, Option<MachineId>), AccountId>,
    integration: &str,
) -> Option<AccountId> {
    if let Some(chosen) = active.get(&(integration.to_owned(), None))
        && rows.contains_key(chosen)
    {
        return Some(chosen.clone());
    }
    rows.values()
        .filter(|row| row.integration == integration)
        .min_by_key(|row| (row.created_at, row.id.clone()))
        .map(|row| row.id.clone())
}

/// The account agents use for `integration` on `machine`: the machine's choice, else the one
/// chosen everywhere, else the oldest, each only if the machine has it. At most one.
pub fn active_on(
    rows: &BTreeMap<AccountId, Row>,
    active: &BTreeMap<(String, Option<MachineId>), AccountId>,
    integration: &str,
    machine: &MachineId,
) -> Option<AccountId> {
    let has = |id: &AccountId| {
        rows.get(id)
            .is_some_and(|row| row.integration == integration && row.scope.includes(machine))
    };
    for choice in [
        active.get(&(integration.to_owned(), Some(machine.clone()))),
        active.get(&(integration.to_owned(), None)),
    ]
    .into_iter()
    .flatten()
    {
        if has(choice) {
            return Some(choice.clone());
        }
    }
    rows.values()
        .filter(|row| row.integration == integration && row.scope.includes(machine))
        .min_by_key(|row| (row.created_at, row.id.clone()))
        .map(|row| row.id.clone())
}

/// Sends `push` to `machine` on the link it dialed and waits for the answer. Never queued.
pub(crate) async fn ask(
    commander: &Arc<Commander>,
    machine: &MachineId,
    push: Push,
    wait: Duration,
) -> Result<ftll_protocol::Reply, RpcError> {
    let Some(linked) = commander
        .linked(machine)
        .filter(|linked| !linked.link.is_closed())
    else {
        return Err(RpcError::new(
            ErrorCode::Unreachable,
            format!("{machine} is offline; accounts change only on a machine that is there"),
        ));
    };
    let request = ClientRequest::new(
        RequestId(format!(
            "credentials:{machine}:{}:{}",
            ftll_store::now(),
            new_id()
        )),
        Request::Command(ftll_protocol::Command::Credentials(push)),
    );
    match linked
        .link
        .request_within::<_, ftll_protocol::Reply>(&request, wait)
        .await
    {
        Ok(reply) => Ok(reply),
        Err(LinkError::Remote(error)) => Err(error),
        Err(error) => Err(RpcError::new(
            ErrorCode::Unreachable,
            format!("{machine} didn't answer: {error}"),
        )),
    }
}

/// The machine to check a new key on: the home machine, else any online one in `scope`.
async fn checker(commander: &Arc<Commander>, scope: &Scope) -> Option<MachineId> {
    let home = commander.read(|core| core.home_machine()).await.ok();
    let online = online(commander).await;
    home.filter(|home| online.contains(home) && scope.includes(home))
        .or_else(|| online.into_iter().find(|machine| scope.includes(machine)))
}

/// Adds a key or an endpoint, after one machine checked it with the provider.
#[expect(
    clippy::too_many_arguments,
    reason = "the request and the account it adds: integration, label, kind, value, scope and endpoint"
)]
async fn add(
    commander: &Arc<Commander>,
    id: RequestId,
    integration: String,
    label: String,
    kind: Kind,
    value: Value,
    scope: Scope,
    mut endpoint: Option<Endpoint>,
) -> Result<ftll_protocol::Reply, RpcError> {
    let receipt = id.clone();
    if let Some(reply) = commander
        .read(move |core| store::receipt(core.conn(), &receipt))
        .await
        .map_err(RpcError::internal)?
    {
        return Ok(reply);
    }
    value.check().map_err(RpcError::bad_request)?;
    let checked = match checker(commander, &scope).await {
        Some(machine) => {
            let push = Push::Check {
                integration: integration.clone(),
                value: value.clone(),
                endpoint: endpoint.clone(),
            };
            match ask(commander, &machine, push, CHECK_WAIT).await {
                Ok(ftll_protocol::Reply::Account(Reply::Checked { check })) => check,
                Ok(_) => Check::Unchecked {
                    reason: "the machine answered the check with something else".into(),
                },
                Err(error) => Check::Unchecked {
                    reason: error.message,
                },
            }
        }
        None => Check::Unchecked {
            reason: "no machine is online to check it".into(),
        },
    };
    match &checked {
        Check::Rejected { reason } => return Err(RpcError::bad_request(reason.clone())),
        Check::Accepted { models } => {
            if let Some(endpoint) = &mut endpoint
                && endpoint.models.is_empty()
            {
                endpoint.models = models
                    .iter()
                    .map(|model| ftll_protocol::credential::EndpointModel {
                        id: model.clone(),
                        name: String::new(),
                    })
                    .collect();
            }
        }
        Check::Unchecked { reason } => {
            tracing::info!(%integration, %reason, "adding an account its provider didn't check");
        }
    }
    if endpoint
        .as_ref()
        .is_some_and(|endpoint| endpoint.models.is_empty())
    {
        return Err(RpcError::bad_request(
            "the endpoint didn't list its models; name the models it serves",
        ));
    }
    let account = new_id();
    let sealer = commander.loadouts().sealer().await?;
    let sealed = seal(&sealer, &account, &value)?;
    drop(value);
    let online = online(commander).await;
    let now = ftll_store::now();
    let row = Row {
        id: account,
        integration,
        method: None,
        label: label.trim().to_owned(),
        kind,
        scope,
        sealed,
        version: 1,
        state: State::Ok,
        expires_at: None,
        endpoint,
        origin: None,
        created_at: now,
        updated_at: now,
        last_used_at: None,
    };
    let (reply, committed) = commander
        .with(move |inner| vault::add(&mut inner.core, &id, row, &online))
        .await?;
    if committed {
        changed(commander);
    }
    Ok(reply)
}

/// Keeps a login `machine` handed up (signed in or imported there): a new account, or a new
/// value for `replace`. A repeat of the same login (same machine, same local id) is the account
/// it already made. Returns the account and its version.
async fn capture(
    commander: &Arc<Commander>,
    machine: &MachineId,
    captured: Captured,
    scope: Scope,
    label: Option<String>,
    replace: Option<AccountId>,
) -> Result<(AccountId, u64), RpcError> {
    let info = captured.value.check().map_err(RpcError::bad_request)?;
    let account = replace.clone().unwrap_or_else(new_id);
    let sealer = commander.loadouts().sealer().await?;
    let sealed = seal(&sealer, &account, &captured.value)?;
    let Captured {
        origin,
        integration,
        label: local_label,
        value,
    } = captured;
    drop(value);
    let capture = vault::Capture {
        machine: machine.clone(),
        origin,
        integration,
        local_label,
        info,
        sealed,
        scope,
        label,
        replace,
        account,
    };
    let (id, version, committed) = commander
        .with(move |inner| vault::capture(&mut inner.core, capture, ftll_store::now()))
        .await?;
    if committed {
        changed(commander);
    }
    Ok((id, version))
}

/// Answers a `credential.*` uplink from `machine` (the link's, never the message's).
pub async fn uplink(
    commander: &Arc<Commander>,
    machine: &MachineId,
    uplink: Uplink,
) -> Result<ftll_protocol::Reply, RpcError> {
    match uplink {
        Uplink::Captured { captured, attempt } => {
            let started = commander
                .credentials()
                .sign_ins
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&(machine.clone(), attempt.clone()))
                .cloned();
            let SignIn {
                scope,
                label,
                account,
            } = started.unwrap_or(SignIn {
                scope: Scope::All,
                label: None,
                account: None,
            });
            let (id, version) = capture(commander, machine, captured, scope, label, account).await?;
            commander
                .credentials()
                .sign_ins
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&(machine.clone(), attempt));
            Ok(wrap(Reply::Kept { id, version }))
        }
        Uplink::Rotated {
            id,
            base_version,
            value,
        } => rotated(commander, machine, id, base_version, value).await,
        Uplink::Broken { id, version, reason } => {
            let machine = machine.clone();
            let moved = commander
                .with(move |inner| {
                    vault::broken(
                        &mut inner.core,
                        &machine,
                        &id,
                        version,
                        &reason,
                        ftll_store::now(),
                    )
                })
                .await?;
            if moved {
                changed(commander);
            }
            Ok(ftll_protocol::Reply::Accepted)
        }
        // S5: machines report use
        Uplink::Used { mut used } => {
            used.truncate(ftll_protocol::credential::MAX_USED);
            let machine = machine.clone();
            // Only `account.list` shows it: nothing to push and no queue to wake.
            commander
                .with(move |inner| vault::used(&mut inner.core, &machine, &used, ftll_store::now()))
                .await?;
            Ok(ftll_protocol::Reply::Accepted)
        }
    }
}

/// Takes a token `machine`'s OpenCode refreshed, only if it was refreshed from the version the
/// vault holds: the first refresh of a version wins, and every machine gets its token set.
async fn rotated(
    commander: &Arc<Commander>,
    machine: &MachineId,
    id: AccountId,
    base_version: u64,
    value: Value,
) -> Result<ftll_protocol::Reply, RpcError> {
    let info = value.check().map_err(RpcError::bad_request)?;
    let sealer = commander.loadouts().sealer().await?;
    let sealed = seal(&sealer, &id, &value)?;
    drop(value);
    let machine = machine.clone();
    let (reply, committed) = commander
        .with(move |inner| {
            vault::rotate(
                &mut inner.core,
                &machine,
                &id,
                base_version,
                sealed,
                &info,
                ftll_store::now(),
            )
        })
        .await?;
    if committed {
        changed(commander);
    }
    Ok(reply)
}

/// One account that needs a person: for the Inbox's alerts (H4's decision queue reads these).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    /// Stable while it waits: `alert:account:<id>:<version>`.
    pub key: String,
    pub account: AccountId,
    pub title: String,
    pub detail: String,
    pub at: Millis,
}

/// Every account whose login every machine says is broken.
pub fn alerts(core: &Core) -> crate::Result<Vec<Alert>> {
    Ok(store::accounts(core.conn())?
        .into_values()
        .filter_map(|row| {
            let (title, detail) = match &row.state {
                State::NeedsSignIn { reason } => (
                    format!(
                        "Sign in to {} again",
                        ftll_protocol::credential::provider_name(&row.integration)
                    ),
                    format!("{}: {reason}", row.label),
                ),
                State::Rejected { reason } => (
                    format!(
                        "{} refused a key",
                        ftll_protocol::credential::provider_name(&row.integration)
                    ),
                    format!("{}: {reason}", row.label),
                ),
                State::Ok | State::Expiring => return None,
            };
            Some(Alert {
                key: format!("alert:account:{}:{}", row.id, row.version),
                account: row.id,
                title,
                detail,
                at: row.updated_at,
            })
        })
        .collect())
}
