//! The fleet map's traffic (V2): `Request::SubscribeFlows`. While an app watches, the commander
//! samples each of its links' running totals every [`SAMPLE_MS`] and sends the rates: per
//! satellite and per paired app, by the control channel and each lane kind, with route and round
//! trip. Nothing runs while nobody watches, and a sample that changed nothing isn't sent.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ftll_link::traffic::{SLOTS, TrafficSample};
use ftll_link::{IncomingRequest, Link, Payload};
use ftll_protocol::flows::{FlowKind, Flows, LinkFlow, Peer, Rate, SAMPLE_MS};
use ftll_protocol::machine::{DeviceId, Scope};
use ftll_protocol::rpc::{Notification, StreamItem};
use ftll_protocol::{ErrorCode, Reply, RequestId, RpcError};
use tokio::task::AbortHandle;

use crate::server::Commander;

/// Which flow each link slot is ([`ftll_link::traffic::slot`]).
const KINDS: [FlowKind; SLOTS] = [
    FlowKind::Turns,
    FlowKind::Files,
    FlowKind::Logs,
    FlowKind::Terminals,
    FlowKind::Devices,
    FlowKind::Scenes,
];

// A device can have several connections. Compare each with its own previous counters.
type Samples = HashMap<(Peer, u64), (TrafficSample, Instant)>;

pub async fn subscribe(
    commander: &Arc<Commander>,
    identity: &crate::auth::Identity,
    incoming: IncomingRequest,
    link: &Link,
    id: &RequestId,
) -> Option<AbortHandle> {
    incoming.reply(&Reply::Subscribed).ok()?;
    let (commander, link, id) = (commander.clone(), link.clone(), id.clone());
    let admin = identity.has(Scope::Admin);
    let device = identity.device().cloned();
    let task = tokio::spawn(async move {
        let mut last = Samples::new();
        let mut sent: Option<Vec<LinkFlow>> = None;
        let mut tick = tokio::time::interval(Duration::from_millis(SAMPLE_MS));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            let links = sample(
                &commander,
                &link,
                device.as_ref(),
                admin,
                &mut last,
                Instant::now(),
            );
            if sent.as_ref() == Some(&links) {
                continue;
            }
            let flows = Flows {
                at: ftll_store::now(),
                links: links.clone(),
            };
            let Ok(payload) = payload(&id, flows) else { return };
            if link
                .notify_traffic(payload, crate::server::BACKED_UP)
                .await
                .is_err()
            {
                return;
            }
            sent = Some(links);
        }
    });
    Some(task.abort_handle())
}

fn payload(id: &RequestId, flows: Flows) -> Result<Payload, RpcError> {
    Payload::json(&Notification::Stream {
        subscription: id.clone(),
        item: StreamItem::Flows(Box::new(flows)),
    })
    .map_err(|e| RpcError::new(ErrorCode::Internal, e.to_string()))
}

/// Every live link's rates since its last sample. A link first seen this sample reports none
/// yet: it has nothing to compare against.
/// The viewer's own link is [`Peer::Viewer`], named by its device when it is a paired app.
fn sample(
    commander: &Commander,
    viewer: &Link,
    viewer_device: Option<&DeviceId>,
    admin: bool,
    last: &mut Samples,
    now: Instant,
) -> Vec<LinkFlow> {
    // Match the fleet snapshot: only admins receive the list of other paired apps.
    let apps = if admin {
        commander.trust().client_links()
    } else {
        Vec::new()
    };
    let machines = commander
        .linked_machines()
        .into_iter()
        .filter(|(machine, _, _)| Some(machine) != commander.home())
        .map(|(machine, id, link)| (Peer::Machine(machine), id, link));
    let clients = apps
        .into_iter()
        .filter(|(_, _, link)| !link.same(viewer))
        .map(|(device, id, link)| {
            let peer = if Some(&device) == viewer_device {
                Peer::Viewer
            } else {
                Peer::App(device)
            };
            (peer, id, link)
        });
    let mut peers: Vec<_> = machines.chain(clients).collect();
    // The newest connection supplies the route. For the viewer use this very connection.
    peers.sort_unstable_by_key(|(_, id, _)| *id);
    peers.push((Peer::Viewer, u64::MAX, viewer.clone()));
    let mut out = BTreeMap::new();
    let previous = std::mem::take(last);
    let network = commander.network();
    for (peer, id, link) in peers {
        let current = link.traffic();
        let key = (peer.clone(), id);
        let flow = out.entry(peer.clone()).or_insert_with(|| LinkFlow {
            peer,
            route: None,
            rtt_ms: None,
            rates: Vec::new(),
        });
        flow.route = Some(crate::network::route(&link, network.as_deref()));
        flow.rtt_ms = current
            .rtt
            .map(|rtt| u32::try_from(rtt.as_millis()).unwrap_or(u32::MAX).max(1));
        if let Some((before, at)) = previous.get(&key) {
            for r in rates(before, &current, now.duration_since(*at)) {
                if let Some(total) = flow.rates.iter_mut().find(|t| t.kind == r.kind) {
                    total.out_bytes = total.out_bytes.saturating_add(r.out_bytes);
                    total.in_bytes = total.in_bytes.saturating_add(r.in_bytes);
                    total.out_messages = total.out_messages.saturating_add(r.out_messages);
                    total.in_messages = total.in_messages.saturating_add(r.in_messages);
                } else {
                    flow.rates.push(r);
                }
            }
        }
        last.insert(key, (current, now));
    }
    out.into_values().collect()
}

/// Per-second rates between two samples, only for kinds that moved.
pub fn rates(before: &TrafficSample, after: &TrafficSample, elapsed: Duration) -> Vec<Rate> {
    let secs = elapsed.as_secs_f64().max(0.001);
    let per = |a: u64, b: u64| (b.saturating_sub(a) as f64 / secs).round() as u64;
    (0..SLOTS)
        .map(|i| Rate {
            kind: KINDS[i],
            out_bytes: per(before.out_bytes[i], after.out_bytes[i]),
            in_bytes: per(before.in_bytes[i], after.in_bytes[i]),
            out_messages: u32::try_from(per(before.out_messages[i], after.out_messages[i]))
                .unwrap_or(u32::MAX),
            in_messages: u32::try_from(per(before.in_messages[i], after.in_messages[i])).unwrap_or(u32::MAX),
        })
        .filter(|r| r.bytes() > 0)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_are_per_second_and_only_for_what_moved() {
        let before = TrafficSample::default();
        let mut after = TrafficSample::default();
        after.out_bytes[4] = 500_000;
        after.out_messages[4] = 30;
        after.in_bytes[0] = 250;
        let got = rates(&before, &after, Duration::from_millis(250));
        assert_eq!(got.len(), 2);
        let screen = got.iter().find(|r| r.kind == FlowKind::Devices).unwrap();
        assert_eq!((screen.out_bytes, screen.out_messages), (2_000_000, 120));
        let turns = got.iter().find(|r| r.kind == FlowKind::Turns).unwrap();
        assert_eq!(turns.in_bytes, 1_000);
    }
}
