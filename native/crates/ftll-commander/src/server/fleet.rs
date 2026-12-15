//! `subscribe_fleet`: the whole [`Fleet`] now, then again whenever it changes, for the Machines
//! screen. It wakes on a link coming or going, a heartbeat, a device or name changing, and every
//! [`crate::fleet::RECHECK`] for what moves without telling (routes, loadout drift), and sends
//! only when the fleet differs from what this client last got.

use std::sync::Arc;

use ftll_link::{IncomingRequest, Link, Payload};
use ftll_protocol::machine::{Fleet, Scope};
use ftll_protocol::{ErrorCode, Notification, Reply, RequestId, RpcError, StreamItem};
use tokio::task::AbortHandle;

use super::Commander;
use crate::auth::Identity;

fn internal(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

/// The fleet this subscriber can see on its link.
async fn snapshot(commander: &Arc<Commander>, identity: &Identity) -> Result<Fleet, RpcError> {
    let admin = identity.has(Scope::Admin);
    let (mut machines, config, values) = commander
        .read(|core| {
            (
                core.machines(),
                crate::loadout::machine_states(core),
                // Build hosts and device mirrors (F1): each machine's roles.
                crate::settings::store::load(core.conn()),
            )
        })
        .await;
    let config = config?;
    let values = values.map_err(internal)?;
    for machine in &mut machines {
        machine.route = commander.route_of(&machine.id);
    }
    let devices = if admin {
        let trust = commander.trust().clone();
        tokio::task::spawn_blocking(move || trust.list())
            .await
            .map_err(internal)??
    } else {
        Vec::new()
    };
    let mut fleet = commander.fleet().fleet(
        commander.name().to_owned(),
        commander.home().cloned(),
        machines,
        config,
        devices,
        admin,
        ftll_store::now(),
        &values,
    );
    fleet.you = identity.device().cloned();
    // SSH bootstrap (P2): adding machines is an admin's, so are its jobs.
    if admin {
        fleet.ssh = commander.ssh().jobs();
        // Boat machines (V1): renting is an admin's too.
        fleet.rent = crate::provision::rent(commander).await.ok();
    }
    // Builds (F2): every open build and the newest done, and how busy each host is.
    let (shown, busy) = commander
        .read(|core| {
            (
                crate::build::shown(core, crate::build::RECENT),
                crate::build::busy(core),
            )
        })
        .await;
    fleet.activity.builds = shown.map_err(internal)?;
    let busy = busy.map_err(internal)?;
    for machine in &mut fleet.machines {
        if let Some(host) = machine.host.as_mut() {
            host.builds_running = busy
                .iter()
                .find(|(m, _)| m == &machine.machine.id)
                .map_or(0, |(_, n)| *n);
        }
    }
    // Build hosts and device mirrors (F1): leased devices, and how many each host holds.
    fleet.activity.leases = crate::devices::held(commander).await;
    for m in &mut fleet.machines {
        if let Some(host) = &mut m.host {
            host.devices_leased = fleet
                .activity
                .leases
                .iter()
                .filter(|l| l.host == m.machine.id)
                .count() as u32;
        }
    }
    // Thread transfer (H9): each thread's latest move.
    fleet.moves = commander
        .read(|core| crate::transfer::shown(core, ftll_store::now()))
        .await
        .map_err(internal)?;
    Ok(fleet)
}

fn payload(id: &RequestId, fleet: Fleet) -> Result<Payload, RpcError> {
    Payload::json(&Notification::Stream {
        subscription: id.clone(),
        item: StreamItem::Fleet(Box::new(fleet)),
    })
    .map_err(internal)
}

pub async fn subscribe(
    commander: &Arc<Commander>,
    identity: &Identity,
    incoming: IncomingRequest,
    link: &Link,
    id: &RequestId,
) -> Option<AbortHandle> {
    // Subscribed to the signals before the first read, so a change between them is not missed.
    let mut links = commander.link_changes();
    let mut changes = commander.fleet().changes();
    // Builds (F2)
    let mut builds = commander.builds().changes();
    let first = match snapshot(commander, identity).await {
        Ok(fleet) => fleet,
        Err(error) => {
            let _ = incoming.fail(error);
            return None;
        }
    };
    let initial = match payload(id, first.clone()) {
        Ok(initial) => initial,
        Err(error) => {
            let _ = incoming.fail(error);
            return None;
        }
    };
    incoming.reply(&Reply::Subscribed).ok()?;
    let (commander, link, id) = (commander.clone(), link.clone(), id.clone());
    let identity = identity.clone();
    let task = tokio::spawn(async move {
        if !super::subscriptions::send(&link, initial).await {
            return;
        }
        let mut last = first;
        loop {
            tokio::select! {
                changed = links.changed() => if changed.is_err() { return },
                changed = changes.changed() => if changed.is_err() { return },
                changed = builds.changed() => if changed.is_err() { return },
                () = tokio::time::sleep(crate::fleet::RECHECK) => {}
            }
            let fleet = match snapshot(&commander, &identity).await {
                Ok(fleet) => fleet,
                Err(error) => {
                    tracing::warn!(%error, "could not read the fleet for a subscriber");
                    continue;
                }
            };
            if fleet == last {
                continue;
            }
            let Ok(next) = payload(&id, fleet.clone()) else {
                continue;
            };
            if !super::subscriptions::send(&link, next).await {
                return;
            }
            last = fleet;
        }
    });
    Some(task.abort_handle())
}
