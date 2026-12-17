//! The fleet map's scenes: the Boat fleet (this Mac the commander, studio a build and simulator
//! machine, pi offline, Boat machines, this MacBook) with live traffic: a build offload to
//! studio, a device mirror from it, and a 3D scene from a Boat machine, all forwarded to the app.

use ftll_client::{Topic, Update};
use ftll_protocol::flows::{FlowKind, Flows, LinkFlow, Peer, Rate};
use ftll_protocol::machine::{DeviceId, Route};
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
            // The MacBook, watching from across the room: the mirror and the 3D scene come to it.
            LinkFlow {
                peer: Peer::Viewer,
                route: Some(Route::Lan),
                rtt_ms: Some(4),
                rates: vec![
                    rate(FlowKind::Turns, 14_000, 1_800),
                    rate(FlowKind::Devices, 1_600_000, 2_400),
                    rate(FlowKind::Scenes, 900_000, 600),
                ],
            },
        ],
    }
}

fn laptop() -> DeviceId {
    DeviceId("dev_laptop".into())
}

/// The laptop is this app: a MacBook, linked to its commander.
fn macbook(s: &mut State) {
    if let Some(fleet) = s.store.fleet.as_mut() {
        fleet.you = Some(laptop());
        s.machines.connector = Some(std::sync::Arc::new(crate::machines::scenes::ClientOf(
            fleet.commander.clone(),
        )));
        for d in &mut fleet.devices {
            if d.id == laptop() {
                d.name = "MacBook".into();
                d.links = 1;
            }
        }
    }
}

/// The Map with live traffic.
pub fn map(s: &mut State) {
    crate::boat::scenes::screen(s);
    s.fleet.tab = Tab::Map;
    macbook(s);
    s.apply(Update::Stream {
        topic: Topic::Flows,
        item: StreamItem::Flows(Box::new(flows())),
    });
    s.fleet.map.clock = 1.3;
}

/// The four-machine fleet in Paper 05, viewed on a second Mac.
pub fn four(s: &mut State) {
    use crate::machines::scenes::{HostKind, host, machine, with_fleet};
    use ftll_protocol::fleet::Label;
    use ftll_protocol::machine::DeviceStatus;

    crate::boat::scenes::screen(s);
    let mut fleet = s.store.fleet.take().unwrap();
    fleet
        .devices
        .retain(|d| d.id == laptop() && d.status == DeviceStatus::Active);
    // Retain the running Boat VM and drop both offline rentals.
    fleet.machines.truncate(4);
    let (home, peers) = fleet.machines.split_first_mut().unwrap();
    home.host
        .as_mut()
        .unwrap()
        .labels
        .push(Label::detected("hardware", Some("Mac-mini")));
    let [forge, studio, boat] = peers else {
        unreachable!()
    };
    forge.machine = machine("forge", "linux", "x86_64", true, Some(Route::Lan), 2);
    forge.config = None;
    studio.machine = machine("studio", "macos", "aarch64", true, Some(Route::Lan), 0);
    studio.host = Some(host(HostKind::MacThreads));
    studio
        .host
        .as_mut()
        .unwrap()
        .labels
        .push(Label::detected("hardware", Some("Mac-Studio")));
    studio.config = None;
    studio.backend = crate::machines::scenes::opencode();
    boat.machine.label = Some("boat-1".into());
    forge.host.as_mut().unwrap().roles.build_slots = 2;
    for (m, limit) in [(home, 4), (forge, 8), (studio, 6), (boat, 2)] {
        let host = m.host.as_mut().unwrap();
        host.roles.threads = true;
        host.roles.thread_slots = Some(limit);
        if let Some(cap) = host.capabilities.iter_mut().find(|c| c.key == "threads") {
            cap.state = ftll_protocol::fleet::CapState::Available;
        }
    }
    fleet.rent.as_mut().unwrap().machines.truncate(1);
    with_fleet(s, fleet);
    macbook(s);
    s.fleet.tab = Tab::Map;
    s.apply(Update::Link(ftll_client::LinkInfo {
        name: crate::scenes::EXAMPLE_HOST.into(),
        software: None,
        route: Some(Route::Lan),
        rtt_ms: Some(4),
    }));
    let link = |peer, route, ms| LinkFlow {
        peer,
        route: Some(route),
        rtt_ms: Some(ms),
        rates: Vec::new(),
    };
    s.apply(Update::Stream {
        topic: Topic::Flows,
        item: StreamItem::Flows(Box::new(Flows {
            at: 0,
            links: vec![
                link(Peer::Viewer, Route::Lan, 4),
                link(Peer::Machine("forge".into()), Route::Lan, 8),
                link(Peer::Machine("studio".into()), Route::Lan, 6),
                link(Peer::Machine("boat-3f9a2c".into()), Route::Relayed, 42),
            ],
        })),
    });
}

pub fn list(s: &mut State) {
    four(s);
    s.show_fleet_controls();
}

/// The Map with studio open in the side card.
pub fn node(s: &mut State) {
    map(s);
    s.map_select(Some(super::Node::Machine("studio".into())));
}

/// The Map with this app's link open: its lanes and rates.
pub fn link(s: &mut State) {
    map(s);
    s.map_open_link(Some(super::Node::You));
}

/// A fleet of one: the commander, this MacBook linked to it, and the place for a second machine.
pub fn one(s: &mut State) {
    crate::machines::scenes::client(s);
    if let Some(fleet) = s.store.fleet.as_mut() {
        fleet.devices.retain(|d| d.id == laptop());
    }
    s.fleet.tab = Tab::Map;
    macbook(s);
    s.apply(Update::Stream {
        topic: Topic::Flows,
        item: StreamItem::Flows(Box::new(Flows {
            at: 0,
            links: vec![LinkFlow {
                peer: Peer::Viewer,
                route: Some(Route::Lan),
                rtt_ms: Some(4),
                rates: vec![rate(FlowKind::Turns, 18_000, 2_600)],
            }],
        })),
    });
    s.fleet.map.clock = 1.3;
}

/// This Mac runs both the commander and the app. Its loopback traffic stays inside the card.
pub fn local(s: &mut State) {
    crate::machines::scenes::screen(s);
    if let Some(fleet) = s.store.fleet.as_mut() {
        fleet
            .machines
            .retain(|m| Some(&m.machine.id) == fleet.home.as_ref());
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
                rtt_ms: None,
                rates: vec![rate(FlowKind::Turns, 18_000, 2_600)],
            }],
        })),
    });
}

/// The Map with no traffic: it draws, then rests.
pub fn quiet(s: &mut State) {
    crate::boat::scenes::screen(s);
    s.fleet.tab = Tab::Map;
}

/// A machine joins and leaves during an offload. Studio sends a burst, the user
/// inspects its link, then traffic stops and the map rests.
pub fn motion(s: &mut State) {
    use crate::motion::{Feed, Step};
    map(s);
    let full = s.store.fleet.clone().unwrap();
    let mut smaller = full.clone();
    smaller.machines.retain(|m| m.machine.id.as_str() != "pi");
    crate::machines::scenes::with_fleet(s, smaller.clone());
    let fleet = |f| {
        Step::update(Update::Stream {
            topic: Topic::Fleet,
            item: StreamItem::Fleet(Box::new(f)),
        })
    };
    let sample = |flows| {
        Step::update(Update::Stream {
            topic: Topic::Flows,
            item: StreamItem::Flows(Box::new(flows)),
        })
    };
    let mut busy = flows();
    busy.at = 1000;
    busy.links[0].rates[1] = rate(FlowKind::Files, 24_000_000, 180_000);
    let mut quiet = busy.clone();
    quiet.at = 4600;
    for link in &mut quiet.links {
        link.rates.clear();
    }
    s.motion.play(Feed::new(vec![
        (0.35, fleet(full)),
        (1.0, sample(busy)),
        (
            1.4,
            Step::Act(|s| s.map_open_link(Some(super::Node::Machine("studio".into())))),
        ),
        // Read the rates, then close. The Runtime test also interrupts the fit.
        (2.7, Step::Act(|s| s.map_open_link(None))),
        (3.65, fleet(smaller)),
        (4.6, sample(quiet)),
    ]));
}
