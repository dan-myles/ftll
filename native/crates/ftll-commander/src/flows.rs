//! The fleet map's traffic (V2): `Request::SubscribeFlows`. While an app watches, the commander
//! samples each of its links' running totals every [`SAMPLE_MS`] and sends the rates: per
//! satellite and per paired app, by the control channel and each lane kind, with route and round
//! trip. Nothing runs while nobody watches, and a sample that changed nothing isn't sent.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ftll_link::traffic::{SLOTS, TrafficSample};
use ftll_link::{IncomingRequest, Link, Payload};
use ftll_protocol::flows::{FlowKind, Flows, LinkFlow, Peer, Rate, SAMPLE_MS};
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

pub async fn subscribe(
    commander: &Arc<Commander>,
    incoming: IncomingRequest,
    link: &Link,
    id: &RequestId,
) -> Option<AbortHandle> {
    incoming.reply(&Reply::Subscribed).ok()?;
    let (commander, link, id) = (commander.clone(), link.clone(), id.clone());
    let task = tokio::spawn(async move {
        let mut last: HashMap<Peer, (TrafficSample, Instant)> = HashMap::new();
        let mut sent: Option<Vec<LinkFlow>> = None;
        let mut tick = tokio::time::interval(Duration::from_millis(SAMPLE_MS));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            let (links, viewer) = sample(&commander, &link, &mut last, Instant::now());
            if sent.as_ref() == Some(&links) {
                continue;
            }
            let flows = Flows {
                at: ftll_store::now(),
                links: links.clone(),
                viewer,
            };
            let Ok(payload) = payload(&id, flows) else { return };
            if !crate::server::send_stream(&link, payload).await {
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
    last: &mut HashMap<Peer, (TrafficSample, Instant)>,
    now: Instant,
) -> (Vec<LinkFlow>, Option<ftll_protocol::machine::DeviceId>) {
    let mut peers: Vec<(Peer, Link, Option<ftll_protocol::machine::Route>)> = Vec::new();
    for (machine, link) in commander.linked_machines() {
        let route = commander.route_of(&machine);
        peers.push((Peer::Machine(machine), link, route));
    }
    let mut viewer_device = None;
    for (device, link) in commander.trust().client_links() {
        if link.same(viewer) {
            viewer_device = Some(device);
            continue;
        }
        let route = Some(crate::network::route(&link, commander.network().as_deref()));
        peers.push((Peer::App(device), link, route));
    }
    let route = Some(crate::network::route(viewer, commander.network().as_deref()));
    peers.push((Peer::Viewer, viewer.clone(), route));
    let mut out = Vec::with_capacity(peers.len());
    let mut seen = Vec::with_capacity(peers.len());
    for (peer, link, route) in peers {
        let now_sample = link.traffic();
        let rates = match last.get(&peer) {
            Some((before, at)) => rates(before, &now_sample, now.duration_since(*at)),
            None => Vec::new(),
        };
        last.insert(peer.clone(), (now_sample, now));
        seen.push(peer.clone());
        out.push(LinkFlow {
            peer,
            route,
            rtt_ms: now_sample
                .rtt
                .map(|rtt| u32::try_from(rtt.as_millis()).unwrap_or(u32::MAX).max(1)),
            rates,
        });
    }
    last.retain(|peer, _| seen.contains(peer));
    out.sort_by(|a, b| format!("{:?}", a.peer).cmp(&format!("{:?}", b.peer)));
    (out, viewer_device)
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
