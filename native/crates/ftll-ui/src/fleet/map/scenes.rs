//! The fleet map's scenes: the Boat fleet (this Mac the commander, studio a build and simulator
//! machine, pi offline, Boat machines, the laptop app) with live traffic: a build offload to
//! studio, a device mirror from it, and a 3D scene from a Boat machine, all forwarded to the app.

use ftll_client::{Topic, Update};
use ftll_protocol::flows::{FlowKind, Flows, LinkFlow, Peer, Rate};
use ftll_protocol::machine::Route;
use ftll_protocol::rpc::StreamItem;

use crate::app::State;
use crate::fleet::Tab;

fn rate(kind: FlowKind, out_bytes: u64, in_bytes: u64) -> Rate {
    Rate {
        kind,
        out_bytes,
        in_bytes,
        out_messages: (out_bytes / 16_000).max(u64::from(out_bytes > 0)) as u32,
        in_messages: (in_bytes / 16_000).max(u64::from(in_bytes > 0)) as u32,
    }
}

/// The traffic the scenes show.
pub fn flows() -> Flows {
    Flows {
        at: 0,
        links: vec![
            LinkFlow {
                peer: Peer::Machine("studio".into()),
                route: Some(Route::RelayedCommander),
                rtt_ms: Some(38),
                rates: vec![
                    rate(FlowKind::Turns, 3_200, 6_400),
                    // The build offload: the tree out, artifacts back, its log as it runs.
                    rate(FlowKind::Files, 2_400_000, 180_000),
                    rate(FlowKind::Logs, 0, 24_000),
                    // A leased simulator's mirror.
                    rate(FlowKind::Devices, 1_200, 1_600_000),
                ],
            },
            LinkFlow {
                peer: Peer::Machine("boat-3f9a2c".into()),
                route: Some(Route::Direct),
                rtt_ms: Some(61),
                rates: vec![
                    rate(FlowKind::Turns, 2_100, 2_600),
                    // A thread's 3D scene, built on the Boat machine.
                    rate(FlowKind::Scenes, 800, 900_000),
                ],
            },
            LinkFlow {
                peer: Peer::Machine("boat-71be04".into()),
                route: Some(Route::RelayedN0),
                rtt_ms: Some(112),
                rates: vec![],
            },
            LinkFlow {
                peer: Peer::App(ftll_protocol::machine::DeviceId("dev_laptop".into())),
                route: Some(Route::Lan),
                rtt_ms: Some(4),
                rates: vec![rate(FlowKind::Turns, 9_000, 1_200)],
            },
            // This Mac's own app, watching: the mirror and the 3D scene come to it.
            LinkFlow {
                peer: Peer::Viewer,
                route: Some(Route::Local),
                rtt_ms: Some(1),
                rates: vec![
                    rate(FlowKind::Turns, 14_000, 1_800),
                    rate(FlowKind::Devices, 1_600_000, 2_400),
                    rate(FlowKind::Scenes, 900_000, 600),
                ],
            },
        ],
        viewer: None,
    }
}

/// The Map with live traffic.
pub fn map(s: &mut State) {
    crate::boat::scenes::screen(s);
    s.fleet.tab = Tab::Map;
    // The laptop is linked now: its traffic is the app's.
    if let Some(fleet) = s.store.fleet.as_mut() {
        for d in &mut fleet.devices {
            if d.id.0 == "dev_laptop" {
                d.links = 1;
            }
        }
    }
    s.apply(Update::Stream {
        topic: Topic::Flows,
        item: StreamItem::Flows(Box::new(flows())),
    });
    s.fleet.map.clock = 1.3;
}

/// The Map with studio open in the side card.
pub fn node(s: &mut State) {
    map(s);
    s.map_select(Some(super::Node::Machine("studio".into())));
}

/// The Map with the laptop's link open: its lanes and rates.
pub fn link(s: &mut State) {
    map(s);
    s.map_open_link(Some(super::Node::App(ftll_protocol::machine::DeviceId(
        "laptop".into(),
    ))));
}

/// A fleet of one: the commander and this app, and the place for a second machine.
pub fn one(s: &mut State) {
    crate::machines::scenes::screen(s);
    if let Some(fleet) = s.store.fleet.as_mut() {
        let home = fleet.home.clone();
        fleet.machines.retain(|m| Some(&m.machine.id) == home.as_ref());
        fleet.devices.clear();
    }
    s.fleet.tab = Tab::Map;
    s.apply(Update::Stream {
        topic: Topic::Flows,
        item: StreamItem::Flows(Box::new(Flows {
            at: 0,
            links: vec![LinkFlow {
                peer: Peer::Viewer,
                route: Some(Route::Local),
                rtt_ms: Some(1),
                rates: vec![rate(FlowKind::Turns, 18_000, 2_600)],
            }],
            viewer: None,
        })),
    });
    s.fleet.map.clock = 1.3;
}

/// The Map with no traffic: it draws, then rests.
pub fn quiet(s: &mut State) {
    crate::boat::scenes::screen(s);
    s.fleet.tab = Tab::Map;
}
