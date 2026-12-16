//! The Machines map. Link geometry, live traffic and keyboard focus all use
//! the same endpoints. The camera moves independently of the inspector.

use ftll_protocol::flows::{FlowKind, LinkFlow};
use ftll_protocol::machine::Route;
use rune::{El, Key, KeyEvent, LineCap, Shape, Tx, canvas, canvas_with_live, col, el, row};

use super::motion::Travel;
use super::{Kind, MAX_PARTICLES, Node, PULSE, Placed, Pulse, link_of, placed, rate_words, visible_rates};
use crate::app::State;
use crate::connection::route_chip;
use crate::i18n::Translate;
use crate::theme::parts::Tone;
use crate::theme::{self, Theme, dither, glass, parts, space, text, tint};
use ftll_design::theme::{
    brand,
    connection::{FittedArm, MapArm},
};

/// The side card's width.
const SIDE: f32 = 340.0;

/// Width left for the ring, including during an interrupted open or close.
pub(super) fn stage_width(w: f32, fraction: f32) -> f32 {
    (w - fraction * (SIDE + 2.0 * space::X4)).max(1.0)
}
/// How far the dither field reaches past the stage, so panning reveals no edge.
const FIELD_MARGIN: f32 = 80.0;
/// The length of a dot's trail in points.
const TRAIL: f32 = 14.0;
/// Points each curve is drawn through.
const STEPS: usize = 32;

/// A traffic kind's colour.
pub fn kind_ink(th: &Theme, kind: FlowKind) -> rune::Color {
    let i = FlowKind::ALL.iter().position(|k| *k == kind).unwrap_or(0);
    th.flow[i]
}

/// How a route draws.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stroke {
    Solid,
    Dashed,
    Dotted,
}

pub fn stroke_of(route: Option<Route>) -> Stroke {
    match route {
        Some(Route::RelayedCommander) | Some(Route::Relayed) => Stroke::Dashed,
        Some(Route::RelayedN0) | None => Stroke::Dotted,
        _ => Stroke::Solid,
    }
}

/// A link's curve: points from the commander to the peer, and their running lengths.
struct Curve {
    points: Vec<[f32; 2]>,
    lengths: Vec<f32>,
}

impl Curve {
    /// Start and finish on the artwork's perimeter. The stroke, lanes and
    /// pulses all use this segment, including while a resize moves a node.
    fn between(a: [f32; 2], b: [f32; 2], hub: f32, peer: f32, relay: bool) -> Option<FittedArm> {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = dx.hypot(dy);
        if len <= hub + peer {
            return None;
        }
        let (x, y) = (dx / len, dy / len);
        Some(MapArm::toward([dx, dy], relay).fit(
            [a[0] + x * hub, a[1] + y * hub],
            [b[0] - x * peer, b[1] - y * peer],
        ))
    }

    /// The live traffic follows the same bend as the sampled arm.
    fn new(arm: &FittedArm) -> Curve {
        let mut points: Vec<[f32; 2]> = Vec::with_capacity(STEPS + 1);
        let mut lengths = Vec::with_capacity(STEPS + 1);
        let mut total = 0.0;
        for i in 0..=STEPS {
            let t = i as f32 / STEPS as f32;
            let p = arm.point(t);
            if let Some(q) = points.last() {
                total += ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt();
            }
            points.push(p);
            lengths.push(total);
        }
        Curve { points, lengths }
    }

    fn len(&self) -> f32 {
        *self.lengths.last().unwrap_or(&0.0)
    }

    /// The point `d` along the curve, and the normal there.
    fn at(&self, d: f32) -> ([f32; 2], [f32; 2]) {
        let d = d.clamp(0.0, self.len());
        let i = self
            .lengths
            .partition_point(|l| *l < d)
            .clamp(1, self.points.len() - 1);
        let (l0, l1) = (self.lengths[i - 1], self.lengths[i]);
        let f = if l1 > l0 { (d - l0) / (l1 - l0) } else { 0.0 };
        let (p, q) = (self.points[i - 1], self.points[i]);
        let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
        let n = (dx * dx + dy * dy).sqrt().max(0.001);
        ([p[0] + dx * f, p[1] + dy * f], [-dy / n, dx / n])
    }

    /// Draws the curve in `stroke`: solid, dashed or dotted along its length.
    fn stroke(&self, mut shape: Shape, stroke: Stroke, width: f32, ink: rune::Color) -> Shape {
        if stroke == Stroke::Solid {
            return shape.stroke(self.points.clone(), width, ink);
        }
        let (on, off) = match stroke {
            Stroke::Dashed => (4.0, 4.0),
            _ => (1.6, 4.0),
        };
        let mut d = 0.0;
        while d < self.len() {
            let e = (d + on).min(self.len());
            let (a, _) = self.at(d);
            let (b, _) = self.at(e);
            shape = shape.line(a, b, width.max(1.4), LineCap::Round, ink);
            d += on + off;
        }
        shape
    }
}

#[test]
fn links_keep_the_construct_clear_in_every_quadrant() {
    let centre = [535., 340.];
    for peer in [[260., 170.], [786., 168.], [230., 535.], [830., 511.]] {
        let arm = Curve::between(centre, peer, 97., 26., peer[0] == 786.).unwrap();
        let curve = Curve::new(&arm);
        let dist = |[x, y]: [f32; 2]| (x - centre[0]).hypot(y - centre[1]);
        assert!((dist(curve.points[0]) - 97.).abs() < 0.01);
        assert!(curve.points.into_iter().all(|p| dist(p) >= 96.99));
    }
    assert!(Curve::between(centre, centre, 97., 26., false).is_none());
}

/// A round dot.
fn dot(shape: Shape, p: [f32; 2], r: f32, ink: rune::Color) -> Shape {
    shape.rounded_rect([p[0] - r, p[1] - r, r * 2.0, r * 2.0], r, ink)
}

/// The Map tab: the stage, filling the rest of the screen.
pub fn view(s: &State, th: &Theme) -> El {
    let rect = s.fleet.map.rect;
    let (w, h) = if rect[2] > 0. {
        (rect[2].max(320.0), rect[3].max(320.0))
    } else {
        (960., 560.)
    };
    let (pan, zoom) = s.fleet.map.view();
    // Narrow the cards with the ring. Keep text, icons and hit heights at
    // their normal sizes, even beside the inspector in a small window.
    let room = stage_width(w, s.fleet.map.fit.fraction);
    let across = 840.;
    let width = (room / across).clamp(0.1, 1.0);
    let nodes = placed(s, [room / (2.0 * width), h / 2.0]);
    let flows = s.store.flows.as_ref();
    let reduced = s.motion.reduced();
    let place = |p: &Placed| {
        [
            room / 2.0 + pan[0] + p.at[0] * zoom * width,
            h / 2.0 + pan[1] + p.at[1] * zoom,
        ]
    };
    let centre = nodes.first().map(place).unwrap_or([w / 2.0, h / 2.0]);
    let solo = nodes
        .iter()
        .all(|p| matches!(p.kind, Kind::Commander | Kind::Ghost));
    let hub = width
        * if solo {
            (h - 380.).clamp(96., 340.)
        } else {
            194.0_f32.min(h * 0.32)
        };

    let mut lines = Shape::new();
    let mut strands = Vec::new();
    let mut lanes: Vec<(Curve, Vec<Direction>, Vec<Pulse>)> = Vec::new();
    let mut chips: Vec<El> = Vec::new();
    for p in nodes.iter().skip(1) {
        let to = place(p);
        if p.kind == Kind::Ghost {
            continue;
        }
        let link = link_of(flows, &p.node);
        let route = link
            .and_then(|l| l.route)
            .or_else(|| p.machine.as_ref().and_then(|m| m.machine.route));
        let rate = link.map_or(0, |l| visible_rates(&s.fleet.map, l));
        let weight = if rate > 0 {
            1.1 + ((rate as f32).log10() - 2.5).clamp(0.0, 4.0) * 0.3
        } else {
            1.0
        };
        let stroke = if p.online {
            stroke_of(route)
        } else {
            Stroke::Dotted
        };
        let Some(arm) = Curve::between(centre, to, hub / 2., 26., stroke == Stroke::Dashed) else {
            continue;
        };
        let curve = Curve::new(&arm);
        if stroke == Stroke::Dotted {
            let ink = brand::palette(th).muted_foreground.alpha(if rate > 0 {
                tint::MAP_ACTIVE
            } else {
                tint::MAP_IDLE
            });
            lines = curve.stroke(lines, stroke, weight, ink);
        } else if rect[2] > 0. {
            // Wait for the first measured stage before placing a texture.
            // The placeholder extent is only for the initial layout pass.
            let strand = arm.draw(
                &s.motion.routes.map,
                rate > 0 && !reduced,
                s.motion.waker.as_ref(),
            );
            strands.push(strand.key(format!("map-route-{}", p.node.key())));
        }
        if let Some(l) = link.filter(|_| p.online) {
            // A label hangs below the upper peer. Leave room for it.
            let fraction = 0.5 - 0.18 * ((centre[1] - to[1]) / 120.).clamp(0., 1.);
            let (mid, _) = curve.at(curve.len() * fraction);
            chips.extend(chip(s, th, p, l, route, mid, to));
            let pulses: Vec<Pulse> = s
                .fleet
                .map
                .pulses
                .iter()
                .filter(|q| q.node == p.node && !s.fleet.map.hidden.contains(&q.kind))
                .cloned()
                .collect();
            if !reduced && (rate > 0 || !pulses.is_empty()) {
                let mut directions = Vec::new();
                for rate in &l.rates {
                    if s.fleet.map.hidden.contains(&rate.kind) {
                        continue;
                    }
                    for (out, bytes) in [(true, rate.out_bytes), (false, rate.in_bytes)] {
                        if bytes > 0 {
                            let key = (l.peer.clone(), rate.kind, out);
                            let travel = s
                                .fleet
                                .map
                                .last
                                .get(&key)
                                .copied()
                                .unwrap_or_else(|| Travel::sample(None, bytes, s.fleet.map.clock));
                            directions.push(Direction {
                                kind: rate.kind,
                                out,
                                travel,
                            });
                        }
                    }
                }
                lanes.push((curve, directions, pulses));
            }
        }
    }
    let mut order = Vec::new();
    let mut cards = Vec::new();
    for p in &nodes {
        if p.kind == Kind::Ghost {
            let label = localized!(th, "No other machines yet", "Aún no hay otros equipos");
            cards.push(
                row()
                    .absolute(0., h - 132.)
                    .w(room)
                    .center()
                    .gap(15.)
                    .children((room > 420.).then(|| {
                        row()
                            .fill(th.base)
                            .child(text::line(th, label, brand::geist(15., 400., 23.)).color(th.ink2))
                    }))
                    .child(
                        theme::button(th, "map-node-ghost", th.tr("Pair a machine"), Tone::Secondary)
                            .on_press(State::pair_machine),
                    ),
            );
        } else if let Some(card) = card(s, th, p, place(p), hub, solo) {
            order.push(p.node.clone());
            cards.push(card);
        }
    }
    let drift = |v: f32| (v * 0.25).clamp(-FIELD_MARGIN, FIELD_MARGIN);
    let field = brand::fleet_field()
        .trace_name(dither::TRACE_MAP)
        .opacity(tint::MAP_FIELD)
        .absolute(-FIELD_MARGIN + drift(pan[0]), -FIELD_MARGIN + drift(pan[1]))
        .size(w + 2.0 * FIELD_MARGIN, h + 2.0 * FIELD_MARGIN);
    let side = s.fleet.map.selected.is_some() || s.fleet.map.link.is_some();
    el().key(dither::MAP_STAGE)
        .role("application")
        .label(th.tr("Fleet map"))
        .focusable(true)
        .grow(1.0)
        .w_full()
        .h(0.0)
        .clip_rounded(0.0)
        .border_sides(glass::TOP, th.line)
        .on_layout(|s: &mut State, r: [f32; 4]| {
            if s.fleet.map.rect != r {
                s.fleet.map.rect = r;
            }
        })
        .on_drag(|s: &mut State, d: &mut rune::Drag, _: &mut Tx| s.map_drag(d))
        .on_double_press(State::map_fit)
        .on_wheel(|s: &mut State, ev, _: &mut Tx| s.map_wheel(&ev))
        .on_magnify(|s: &mut State, ev, _: &mut Tx| s.map_magnify(&ev))
        .on_key(move |s: &mut State, k: &KeyEvent, tx: &mut Tx| keys(s, k, &order, tx))
        .child(field)
        // Exiting children paint last among their siblings. Keep the dots inside
        // the links layer so their fade never crosses a card or its lettering.
        .child(
            canvas(lines)
                .key("map-links")
                .absolute(0.0, 0.0)
                .size(w, h)
                .children(strands)
                .children(
                    (!lanes.is_empty())
                        .then(|| theme::motion::appear(traffic(s, th, lanes).absolute(0.0, 0.0).size(w, h))),
                ),
        )
        .children(chips)
        .children(cards)
        .child(bar(s, th, room, h))
        .children(side.then(|| theme::motion::appear(side_card(s, th, w, h))))
}

fn keys(s: &mut State, k: &KeyEvent, order: &[Node], tx: &mut Tx) -> bool {
    match &k.key {
        Key::Right | Key::Down => s.map_step(order, 1, tx),
        Key::Left | Key::Up => s.map_step(order, -1, tx),
        Key::Escape => s.map_select(None),
        Key::Text(t) if t == "+" || t == "=" => s.map_zoom(1.25),
        Key::Text(t) if t == "-" => s.map_zoom(1.0 / 1.25),
        Key::Text(t) if t == "0" => s.map_fit(),
        _ => return false,
    }
    true
}

struct Direction {
    kind: FlowKind,
    out: bool,
    travel: Travel,
}

/// The traffic canvas: built with the view, painted at the map's ticker, so dots move without
/// rebuilding the screen.
fn traffic(s: &State, th: &Theme, lanes: Vec<(Curve, Vec<Direction>, Vec<Pulse>)>) -> El {
    let ticker = s.fleet.map.ticker.clone();
    let inks = th.flow;
    let rev = ticker.rev().clone();
    // Divide the cap across active directions. A busy first link must never starve the last.
    let directions = lanes
        .iter()
        .map(|(_, directions, _)| directions.len())
        .sum::<usize>();
    canvas_with_live(&rev, move |_, _, mut shape| {
        let clock = ticker.get();
        let mut budget = (MAX_PARTICLES, directions);
        for (curve, link, pulses) in &lanes {
            shape = flow(&inks, clock, shape, curve, link, &mut budget);
            shape = pulse(&inks, clock, shape, curve, pulses);
        }
        shape
    })
    .key("map-traffic")
}

/// A traffic kind's colour, from the theme's flow inks.
fn ink_of(inks: &[rune::Color; 6], kind: FlowKind) -> rune::Color {
    inks[FlowKind::ALL.iter().position(|k| *k == kind).unwrap_or(0)]
}

/// Extra dots fill the gaps at halves, quarters and eighths. A change in density
/// preserves every dot the two samples share, even when a filter hides another lane.
fn flow(
    inks: &[rune::Color; 6],
    clock: f64,
    mut shape: Shape,
    curve: &Curve,
    directions: &[Direction],
    budget: &mut (usize, usize),
) -> Shape {
    let len = curve.len().max(1.0);
    for &Direction { kind, out, travel } in directions {
        let ink = ink_of(inks, kind);
        let n = travel.count.min(budget.0.div_ceil(budget.1));
        budget.0 -= n;
        budget.1 -= 1;
        if n == 0 {
            return shape;
        }
        let side = if out { 5.0 } else { -5.0 };
        let lane = FlowKind::ALL.iter().position(|k| *k == kind).unwrap_or(0);
        let phase = travel.distance(clock).fract() as f32 + lane as f32 / FlowKind::ALL.len() as f32;
        for i in 0..n {
            let offset = (i as u32).reverse_bits() as f32 / (1u64 << 32) as f32;
            let d = (phase + offset).fract() * len;
            let along = |back: f32| {
                // A trail ends at its source, even when its head has just wrapped.
                let d = (d - back).max(0.0);
                let d = if out { d } else { len - d };
                let (p, nrm) = curve.at(d);
                [p[0] + nrm[0] * side, p[1] + nrm[1] * side]
            };
            // One stroke for the trail, one dot for the head: two instances a dot.
            let head = along(0.0);
            shape = shape.line(
                along(TRAIL),
                head,
                2.0,
                LineCap::Round,
                ink.alpha(tint::MAP_TRAIL),
            );
            shape = dot(shape, head, 2.2, ink);
        }
    }
    shape
}

/// Bursts on this link: a ring travelling it once.
fn pulse(inks: &[rune::Color; 6], clock: f64, mut shape: Shape, curve: &Curve, pulses: &[Pulse]) -> Shape {
    for p in pulses {
        let t = ((clock - p.start) / PULSE) as f32;
        if !(0.0..1.0).contains(&t) {
            continue;
        }
        let d = if p.out { t } else { 1.0 - t } * curve.len();
        let (c, _) = curve.at(d);
        let fade = 1.0 - t;
        let ink = ink_of(inks, p.kind);
        let ring: Vec<[f32; 2]> = (0..=24)
            .map(|i| {
                let a = i as f32 / 24.0 * std::f32::consts::TAU;
                [c[0] + a.cos() * 7.0, c[1] + a.sin() * 7.0]
            })
            .collect();
        shape = shape.stroke(ring, 1.2, ink.alpha(tint::MAP_ACTIVE * fade));
        shape = dot(shape, c, 3.0, ink.alpha(fade));
    }
    shape
}

/// A quiet link uses the mark from the legend. Its round trip is already on
/// the node. Hovering or pressing it still opens the full route or lanes.
fn chip(
    s: &State,
    th: &Theme,
    p: &Placed,
    link: &LinkFlow,
    route: Option<Route>,
    mut mid: [f32; 2],
    peer: [f32; 2],
) -> Option<El> {
    let rate = visible_rates(&s.fleet.map, link);
    let words = route_words(th, route, link.rtt_ms, ", ");
    let open = s.fleet.map.link.as_ref() == Some(&p.node);
    let (w, mark) = if rate > 0 {
        let figure = rate_words(rate);
        let w = rune::text::measure(&figure, &[], th.text(text::READING), None).0 + 2.0 * space::X1;
        (w, text::figure(th, figure).color(th.ink))
    } else {
        let palette = brand::palette(th);
        let ink = match stroke_of(route) {
            Stroke::Solid => palette.live,
            Stroke::Dashed => palette.chart_3,
            Stroke::Dotted => palette.muted_foreground,
        };
        (24., canvas(dot(Shape::new(), [4., 4.], 3., ink)).size(8., 8.))
    };
    let h = 20.0;
    // The inspector shortens horizontal routes. Leave room for the
    // largest device (the 76.56 pt viewer) before centring the readout.
    let dx = mid[0] - peer[0];
    if (mid[1] - peer[1]).abs() < 39. + h / 2. && dx != 0. {
        mid[0] = peer[0] + dx.signum() * dx.abs().max(39. + w / 2.);
    }
    let rect = s.fleet.map.rect;
    if !fits(mid, [w, h], [rect[2], rect[3]]) {
        return None;
    }
    let node = p.node.clone();
    let e = row()
        .key(format!("map-link-{}", p.node.key()))
        .role("button")
        .label(format!("{}: {words}", p.name))
        .help(words)
        .focusable(true)
        .hit()
        .absolute(mid[0] - w / 2.0, mid[1] - h / 2.0)
        .size(w, h)
        .center()
        .child(mark)
        .on_press(move |s: &mut State| s.map_open_link(Some(node.clone())));
    let e = if rate > 0 || open {
        e.fill(th.base)
            .border(1.0, if open { th.line_strong } else { th.line })
    } else {
        e
    };
    Some(theme::motion::between(theme::motion::hover(e, th.hover)))
}

fn route_words(th: &Theme, route: Option<Route>, rtt: Option<u32>, separator: &str) -> String {
    let route = route.map_or(th.tr("Linked"), |r| th.tr(crate::machines::view::route_words(r)));
    match rtt {
        Some(ms) => localized!(
            th,
            "{route}{separator}{ms} ms round trip",
            "{route}{separator}{ms} ms de ida y vuelta"
        ),
        None => route.to_owned(),
    }
}

fn fits([x, y]: [f32; 2], [w, h]: [f32; 2], stage: [f32; 2]) -> bool {
    x >= w / 2.0 && y >= h / 2.0 && x + w / 2.0 <= stage[0] && y + h / 2.0 <= stage[1]
}

/// Paper centres a 132 pt NetworkNode on a 64 pt anchor. Only the image
/// overhangs the anchor. The link endpoint and label stay in place.
fn node_art(s: &State, p: &Placed) -> El {
    let (icon, art) = match &p.machine {
        Some(m) => {
            let icon = crate::machines::view::machine_icon(s, m);
            (icon, icon.node(132.))
        }
        None => (brand::MachineIcon::Mac, brand::MachineIcon::viewer(132.)),
    };
    el().size(64., 64.).center().child(
        art.key(format!("map-art-{}-{icon:?}", p.node.key()))
            .opacity(if p.online { 1. } else { 0.45 }),
    )
}

fn detail(s: &State, th: &Theme, p: &Placed) -> String {
    let link = link_of(s.store.flows.as_ref(), &p.node);
    let system = || p.machine.as_ref().map(crate::machines::view::hardware);
    let mut label = match p.kind {
        Kind::Commander if p.you => localized!(th, "Construct · You are here", "Constructo · Estás aquí"),
        Kind::Commander => system().map_or_else(
            || th.tr("Construct").to_owned(),
            |os| format!("{} · {os}", th.tr("Construct")),
        ),
        Kind::You => localized!(th, "You are here · Viewer", "Estás aquí · Visor"),
        Kind::App => th.tr("Viewer").to_owned(),
        Kind::Boat => th.tr("Boat VM").to_owned(),
        Kind::Machine
            if p.machine
                .as_ref()
                .and_then(|m| m.host.as_ref())
                .is_some_and(|h| h.roles.build) =>
        {
            th.tr("Build machine").to_owned()
        }
        Kind::Machine => th.tr("Satellite").to_owned(),
        Kind::Ghost => return p.detail.clone(),
    };
    if !p.online {
        label.push_str(" · ");
        label.push_str(th.tr("Offline"));
    } else if let Some(ms) = link.and_then(|l| l.rtt_ms) {
        label.push_str(&format!(" · {ms} ms"));
    }
    label
}

fn card(s: &State, th: &Theme, p: &Placed, centre: [f32; 2], hub_size: f32, solo: bool) -> Option<El> {
    let hub = p.kind == Kind::Commander;
    let map = &s.fleet.map;
    let [_, _, w, h] = map.rect;
    let room = stage_width(w, map.fit.fraction);
    let size = if hub { hub_size } else { 64. };
    let sub = detail(s, th, p);
    let title = if hub {
        brand::geist(21., 520., 27.)
    } else {
        brand::geist(16., 520., 22.)
    };
    let mono = brand::mono(12., 400., 18.);
    let measure = |label: &str, style| rune::text::measure(label, &[], th.text(style), None).0;
    let max = if solo {
        360.0_f32.min(room)
    } else {
        (room * 0.36).clamp(94., 250.)
    };
    let help = format!("{} · {sub}", p.name);
    let sub = if measure(&sub, mono) + 18. > max {
        match p.kind {
            Kind::Commander if p.you => th.tr("You are here").to_owned(),
            Kind::Commander => th.tr("Construct").to_owned(),
            Kind::You => th.tr("You are here").to_owned(),
            _ if !p.online => th.tr("Offline").to_owned(),
            _ => sub,
        }
    } else {
        sub
    };
    let label_w = (18. + measure(&p.name, title).max(measure(&sub, mono)))
        .min(max)
        .ceil();
    let bounds = [
        label_w.max(size),
        size + 13. + th.text(title).line_height + th.text(mono).line_height,
    ];
    let left = centre[0] - bounds[0] / 2.;
    let top = centre[1] - size / 2.;
    if !fits([centre[0], top + bounds[1] / 2.], bounds, [room, h - 64.]) {
        return None;
    }
    let palette = brand::palette(th);
    let selected = map.selected.as_ref() == Some(&p.node);
    let mut label = col()
        .items_center()
        .w(label_w)
        .px(9.)
        .py(3.)
        .gap(2.)
        .radius(brand::RADIUS_FIELD)
        .fill(palette.background)
        .child(
            text::clipped(th, p.name.clone(), title)
                .max_w(label_w - 18.)
                .color(if p.online {
                    palette.foreground
                } else {
                    palette.muted_foreground
                }),
        )
        .child(
            text::clipped(th, sub, mono)
                .max_w(label_w - 18.)
                .key(if hub && p.you {
                    "map-you-commander".into()
                } else {
                    format!("map-detail-{}", p.node.key())
                })
                .color(if p.kind == Kind::You {
                    palette.live
                } else {
                    palette.muted_foreground
                }),
        );
    if selected {
        label = label.border(1., palette.ring);
    }
    let art = if hub {
        brand::construct(th, size).key("map-construct")
    } else {
        node_art(s, p)
    };
    let node = p.node.clone();
    let focus = node.clone();
    let e = col()
        .key(format!("map-node-{}", p.node.key()))
        .role("button")
        .label(format!("{}, {}", p.name, p.detail))
        .help(help)
        .checked(selected)
        .focusable(true)
        .press_on_return()
        .on_focus_change(move |s: &mut State, focused, _| {
            if focused {
                s.fleet.map.focused = Some(focus.clone());
            } else if s.fleet.map.focused.as_ref() == Some(&focus) {
                s.fleet.map.focused = None;
            }
        })
        .hit()
        .absolute(left, top)
        .size(bounds[0], bounds[1])
        .items_center()
        .gap(5.)
        .child(art)
        .child(label)
        .on_press(move |s: &mut State| s.map_select(Some(node.clone())));
    Some(theme::motion::between(theme::motion::hover(e, th.hover)))
}

/// Keep the individual traffic filters available when there is traffic to
/// inspect or a filter to reset. A quiet fleet needs only the route key and zoom.
fn bar(s: &State, th: &Theme, w: f32, h: f32) -> El {
    let map = &s.fleet.map;
    let palette = brand::palette(th);
    let filters = !map.hidden.is_empty()
        || s.store.flows.as_ref().is_some_and(|flows| {
            flows.links.iter().any(|link| {
                !link.rates.is_empty()
                    && (link.peer != super::Peer::Viewer || crate::machines::remote_commander(s).is_some())
            })
        });
    let legend =
        |stroke: Stroke, words: &'static str, ink| {
            let c = Curve {
                points: vec![[0., 4.], [32., 4.]],
                lengths: vec![0., 32.],
            };
            let mut mark = c.stroke(Shape::new(), stroke, 1., ink);
            if stroke == Stroke::Solid {
                mark = dot(mark, [22., 4.], 2.5, ink);
            }
            row().gap(10.).center_y().child(canvas(mark).size(32., 8.)).child(
                text::line(th, th.tr(words), brand::geist(13., 400., 20.)).color(palette.muted_foreground),
            )
        };
    let zoom = |key: &str, words: &str, help: &str, act: fn(&mut State)| {
        theme::motion::hover(
            row()
                .key(key.to_owned())
                .label(help.to_owned())
                .help(help.to_owned())
                .size(30., 30.)
                .role("button")
                .center()
                .focusable(true)
                .press_on_return()
                .hit()
                .child(text::line(th, words, brand::geist(18., 400., 21.)).color(palette.muted_foreground)),
            th.hover,
        )
        .on_press(act)
    };
    let scale = format!("{:.0}%", map.view().1 * 100.);
    let compact = w < 430.;
    let gap = if compact { 6. } else { 14. };
    let zoom_controls = row()
        .key("map-zoom")
        .center_y()
        .gap(gap)
        .child(
            parts::icon_button(th, &theme::icon::MAXIMIZE_2, th.tr("Fit"))
                .key("map-fit")
                .on_press(State::map_fit),
        )
        .child(
            text::line(th, scale, brand::mono(12., 400., 18.))
                .key("map-scale")
                .color(palette.muted_foreground),
        )
        .child(zoom("map-zoom-out", "−", th.tr("Zoom out"), |s| {
            s.map_zoom(1.0 / 1.25)
        }))
        .child(zoom("map-zoom-in", "+", th.tr("Zoom in"), |s| s.map_zoom(1.25)));
    row()
        .key("map-bar")
        .absolute(0., h - 64.)
        .size(w, 64.)
        .fill(palette.background)
        .px(if compact { 12. } else { 34. })
        .gap(gap)
        .center_y()
        .justify_end()
        .children((w >= if filters { 680. } else { 480. }).then(|| {
            row()
                .key("map-legend")
                .absolute(34., 0.)
                .h_full()
                .gap(gap)
                .center_y()
                .child(legend(Stroke::Solid, "Direct", palette.live))
                .child(legend(Stroke::Dashed, "Relay", palette.chart_3))
        }))
        .children(filters.then(|| {
            let kinds = row()
                .key("map-filters")
                .center_y()
                .children(FlowKind::ALL.map(|kind| {
                    let on = !map.hidden.contains(&kind);
                    theme::motion::hover(
                        row()
                            .key(format!("map-filter-{kind:?}"))
                            .role("checkbox")
                            .label(th.tr(kind.label()))
                            .help(th.tr(kind.label()))
                            .checked(on)
                            .focusable(true)
                            .press_on_return()
                            .hit()
                            .size(if w < 400. { 22. } else { 28. }, 28.)
                            .center()
                            .child(
                                canvas(dot(
                                    Shape::new(),
                                    [4., 4.],
                                    3.,
                                    if on { kind_ink(th, kind) } else { th.line_strong },
                                ))
                                .size(8., 8.),
                            )
                            .on_press(move |s: &mut State| s.map_toggle_kind(kind)),
                        th.hover,
                    )
                }));
            if w < 360. {
                kinds.absolute(12., -24.)
            } else {
                kinds
            }
        }))
        .child(zoom_controls)
}

/// What is open, floating at the right: a machine's tile, an app, this app, or a link's lanes.
fn side_card(s: &State, th: &Theme, w: f32, h: f32) -> El {
    let map = &s.fleet.map;
    let tile_of = |id: &ftll_protocol::MachineId| {
        s.store
            .fleet
            .as_ref()
            .and_then(|f| f.machines.iter().find(|m| &m.machine.id == id))
            .map_or_else(col, |m| crate::machines::view::tile(s, th, 0, m))
    };
    let body: El = if let Some(node) = &map.link {
        link_card(s, th, node)
    } else {
        match map.selected.as_ref() {
            Some(Node::Machine(id)) => tile_of(id),
            Some(Node::Commander) => match s.store.fleet.as_ref().and_then(|f| f.home.clone()) {
                Some(home) => tile_of(&home),
                None => col(),
            },
            Some(Node::App(id)) => app_card(s, th, id),
            Some(Node::You) => you_card(s, th),
            _ => col(),
        }
    };
    theme::elevation_lift(
        th,
        glass::card(
            th,
            col()
                .key("map-side")
                .absolute(w - (SIDE + space::X4) * map.fit.fraction, space::X4)
                .w(SIDE)
                .max_h(h - 2.0 * space::X4)
                .border(1.0, th.line)
                .child(
                    row()
                        .w_full()
                        .px(space::X2)
                        .pt(space::X2)
                        .child(el().grow(1.0))
                        .child(
                            theme::button(th, "map-side-close", th.tr("Close"), Tone::Quiet)
                                .on_press(|s: &mut State| s.map_select(None)),
                        ),
                )
                // Keep Close in reach when the header wraps or the window is short.
                .child(
                    col()
                        .key("map-side-body")
                        .w_full()
                        .shrink()
                        .min_h(0.0)
                        .scroll(rune::ScrollSpec { stick_bottom: false })
                        .child(body.px(space::X3).pb(space::X3)),
                ),
        ),
    )
}

fn viewer_title(th: &Theme, name: String) -> El {
    row()
        .center_y()
        .gap(space::X3)
        .child(brand::MachineIcon::viewer(109.).key("map-viewer-art"))
        .child(text::clipped(th, name, text::READ_STRONG).color(th.ink).shrink())
}

fn you_card(s: &State, th: &Theme) -> El {
    let link = link_of(s.store.flows.as_ref(), &Node::You);
    col()
        .key("map-you")
        .w_full()
        .padding(space::X4)
        .gap(space::X2)
        .child(viewer_title(th, super::you_name(s)))
        .child(text::caption(th, th.tr("You are here")))
        .child(text::caption(
            th,
            route_chip(th, link.and_then(|l| l.route), link.and_then(|l| l.rtt_ms)),
        ))
}

fn app_card(s: &State, th: &Theme, id: &ftll_protocol::machine::DeviceId) -> El {
    let Some(d) = s
        .store
        .fleet
        .as_ref()
        .and_then(|f| f.devices.iter().find(|d| &d.id == id))
    else {
        return col();
    };
    let scopes = d
        .scopes
        .iter()
        .map(|sc| format!("{sc:?}").to_lowercase())
        .collect::<Vec<_>>()
        .join(", ");
    col()
        .key(format!("map-app-{}", id.0))
        .w_full()
        .padding(space::X4)
        .gap(space::X2)
        .child(viewer_title(th, d.name.clone()))
        .child(text::caption(th, th.tr("App")))
        .child(text::caption(th, scopes))
        .child(text::caption(
            th,
            if d.links > 0 {
                th.tr("Linked now")
            } else {
                th.tr("Not linked")
            },
        ))
}

/// A link's lanes: route and round trip, then each kind's rate each way.
fn link_card(s: &State, th: &Theme, node: &Node) -> El {
    let link = link_of(s.store.flows.as_ref(), node);
    let name = placed(s, [1.0, 1.0])
        .into_iter()
        .find(|p| &p.node == node)
        .map_or_else(String::new, |p| p.name);
    let route = link.and_then(|l| l.route);
    let mut body = col()
        .key(format!("map-link-card-{}", node.key()))
        .w_full()
        .padding(space::X4)
        .gap(space::X2)
        .child(
            text::line(
                th,
                localized!(th, "Link to {name}", "Enlace con {name}"),
                text::READ_STRONG,
            )
            .color(th.ink),
        )
        .child(
            text::para(
                th,
                route_words(th, route, link.and_then(|l| l.rtt_ms), "\n"),
                text::CAPTION,
            )
            .trace_name(text::CAPTION_TRACE)
            .key("map-link-route")
            .w_full()
            .color(th.ink3),
        );
    let head = |a: &str, b: &str, c: &str| {
        row()
            .w_full()
            .border_sides(glass::BOTTOM, th.line)
            .py(space::X1)
            .child(text::caption(th, a.to_owned()).grow(1.0))
            .child(text::caption(th, b.to_owned()).w(80.0))
            .child(text::caption(th, c.to_owned()).w(80.0))
    };
    body = body.child(head(th.tr("Kind"), th.tr("Out"), th.tr("In")));
    let figure = |bytes: Option<u64>| {
        let words = bytes.filter(|b| *b > 0).map_or_else(|| "·".into(), rate_words);
        text::figure(th, words).w(80.0)
    };
    for kind in FlowKind::ALL {
        let r = link.and_then(|l| l.rate(kind));
        body = body.child(
            row()
                .key(format!("map-lane-{kind:?}"))
                .w_full()
                .gap(space::X2)
                .py(space::X1)
                .center_y()
                .border_sides(glass::BOTTOM, th.line)
                .child(canvas(dot(Shape::new(), [4.0, 4.0], 3.0, kind_ink(th, kind))).size(8.0, 8.0))
                .child(text::caption(th, th.tr(kind.label())).color(th.ink).grow(1.0))
                .child(figure(r.map(|r| r.out_bytes)))
                .child(figure(r.map(|r| r.in_bytes))),
        );
    }
    body
}
