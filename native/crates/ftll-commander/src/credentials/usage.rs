//! Read each account once, on a machine that already has that exact login.
//! Usage is informational. A missing answer cannot change the active account.
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use ftll_protocol::credential::{Applied, MAX_METERS, Push, Reply};
use ftll_protocol::{MachineId, RpcError};
use futures_util::{StreamExt, stream};

use super::{ask, list, online, wrap};
use crate::Commander;

pub(super) async fn read(commander: &Arc<Commander>) -> Result<ftll_protocol::Reply, RpcError> {
    let online = online(commander).await;
    let work = commander
        .read(move |core| {
            let mut batches = BTreeMap::<MachineId, BTreeMap<_, _>>::new();
            for account in list(core, &online, ftll_store::now())? {
                if let Some(copy) = account
                    .machines
                    .iter()
                    .filter(|m| online.contains(&m.machine) && m.applied == Applied::Applied)
                    .max_by_key(|m| m.active)
                {
                    batches
                        .entry(copy.machine.clone())
                        .or_default()
                        .insert(account.id, account.version);
                }
            }
            Ok::<_, RpcError>(batches)
        })
        .await?;
    let mut jobs = stream::iter(work)
        .map(|(machine, mut wanted)| async move {
            let accounts = wanted
                .iter()
                .map(|(id, version)| (id.clone(), *version))
                .collect();
            let result = ask(
                commander,
                &machine,
                Push::Usage { accounts },
                Duration::from_secs(12),
            )
            .await;
            let Ok(ftll_protocol::Reply::Account(Reply::Usage { mut reports })) = result else {
                return Vec::new();
            };
            reports.retain(|report| {
                wanted.remove(&report.id) == Some(report.version)
                    && !report.meters.is_empty()
                    && report.meters.len() <= MAX_METERS
                    && report.meters.iter().all(|m| m.reading.valid())
            });
            reports
        })
        .buffer_unordered(4);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
    let mut reports = Vec::new();
    while let Ok(Some(batch)) = tokio::time::timeout_at(deadline, jobs.next()).await {
        reports.extend(batch);
    }
    Ok(wrap(Reply::Usage { reports }))
}
