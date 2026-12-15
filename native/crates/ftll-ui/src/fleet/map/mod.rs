//! The fleet map (V2): the Machines screen's Map tab. The commander at the centre, every machine
//! and paired app around it, one link each styled by its route, and the traffic on each link
//! drawn as it moves.
//!
//! - **Data**: the fleet snapshot for the nodes, and `fleet.flows` ([`ftll_protocol::flows`]) for
//!   each link's route, round trip and rates, followed only while the Map shows.
//! - **Motion**: particles travel each link, as many and as fast as its rate says. Their places
//!   are a pure function of the map's clock, so nothing is kept per particle. The clock runs only
//!   while something flows and the Map shows; at rest, and under Reduce Motion, nothing moves and
//!   a link's rate is a figure and a steady weight.

pub mod scenes;
#[cfg(test)]
mod tests;
pub mod view;

use std::collections::BTreeSet;

use ftll_protocol::MachineId;
use ftll_protocol::flows::{FlowKind, Flows, LinkFlow, Peer};
use ftll_protocol::link::Role;
use ftll_protocol::machine::{DeviceId, DeviceStatus, FleetMachine, MachineStatus};
use rune::Tx;

use crate::app::State;
use crate::i18n::Translate;

/// Particles drawn at most, across every link.
pub const MAX_PARTICLES: usize = 2000;
/// The map's zoom limits.
pub const ZOOM: (f32, f32) = (0.5, 2.5);

/// A place on the map.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Node {
    /// The commander, and `ftll up`'s own satellite when it runs in the same process.
    Commander,
    Machine(MachineId),
    App(DeviceId),
}

impl Node {
    /// The link to this node, as `fleet.flows` names it.
    pub fn peer(&self) -> Option<Peer> {
        match self {
            Node::Commander => None,
            Node::Machine(id) => Some(Peer::Machine(id.clone())),
            Node::App(id) => Some(Peer::App(id.clone())),
        }
    }

    /// A key for its elements: `commander`, `m-<machine>` or `a-<device>`.
    pub fn key(&self) -> String {
        match self {
            Node::Commander => "commander".into(),
            Node::Machine(id) => format!("m-{id}"),
            Node::App(id) => format!("a-{}", id.0),
        }
    }
}

/// What a node is, for how it is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Commander,
    Machine,
    Boat,
    App,
}

/// The map's view state.
#[derive(Debug, Clone)]
pub struct Map {
    pub zoom: f32,
    pub pan: [f32; 2],
    /// The pan when the current drag started.
    drag_from: Option<[f32; 2]>,
    pub selected: Option<Node>,
    /// A link opened for its lanes: the peer end.
    pub link: Option<Node>,
    /// Traffic kinds filtered out.
    pub hidden: BTreeSet<FlowKind>,
    /// Seconds on the map's clock: particles' places are a function of it.
    pub clock: f64,
    /// Whether `fleet.flows` is followed now.
    watching: bool,
}

impl Default for Map {
    fn default() -> Self {
        Map {
            zoom: 1.0,
            pan: [0.0, 0.0],
            drag_from: None,
            selected: None,
            link: None,
            hidden: BTreeSet::new(),
            clock: 0.0,
            watching: false,
        }
    }
}

/// A node with what the map draws for it.
#[derive(Debug, Clone)]
pub struct Placed {
    pub node: Node,
    pub kind: Kind,
    pub name: String,
    /// OS and arch, or what an app may do.
    pub detail: String,
    pub online: bool,
    /// Its centre, in the map's own space (before pan and zoom), from the map's centre.
    pub at: [f32; 2],
    pub machine: Option<FleetMachine>,
}

/// Every node, placed. The commander sits at the centre; machines and apps lie on an ellipse
/// around it in a stable order (machines, then Boat machines, then apps, each by name), so a node
/// that joins takes the next place and the others only shift along the ring.
pub fn placed(s: &State, half: [f32; 2]) -> Vec<Placed> {
    let Some(fleet) = s.store.fleet.as_ref() else {
        return Vec::new();
    };
    let home = fleet.home.as_ref();
    let mut ring: Vec<Placed> = Vec::new();
    let mut commander = Placed {
        node: Node::Commander,
        kind: Kind::Commander,
        name: fleet.commander.clone(),
        detail: s.tr("Commander").to_owned(),
        online: true,
        at: [0.0, 0.0],
        machine: None,
    };
    for m in &fleet.machines {
        if Some(&m.machine.id) == home {
            commander.name = m.machine.display_name().to_owned();
            commander.detail = format!(
                "{} · {} {}",
                s.tr("Commander"),
                crate::machines::view::os_name(&m.machine.os),
                m.machine.arch
            );
            commander.machine = Some(m.clone());
            continue;
        }
        let boat = crate::boat::rented_as(s, &m.machine.id).is_some();
        ring.push(Placed {
            node: Node::Machine(m.machine.id.clone()),
            kind: if boat { Kind::Boat } else { Kind::Machine },
            name: m.machine.display_name().to_owned(),
            detail: format!(
                "{} {}",
                crate::machines::view::os_name(&m.machine.os),
                m.machine.arch
            ),
            online: m.machine.status == MachineStatus::Online,
            at: [0.0, 0.0],
            machine: Some(m.clone()),
        });
    }
    for d in &fleet.devices {
        if d.role != Role::Client || d.status != DeviceStatus::Active {
            continue;
        }
        ring.push(Placed {
            node: Node::App(d.id.clone()),
            kind: Kind::App,
            name: d.name.clone(),
            detail: s.tr("App").to_owned(),
            online: d.links > 0,
            at: [0.0, 0.0],
            machine: None,
        });
    }
    let order = |k: Kind| match k {
        Kind::Machine => 0,
        Kind::Boat => 1,
        Kind::App => 2,
        Kind::Commander => 3,
    };
    ring.sort_by(|a, b| (order(a.kind), &a.name).cmp(&(order(b.kind), &b.name)));
    let n = ring.len().max(1) as f32;
    let (rx, ry) = (half[0] * 0.72, half[1] * 0.66);
    for (i, p) in ring.iter_mut().enumerate() {
        // From the top, clockwise; an even count leaves the top and bottom free for figures.
        let angle = -std::f32::consts::FRAC_PI_2 + (i as f32 + 0.5) / n * std::f32::consts::TAU;
        p.at = [rx * angle.cos(), ry * angle.sin()];
    }
    let mut all = vec![commander];
    all.extend(ring);
    all
}

/// The link to `node` in the last sample, if any.
pub fn link_of<'a>(flows: Option<&'a Flows>, node: &Node) -> Option<&'a LinkFlow> {
    flows?.link(&node.peer()?)
}

/// Bytes a second, as an instrument reads it: "820 B/s", "1.4 MB/s".
pub fn rate_words(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1e9 {
        format!("{:.1} GB/s", b / 1e9)
    } else if b >= 1e6 {
        format!("{:.1} MB/s", b / 1e6)
    } else if b >= 1e3 {
        format!("{:.0} kB/s", b / 1e3)
    } else {
        format!("{bytes} B/s")
    }
}

/// Whether the Map is on screen now.
pub fn shown(s: &State) -> bool {
    s.machines.open && crate::fleet::view::shown_tab(s) == crate::fleet::Tab::Map
}

/// Follows `fleet.flows` while the Map shows, and runs its clock while something visible flows.
pub fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let shown = shown(s);
    if shown != s.fleet.map.watching {
        s.fleet.map.watching = shown;
        if let Some(outbox) = &s.outbox {
            outbox.watch_flows(shown);
        }
    }
    let flowing = s
        .store
        .flows
        .as_ref()
        .is_some_and(|f| f.links.iter().any(|l| visible_rates(&s.fleet.map, l) > 0));
    if shown && flowing && !s.motion.reduced() {
        s.fleet.map.clock = now;
        tx.wake_at(now + 1.0 / 60.0);
        return true;
    }
    false
}

/// A link's bytes a second over the kinds not filtered out.
pub fn visible_rates(map: &Map, link: &LinkFlow) -> u64 {
    link.rates
        .iter()
        .filter(|r| !map.hidden.contains(&r.kind))
        .map(|r| r.bytes())
        .sum()
}

impl State {
    pub fn map_select(&mut self, node: Option<Node>) {
        self.fleet.map.selected = node;
        self.fleet.map.link = None;
    }

    pub fn map_open_link(&mut self, node: Option<Node>) {
        self.fleet.map.link = node;
    }

    pub fn map_toggle_kind(&mut self, kind: FlowKind) {
        if !self.fleet.map.hidden.remove(&kind) {
            self.fleet.map.hidden.insert(kind);
        }
    }

    pub fn map_zoom(&mut self, by: f32) {
        self.fleet.map.zoom = (self.fleet.map.zoom * by).clamp(ZOOM.0, ZOOM.1);
    }

    /// Back to the whole fleet, centred.
    pub fn map_fit(&mut self) {
        self.fleet.map.zoom = 1.0;
        self.fleet.map.pan = [0.0, 0.0];
    }

    pub fn map_drag(&mut self, drag: &rune::Drag) {
        use rune::Phase;
        match drag.phase {
            Phase::Down => self.fleet.map.drag_from = Some(self.fleet.map.pan),
            Phase::Move => {
                if let Some(from) = self.fleet.map.drag_from {
                    self.fleet.map.pan = [from[0] + drag.dx, from[1] + drag.dy];
                }
            }
            Phase::Up => {
                if drag.cancelled()
                    && let Some(from) = self.fleet.map.drag_from
                {
                    self.fleet.map.pan = from;
                }
                self.fleet.map.drag_from = None;
            }
        }
    }

    /// Moves the selection to the next node around the ring (`by` 1 or -1), from the commander.
    pub fn map_step(&mut self, nodes: &[Node], by: i32) {
        if nodes.is_empty() {
            return;
        }
        let at = self
            .fleet
            .map
            .selected
            .as_ref()
            .and_then(|n| nodes.iter().position(|x| x == n));
        let next = match at {
            None => 0,
            Some(i) => (i as i32 + by).rem_euclid(nodes.len() as i32) as usize,
        };
        self.map_select(Some(nodes[next].clone()));
    }
}
