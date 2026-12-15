//! Giving a satellite its accounts: one task per satellite link, for as long as it is the
//! machine's newest.
//!
//! The first push on every link goes whatever the machine had (its OpenCode may have lost them,
//! and a new machine has none); after that a push goes only when the machine's hash changes: an
//! account added, removed, refreshed, renamed, made active, or moved in or out of its scope.
//! Values go only here, in the push, on the link the satellite dialed.

use std::sync::Arc;
use std::time::Duration;

use ftll_link::{Link, LinkError};
use ftll_protocol::credential::{self, Applied, Endpoint, Push, Reply, Wanted};
use ftll_protocol::{ClientRequest, MachineId, Request, RequestId};

use super::{open, store};
use crate::Commander;
use crate::core::Generation;

/// How long a satellite may take to apply its accounts.
pub const APPLY_WAIT: Duration = Duration::from_secs(2 * 60);
const RETRY: Duration = Duration::from_secs(2);
const MAX_RETRY: Duration = Duration::from_secs(60);

enum Pushed {
    Done,
    Retry,
    Gone,
}

/// Keeps `machine` on its accounts while `link` (of `generation`) is its newest.
pub async fn follow(commander: Arc<Commander>, machine: MachineId, link: Link, generation: Generation) {
    let mut changes = commander.credentials().subscribe();
    changes.mark_changed();
    let mut first = true;
    let mut retry: Option<Duration> = None;
    loop {
        tokio::select! {
            changed = changes.changed() => {
                if changed.is_err() {
                    return;
                }
            }
            _ = link.closed() => return,
            () = tokio::time::sleep(retry.unwrap_or(MAX_RETRY)), if retry.is_some() => {}
        }
        let current = commander
            .linked(&machine)
            .is_some_and(|linked| linked.generation == generation);
        if !current || link.is_closed() {
            return;
        }
        match push(&commander, &machine, &link, first).await {
            Pushed::Done => {
                first = false;
                retry = None;
            }
            Pushed::Retry => retry = Some(retry.map_or(RETRY, |wait| (wait * 2).min(MAX_RETRY))),
            Pushed::Gone => return,
        }
    }
}

/// What `machine` should hold now, its values still sealed.
pub struct Plan {
    pub accounts: Vec<(store::Row, bool)>,
    pub endpoints: Vec<Endpoint>,
    pub release: Vec<String>,
}

pub fn plan(core: &crate::core::Core, machine: &MachineId) -> crate::Result<Plan> {
    let rows = store::accounts(core.conn())?;
    let active = store::active(core.conn())?;
    let mut accounts = Vec::new();
    let mut endpoints: Vec<Endpoint> = Vec::new();
    for row in rows.values().filter(|row| row.scope.includes(machine)) {
        let on = super::active_on(&rows, &active, &row.integration, machine).as_ref() == Some(&row.id);
        if let Some(endpoint) = &row.endpoint
            && !endpoints.iter().any(|known| known.id == endpoint.id)
        {
            endpoints.push(endpoint.clone());
        }
        accounts.push((row.clone(), on));
    }
    Ok(Plan {
        accounts,
        endpoints,
        release: store::releases(core.conn(), machine)?,
    })
}

async fn push(commander: &Arc<Commander>, machine: &MachineId, link: &Link, first: bool) -> Pushed {
    let wanted = machine.clone();
    let planned = commander
        .read(move |core| {
            let plan = plan(core, &wanted)?;
            let pushed = store::pushed(core.conn(), &wanted)?;
            Ok::<_, crate::Error>((plan, pushed))
        })
        .await;
    let (plan, pushed) = match planned {
        Ok(planned) => planned,
        Err(error) => {
            tracing::error!(%machine, %error, "could not work out a machine's accounts");
            return Pushed::Retry;
        }
    };
    let sealer = if plan.accounts.is_empty() {
        None
    } else {
        match commander.loadouts().sealer().await {
            Ok(sealer) => Some(sealer),
            Err(error) => {
                tracing::error!(%machine, %error, "could not open the secrets key");
                return Pushed::Retry;
            }
        }
    };
    let mut accounts = Vec::new();
    for (row, active) in &plan.accounts {
        let Some(sealer) = &sealer else { break };
        match open(sealer, row) {
            Ok(value) => accounts.push(Wanted {
                id: row.id.clone(),
                integration: row.integration.clone(),
                label: row.label.clone(),
                kind: row.kind,
                version: row.version,
                value,
                active: *active,
            }),
            Err(error) => tracing::error!(account = %row.id, %error, "could not open an account"),
        }
    }
    let hash = credential::push_hash(&accounts, &plan.endpoints, &plan.release);
    if !first && pushed.as_deref() == Some(hash.as_str()) {
        return Pushed::Done;
    }
    let count = accounts.len();
    let request = ClientRequest::new(
        RequestId(format!("credentials:{machine}:{hash}:{}", ftll_store::now())),
        Request::Command(ftll_protocol::Command::Credentials(Push::Apply {
            hash: hash.clone(),
            accounts,
            endpoints: plan.endpoints,
            release: plan.release,
        })),
    );
    tracing::info!(%machine, accounts = count, %hash, "pushing accounts");
    match link
        .request_within::<_, ftll_protocol::Reply>(&request, APPLY_WAIT)
        .await
    {
        Ok(ftll_protocol::Reply::Account(Reply::Applied {
            hash: applied,
            results,
            released,
        })) => {
            let failed = results
                .iter()
                .any(|result| matches!(result.applied, Applied::Failed { .. }));
            record(commander, machine, &applied, results, released, !failed).await;
            if failed { Pushed::Retry } else { Pushed::Done }
        }
        Ok(other) => {
            tracing::warn!(%machine, "the satellite answered credentials.apply with {other:?}");
            Pushed::Retry
        }
        Err(LinkError::Remote(error)) => {
            tracing::warn!(%machine, %error, "the satellite could not take its accounts");
            Pushed::Retry
        }
        Err(error) if link.is_closed() => {
            tracing::debug!(%machine, %error, "the link went while pushing accounts");
            Pushed::Gone
        }
        Err(error) => {
            tracing::warn!(%machine, %error, "credentials.apply got no answer; trying again");
            Pushed::Retry
        }
    }
}

/// Records what `machine` took ([`super::vault::record`]).
async fn record(
    commander: &Arc<Commander>,
    machine: &MachineId,
    hash: &str,
    results: Vec<credential::Outcome>,
    released: Vec<String>,
    whole: bool,
) {
    let (machine, hash) = (machine.clone(), hash.to_owned());
    let recorded = commander
        .with(move |inner| {
            super::vault::record(
                &mut inner.core,
                &machine,
                &hash,
                &results,
                &released,
                whole,
                ftll_store::now(),
            )
        })
        .await;
    if let Err(error) = recorded {
        tracing::error!(%error, "could not record a machine's accounts");
    }
}
