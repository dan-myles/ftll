//! The fleet map (V2): the Machines screen's Map tab. The commander at the centre, every machine
//! and paired app around it, this app among them ("you are here"), one curved link each styled
//! by its route, and the traffic on each link drawn as it moves.
//!
//! - **Data**: the fleet snapshot for the nodes, and `fleet.flows` ([`ftll_protocol::flows`]) for
//!   each link's route, round trip and rates, followed while the Map or Machines list shows.
//! - **Motion**: a busier lane carries more dots, moving faster. Each dot leaves a
//!   short trail. Their places are a pure function of the map's clock, so nothing is kept per dot.
//!   A burst (a rate that jumps) sends one pulse along the link. The camera eases to a selection.
//!   The clock runs only while something flows, a pulse travels or the layout moves, and only
//!   while the Map shows; at rest nothing draws, and under Reduce Motion nothing moves and a
//!   link's rate is a figure and a steady weight.

mod motion;
pub mod scenes;
#[cfg(test)]
mod tests;
pub mod view;

use std::collections::{BTreeMap, BTreeSet};

use ftll_protocol::MachineId;
use ftll_protocol::flows::{FlowKind, Flows, LinkFlow, Peer};
use ftll_protocol::link::Role;
use ftll_protocol::machine::{DeviceId, DeviceStatus, FleetMachine, MachineStatus};
use rune::Tx;

use crate::app::State;
use crate::i18n::Translate;

/// Dots drawn at most, across every link.
pub const MAX_PARTICLES: usize = 2000;
/// Half a node card, which the layout keeps inside the stage.
pub const CARD_HALF: [f32; 2] = [96.0, 36.0];
/// The map's zoom limits.
pub const ZOOM: (f32, f32) = (0.5, 2.5);
/// How long the camera takes to reach a selection, and a pulse to cross its link, in seconds.
pub const EASE: f64 = 0.45;
pub const PULSE: f64 = 1.1;

/// A place on the map.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Node {
    /// The commander, and `ftll up`'s own satellite when it runs in the same process.
    Commander,
    Machine(MachineId),
    App(DeviceId),
    /// This app: "you are here".
    You,
    /// The place a next machine would take, in a fleet of one.
    Ghost,
}

impl Node {
    /// The link to this node, as `fleet.flows` names it.
    pub fn peer(&self) -> Option<Peer> {
        match self {
            Node::Commander | Node::Ghost => None,
            Node::Machine(id) => Some(Peer::Machine(id.clone())),
            Node::App(id) => Some(Peer::App(id.clone())),
            Node::You => Some(Peer::Viewer),
        }
    }

    /// A key for its elements: `commander`, `m-<machine>`, `a-<device>`, `you` or `ghost`.
    pub fn key(&self) -> String {
        match self {
            Node::Commander => "commander".into(),
            Node::Machine(id) => format!("m-{id}"),
            Node::App(id) => format!("a-{}", id.0),
            Node::You => "you".into(),
            Node::Ghost => "ghost".into(),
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
    You,
    Ghost,
}

/// Where the camera is going, and from where.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Glide {
    from: ([f32; 2], f32),
    to: ([f32; 2], f32),
    start: f64,
}

/// A burst travelling one link once.
#[derive(Debug, Clone, PartialEq)]
pub struct Pulse {
    pub node: Node,
    pub kind: FlowKind,
    /// Toward the peer, or back to the commander.
    pub out: bool,
    pub start: f64,
}

/// The map's view state.
#[derive(Debug, Clone)]
pub struct Map {
    pub zoom: f32,
    pub pan: [f32; 2],
    /// The pan when the current drag started.
    drag_from: Option<[f32; 2]>,
    glide: Option<Glide>,
    pub selected: Option<Node>,
    focused: Option<Node>,
    /// A link opened for its lanes: the peer end.
    pub link: Option<Node>,
    /// Traffic kinds filtered out.
    pub hidden: BTreeSet<FlowKind>,
    /// Seconds on the map's clock: dots' places are a function of it.
    pub clock: f64,
    /// The stage as last laid out, in window points: x, y, width, height.
    pub rect: [f32; 4],
    pub pulses: Vec<Pulse>,
    ring: motion::Ring,
    fit: motion::Fit,
    /// Distance and rate at the last sample, per lane and direction.
    last: BTreeMap<(Peer, FlowKind, bool), motion::Travel>,
    /// The sample last read, by its time.
    sample_at: Option<i64>,
    /// Whether `fleet.flows` is followed now.
    watching: bool,
    /// Whether there was a traffic canvas on the preceding frame.
    traffic: bool,
    /// The clock the traffic canvas paints at: set each frame without rebuilding the view.
    pub(crate) ticker: Ticker,
}

/// A clock a live canvas reads at paint time: setting it repaints that canvas alone.
#[derive(Debug, Clone, Default)]
pub(crate) struct Ticker {
    rev: rune::LiveRev,
    secs: std::sync::Arc<std::sync::atomic::AtomicU64>,
}

impl Ticker {
    fn set(&self, secs: f64) {
        self.secs
            .store(secs.to_bits(), std::sync::atomic::Ordering::Release);
        self.rev.bump();
    }

    pub(crate) fn get(&self) -> f64 {
        f64::from_bits(self.secs.load(std::sync::atomic::Ordering::Acquire))
    }

    pub(crate) fn rev(&self) -> &rune::LiveRev {
        &self.rev
    }
}

impl Default for Map {
    fn default() -> Self {
        Map {
            zoom: 1.0,
            pan: [0.0, 0.0],
            drag_from: None,
            glide: None,
            selected: None,
            focused: None,
            link: None,
            hidden: BTreeSet::new(),
            clock: 0.0,
            rect: [0.; 4],
            pulses: Vec::new(),
            ring: motion::Ring::default(),
            fit: motion::Fit::default(),
            last: BTreeMap::new(),
            sample_at: None,
            watching: false,
            traffic: false,
            ticker: Ticker::default(),
        }
    }
}

impl Map {
    pub(super) fn fleet_changed(&mut self) {
        self.ring.dirty = true;
    }

    /// The camera now: where a glide has reached, eased out.
    pub fn view(&self) -> ([f32; 2], f32) {
        let Some(g) = self.glide else {
            return (self.pan, self.zoom);
        };
        // A glide not yet timed starts where it is.
        let t = if g.start.is_nan() {
            0.0
        } else {
            ((self.clock - g.start) / EASE).clamp(0.0, 1.0) as f32
        };
        let e = 1.0 - (1.0 - t).powi(3);
        let mix = |a: f32, b: f32| a + (b - a) * e;
        (
            [mix(g.from.0[0], g.to.0[0]), mix(g.from.0[1], g.to.0[1])],
            mix(g.from.1, g.to.1),
        )
    }

    fn gliding(&self) -> bool {
        self.glide
            .is_some_and(|g| g.start.is_nan() || self.clock - g.start < EASE)
    }
}

/// A node with what the map draws for it.
#[derive(Debug, Clone)]
pub struct Placed {
    pub node: Node,
    pub kind: Kind,
    pub name: String,
    /// What it is: "Your commander · runs threads", "Linux x86_64", "App".
    pub detail: String,
    pub online: bool,
    /// Its centre, in the map's own space (before pan and zoom), from the map's centre.
    pub at: [f32; 2],
    pub machine: Option<FleetMachine>,
    /// Whether this is this app: "you are here".
    pub you: bool,
}

/// This app's name on the map: this device's name in the fleet ("MacBook"), or "This app" when it
/// runs on the commander's own machine.
pub fn you_name(s: &State) -> String {
    s.store
        .fleet
        .as_ref()
        .and_then(|f| f.devices.iter().find(|d| Some(&d.id) == f.you.as_ref()))
        .map_or_else(|| s.tr("This app").to_owned(), |d| d.name.clone())
}

/// The commander, then the ring in stable order by kind and name. A lone Construct
/// offers a shortcut to pair its first satellite.
fn nodes(s: &State) -> Vec<Placed> {
    let Some(fleet) = s.store.fleet.as_ref() else {
        return Vec::new();
    };
    let home = fleet.home.as_ref();
    let flows = s.store.flows.as_ref();
    let viewer = fleet.you.as_ref();
    // The same connector drives the Machines headline. An app on the commander shares its node.
    let client = crate::machines::remote_commander(s).is_some();
    let mut ring: Vec<Placed> = Vec::new();
    let mut commander = Placed {
        node: Node::Commander,
        kind: Kind::Commander,
        name: fleet.commander.clone(),
        detail: s.tr("Your construct").to_owned(),
        online: true,
        at: [0.0, 0.0],
        machine: None,
        you: !client,
    };
    let mut machines = 0;
    for m in &fleet.machines {
        if Some(&m.machine.id) == home {
            commander.name = m.machine.display_name().to_owned();
            let threads = m.host.as_ref().is_none_or(|h| h.roles.threads);
            commander.detail = if threads {
                s.tr("Runs your construct and threads").to_owned()
            } else {
                s.tr("Your construct").to_owned()
            };
            commander.machine = Some(m.clone());
            continue;
        }
        machines += 1;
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
            you: false,
        });
    }
    for d in &fleet.devices {
        if d.role != Role::Client || d.status != DeviceStatus::Active || viewer == Some(&d.id) {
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
            you: false,
        });
    }
    if client && flows.and_then(|f| f.link(&Peer::Viewer)).is_some() {
        ring.push(Placed {
            node: Node::You,
            kind: Kind::You,
            name: you_name(s),
            detail: s.tr("You are here").to_owned(),
            online: true,
            at: [0.0, 0.0],
            machine: None,
            you: true,
        });
    }
    if machines == 0 && fleet.admin {
        ring.push(Placed {
            node: Node::Ghost,
            kind: Kind::Ghost,
            name: s.tr("Pair a machine").to_owned(),
            detail: String::new(),
            online: false,
            at: [0.0, 0.0],
            machine: None,
            you: false,
        });
    }
    let order = |k: Kind| match k {
        Kind::Machine => 0,
        Kind::Boat => 1,
        Kind::App => 2,
        Kind::You => 3,
        Kind::Ghost => 4,
        Kind::Commander => 5,
    };
    ring.sort_by(|a, b| (order(a.kind), &a.name).cmp(&(order(b.kind), &b.name)));
    ring.insert(0, commander);
    ring
}

/// The same positions drive the nodes, curves, link readouts and particles.
pub fn placed(s: &State, half: [f32; 2]) -> Vec<Placed> {
    let mut all = nodes(s);
    let Some((commander, ring)) = all.split_first_mut() else {
        return all;
    };
    let n = ring.len();
    // As wide as the stage allows with each card inside it, so links run long enough to read.
    let (rx, ry) = (
        (half[0] - CARD_HALF[0] - 40.0).max(half[0] * 0.45),
        (half[1] - CARD_HALF[1] - 109.).max(half[1] * 0.32),
    );
    // The floating bar takes the stage's foot: the ring sits a little above the middle.
    let lift = 58.0;
    for (i, p) in ring.iter_mut().enumerate() {
        // From the right, clockwise, so two nodes sit either side of the commander.
        let [x, y] = s.fleet.map.ring.at(&p.node, i, n);
        p.at = [rx * x, ry * y - lift];
    }
    commander.at = [0.0, -lift];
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
    s.machines.open
        && !crate::machines::view::first_worker(s)
        && crate::fleet::view::shown_tab(s) == crate::fleet::Tab::Map
}

/// A link's bytes a second over the kinds not filtered out.
pub fn visible_rates(map: &Map, link: &LinkFlow) -> u64 {
    link.rates
        .iter()
        .filter(|r| !map.hidden.contains(&r.kind))
        .map(|r| r.bytes())
        .sum()
}

fn node_of(peer: &Peer) -> Node {
    match peer {
        Peer::Machine(id) => Node::Machine(id.clone()),
        Peer::App(id) => Node::App(id.clone()),
        Peer::Viewer => Node::You,
    }
}

/// Follows `fleet.flows` for the map, machine lists and move sheet. Only the map samples bursts and runs the
/// clock while dots flow, a pulse travels or the camera glides.
pub fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let shown = tx.window_visible() && shown(s);
    let watching = shown
        || (tx.window_visible()
            && ((s.sidebar.settings && s.settings.shows_machines())
                || s.machines.mover.is_some()
                || (s.machines.open
                    && !crate::machines::view::first_worker(s)
                    && crate::fleet::view::shown_tab(s) == crate::fleet::Tab::Machines)));
    if watching != s.fleet.map.watching {
        s.fleet.map.watching = watching;
        if let Some(outbox) = &s.outbox {
            outbox.watch_flows(watching);
        }
    }
    let reduced = s.motion.reduced();
    let map = &mut s.fleet.map;
    let side = map.selected.is_some() || map.link.is_some();
    let fitting = map.fit.step(side, now, reduced || !shown);
    if !shown || reduced || s.store.flows.is_none() {
        map.pulses.clear();
        map.last.clear();
        map.sample_at = None;
        if !watching {
            s.store.flows = None;
        }
        if !shown || reduced {
            map.glide = None;
            map.traffic = false;
            map.ring = motion::Ring::default();
            return shown && fitting;
        }
    }
    let client = crate::machines::remote_commander(s).is_some();
    let viewer = client
        && s.store
            .flows
            .as_ref()
            .is_some_and(|f| f.link(&Peer::Viewer).is_some());
    if s.fleet.map.ring.dirty || viewer != s.fleet.map.ring.viewer || s.fleet.map.ring.order.is_empty() {
        let placed = nodes(s);
        let map = &mut s.fleet.map;
        map.ring.viewer = viewer;
        map.ring.arrange(placed, now);
        map.pulses
            .retain(|p| p.node.peer().is_some_and(|peer| map.ring.online.contains(&peer)));
    }
    // A new sample: a kind whose rate at least triples sends a pulse.
    if let Some(flows) = s.store.flows.as_ref()
        && s.fleet.map.sample_at != Some(flows.at)
    {
        s.fleet.map.sample_at = Some(flows.at);
        let mut last = BTreeMap::new();
        for link in &flows.links {
            if !s.fleet.map.ring.online.contains(&link.peer) {
                continue;
            }
            for r in &link.rates {
                for (bytes, out) in [(r.out_bytes, true), (r.in_bytes, false)] {
                    let key = (link.peer.clone(), r.kind, out);
                    let previous = s.fleet.map.last.get(&key);
                    let before = previous.map_or(0, |lane| lane.bytes);
                    last.insert(key, motion::Travel::sample(previous, bytes, now));
                    if bytes >= 4_096 && bytes >= before.saturating_mul(3) && before > 0 {
                        s.fleet.map.pulses.push(Pulse {
                            node: node_of(&link.peer),
                            kind: r.kind,
                            out,
                            start: now,
                        });
                    }
                }
            }
        }
        s.fleet.map.last = last;
    }
    let map = &mut s.fleet.map;
    let flowing = s.store.flows.as_ref().is_some_and(|f| {
        f.links
            .iter()
            .any(|l| visible_rates(map, l) > 0 && map.ring.online.contains(&l.peer))
    });
    map.pulses
        .retain(|p| now - p.start < PULSE && !map.hidden.contains(&p.kind));
    if let Some(g) = map.glide.as_mut()
        && g.start.is_nan()
    {
        g.start = now;
    }
    let gliding = map.gliding();
    let settled = !gliding && map.glide.take().is_some();
    let arranging = map.ring.step(now);
    let traffic = flowing || !map.pulses.is_empty();
    let stopped = map.traffic && !traffic;
    map.traffic = traffic;
    if stopped {
        // Let the last dots fade away together. Ordinary samples and changes
        // of speed never animate the layout.
        tx.animated();
    }
    let moving = traffic || gliding || arranging || fitting;
    if moving {
        map.clock = now;
        // Dots and pulses repaint their canvas alone; only the camera and ring move the layout.
        map.ticker.set(now);
        tx.wake_at(now + 1.0 / 60.0);
    }
    // Paint the exact destination once, even if dots keep travelling.
    // Drop the last pulse from the live canvas when the link has gone quiet.
    gliding || settled || arranging || fitting || stopped
}

impl State {
    /// Fit the whole fleet beside either inspector. Close returns to the full stage.
    pub fn map_select(&mut self, node: Option<Node>) {
        if node == Some(Node::Ghost) {
            self.pair_machine();
            return;
        }
        self.fleet.map.link = None;
        self.fleet.map.selected = node;
        self.map_fit();
    }

    pub fn map_open_link(&mut self, node: Option<Node>) {
        self.fleet.map.selected = None;
        self.fleet.map.link = node;
        self.map_fit();
    }

    pub fn map_toggle_kind(&mut self, kind: FlowKind) {
        if !self.fleet.map.hidden.remove(&kind) {
            self.fleet.map.hidden.insert(kind);
        }
    }

    /// Zooms by `by` about `at`, a point in the stage from its centre (the centre by default).
    pub fn map_zoom_at(&mut self, by: f32, at: [f32; 2]) {
        let (pan, zoom) = self.fleet.map.view();
        let next = (zoom * by).clamp(ZOOM.0, ZOOM.1);
        let k = next / zoom;
        let map = &mut self.fleet.map;
        map.glide = None;
        map.zoom = next;
        map.pan = [at[0] - (at[0] - pan[0]) * k, at[1] - (at[1] - pan[1]) * k];
    }

    pub fn map_zoom(&mut self, by: f32) {
        self.map_zoom_at(by, [0.0, 0.0]);
    }

    /// Back to the whole fleet, centred.
    pub fn map_fit(&mut self) {
        self.map_glide(([0.0, 0.0], 1.0));
    }

    fn map_glide(&mut self, to: ([f32; 2], f32)) {
        let from = self.fleet.map.view();
        let reduced = self.motion.reduced();
        let map = &mut self.fleet.map;
        if reduced || from == to {
            map.glide = None;
            map.pan = to.0;
            map.zoom = to.1;
            return;
        }
        // Timed from the next poll, whose clock is now.
        map.glide = Some(Glide {
            from,
            to,
            start: f64::NAN,
        });
        map.pan = to.0;
        map.zoom = to.1;
    }

    pub fn map_drag(&mut self, drag: &rune::Drag) {
        use rune::Phase;
        match drag.phase {
            Phase::Down => {
                let (pan, zoom) = self.fleet.map.view();
                let map = &mut self.fleet.map;
                map.glide = None;
                map.pan = pan;
                map.zoom = zoom;
                map.drag_from = Some(pan);
            }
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

    /// A trackpad's two fingers pan; a mouse wheel's notches zoom about the pointer.
    pub fn map_wheel(&mut self, ev: &rune::WheelEvent) -> bool {
        let map = &self.fleet.map;
        let at = [
            ev.x - map.rect[0] - view::stage_width(map.rect[2], map.fit.fraction) / 2.0,
            ev.y - map.rect[1] - map.rect[3] / 2.0,
        ];
        if ev.precise && !ev.mods.cmd && !ev.mods.ctrl {
            let (pan, zoom) = self.fleet.map.view();
            let map = &mut self.fleet.map;
            map.glide = None;
            map.zoom = zoom;
            map.pan = [pan[0] - ev.dx, pan[1] - ev.dy];
        } else {
            self.map_zoom_at((-ev.dy * 0.0025).exp(), at);
        }
        true
    }

    /// A pinch zooms about where the fingers are.
    pub fn map_magnify(&mut self, ev: &rune::MagnifyEvent) -> bool {
        let map = &self.fleet.map;
        let at = [
            ev.x - map.rect[0] - view::stage_width(map.rect[2], map.fit.fraction) / 2.0,
            ev.y - map.rect[1] - map.rect[3] / 2.0,
        ];
        self.map_zoom_at(1.0 + ev.delta, at);
        true
    }

    /// Arrows move focus around the ring. Return presses the focused card.
    pub fn map_step(&self, nodes: &[Node], by: i32, tx: &mut Tx) {
        let nodes: Vec<&Node> = nodes.iter().filter(|n| **n != Node::Ghost).collect();
        if nodes.is_empty() {
            return;
        }
        let at = self
            .fleet
            .map
            .focused
            .as_ref()
            .and_then(|n| nodes.iter().position(|x| *x == n));
        let next = match at {
            None => 0,
            Some(i) => (i as i32 + by).rem_euclid(nodes.len() as i32) as usize,
        };
        tx.focus(format!("map-node-{}", nodes[next].key()), true);
    }
}
