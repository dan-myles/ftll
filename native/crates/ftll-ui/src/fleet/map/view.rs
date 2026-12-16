//! The fleet map's drawing, full bleed under the screen's tabs: a quiet dither field that drifts
//! as you pan, curved links styled by route, dots carrying the traffic, node cards with depth,
//! one floating bar for filters, legend and zoom, and a side card for what is open. Cards, chips
//! and the bar are elements (they take hover, focus and presses); lines and dots are shapes, one
//! layer each.

use ftll_protocol::flows::{FlowKind, LinkFlow};
use ftll_protocol::machine::Route;
use rune::{El, Key, KeyEvent, LineCap, Shape, Tx, canvas, canvas_with_live, col, el, row};

use super::motion::Travel;
use super::{Kind, MAX_PARTICLES, Node, PULSE, Placed, Pulse, link_of, placed, rate_words, visible_rates};
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::parts::Tone;
use crate::theme::{self, Status, Theme, dither, glass, parts, size, space, text, tint};

/// A node card's size; the commander's is larger, and the ghost place holds a sentence.
const CARD: [f32; 2] = [184.0, 70.0];
const GHOST_CARD: [f32; 2] = [248.0, 70.0];
const COMMANDER_CARD: [f32; 2] = [236.0, 92.0];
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
    /// A gentle bow from `a` to `b`, always bending the same way round the commander.
    fn new(a: [f32; 2], b: [f32; 2]) -> Curve {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = (dx * dx + dy * dy).sqrt().max(1.0);
        let (nx, ny) = (-dy / len, dx / len);
        let bend = len * 0.14;
        let c = [a[0] + dx * 0.5 + nx * bend, a[1] + dy * 0.5 + ny * bend];
        let mut points: Vec<[f32; 2]> = Vec::with_capacity(STEPS + 1);
        let mut lengths = Vec::with_capacity(STEPS + 1);
        let mut total = 0.0;
        for i in 0..=STEPS {
            let t = i as f32 / STEPS as f32;
            let u = 1.0 - t;
            let p = [
                u * u * a[0] + 2.0 * u * t * c[0] + t * t * b[0],
                u * u * a[1] + 2.0 * u * t * c[1] + t * t * b[1],
            ];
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
            Stroke::Dashed => (7.0, 5.0),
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

/// A round dot.
fn dot(shape: Shape, p: [f32; 2], r: f32, ink: rune::Color) -> Shape {
    shape.rounded_rect([p[0] - r, p[1] - r, r * 2.0, r * 2.0], r, ink)
}

/// The Map tab: the stage, filling the rest of the screen.
pub fn view(s: &State, th: &Theme) -> El {
    let rect = s.fleet.map.rect;
    let (w, h) = (rect[2].max(320.0), rect[3].max(320.0));
    let (pan, zoom) = s.fleet.map.view();
    // Narrow the cards with the ring. Keep text, icons and hit heights at
    // their normal sizes, even beside the inspector in a small window.
    let room = stage_width(w, s.fleet.map.fit.fraction);
    let across = 2.0 * CARD[0] + COMMANDER_CARD[0] + 6.0 * space::X5;
    let width = (room / across).min(1.0);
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

    let mut lines = Shape::new();
    let mut lanes: Vec<(Curve, Vec<Direction>, Vec<Pulse>)> = Vec::new();
    let mut chips: Vec<El> = Vec::new();
    for p in nodes.iter().skip(1) {
        let to = place(p);
        let curve = Curve::new(centre, to);
        if p.kind == Kind::Ghost {
            lines = curve.stroke(lines, Stroke::Dotted, 1.0, th.line_strong);
            lines = ghost_frame(lines, to, th, width);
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
        let (stroke, ink) = if !p.online {
            (Stroke::Dotted, th.line_strong)
        } else if rate > 0 {
            (stroke_of(route), th.ink2.alpha(tint::MAP_ACTIVE))
        } else {
            (stroke_of(route), th.ink3.alpha(tint::MAP_IDLE))
        };
        lines = curve.stroke(lines, stroke, weight, ink);
        if let Some(l) = link.filter(|_| p.online) {
            let (mid, _) = curve.at(curve.len() / 2.0);
            chips.extend(chip(s, th, p, l, route, mid));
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
    // The camera may move a node beyond the stage. Keep its link, but never half a label.
    let visible = nodes
        .iter()
        .filter(|p| fits(place(p), card_size(p.kind, width), [w, h]));
    let order: Vec<Node> = visible.clone().map(|p| p.node.clone()).collect();
    let cards = visible.map(|p| card(s, th, p, place(p), width));
    // The field drifts a quarter as far as the map pans: depth, without a seam.
    let drift = |v: f32| (v * 0.25).clamp(-FIELD_MARGIN, FIELD_MARGIN);
    let field = dither::slot(
        th,
        dither::id::MAP,
        dither::Spec::field(th, 11.0)
            .intensity(0.16)
            .place(dither::Place::Map),
    )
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
                .children(
                    (!lanes.is_empty())
                        .then(|| theme::motion::appear(traffic(s, th, lanes).absolute(0.0, 0.0).size(w, h))),
                ),
        )
        .children(chips)
        .children(cards)
        .child(bar(s, th, w, h))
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

/// A ghost place's dashed frame.
fn ghost_frame(mut shape: Shape, c: [f32; 2], th: &Theme, width: f32) -> Shape {
    let (hw, hh) = (GHOST_CARD[0] * width / 2.0, GHOST_CARD[1] / 2.0);
    let corners = [
        [c[0] - hw, c[1] - hh],
        [c[0] + hw, c[1] - hh],
        [c[0] + hw, c[1] + hh],
        [c[0] - hw, c[1] + hh],
    ];
    for i in 0..4 {
        let (a, b) = (corners[i], corners[(i + 1) % 4]);
        let side = Curve {
            points: vec![a, b],
            lengths: vec![0.0, ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt()],
        };
        shape = side.stroke(shape, Stroke::Dashed, 1.0, th.line_strong);
    }
    shape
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

/// A link's readout on its curve: the rate while it flows, else its round trip; its route on
/// hover; pressing it opens its lanes.
fn chip(
    s: &State,
    th: &Theme,
    p: &Placed,
    link: &LinkFlow,
    route: Option<Route>,
    mid: [f32; 2],
) -> Option<El> {
    let rate = visible_rates(&s.fleet.map, link);
    let words = route_words(th, route, link.rtt_ms, ", ");
    let open = s.fleet.map.link.as_ref() == Some(&p.node);
    let figure = if rate > 0 {
        rate_words(rate)
    } else {
        route_chip(th, route, link.rtt_ms)
    };
    let w = rune::text::measure(&figure, &[], th.text(text::READING), None).0 + 2.0 * space::X2;
    let h = 20.0;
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
        .fill(th.base)
        .border(1.0, if open { th.line_strong } else { th.line })
        .child(text::figure(th, figure).color(if rate > 0 { th.ink } else { th.ink3 }))
        .on_press(move |s: &mut State| s.map_open_link(Some(node.clone())));
    Some(theme::motion::between(theme::motion::hover(e, th.hover)))
}

/// A link's route in the connection lamp's words (O2): "LAN · 4 ms", "Relay · 38 ms", "This Mac";
/// the route alone when its round trip isn't known.
fn route_chip(th: &Theme, route: Option<Route>, rtt: Option<u32>) -> String {
    let word = th.tr(match route {
        Some(Route::Local) => return th.tr("This Mac").to_owned(),
        Some(Route::Lan) => "LAN",
        Some(Route::Direct) => "Direct",
        Some(Route::Relayed | Route::RelayedCommander | Route::RelayedN0) => "Relay",
        Some(Route::Ssh) => "SSH",
        None => "Linked",
    });
    match rtt {
        Some(ms) => format!("{word} · {ms} ms"),
        None => word.to_owned(),
    }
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

/// "You are here": a ring round a dot, drawn.
fn you_mark(th: &Theme) -> El {
    let r = 4.5;
    let ring: Vec<[f32; 2]> = (0..=20)
        .map(|i| {
            let a = i as f32 / 20.0 * std::f32::consts::TAU;
            [5.0 + a.cos() * r, 5.0 + a.sin() * r]
        })
        .collect();
    canvas(dot(
        Shape::new().stroke(ring, 1.2, th.ink),
        [5.0, 5.0],
        1.8,
        th.ink,
    ))
    .size(10.0, 10.0)
}

fn fits([x, y]: [f32; 2], [w, h]: [f32; 2], stage: [f32; 2]) -> bool {
    x >= w / 2.0 && y >= h / 2.0 && x + w / 2.0 <= stage[0] && y + h / 2.0 <= stage[1]
}

fn card_size(kind: Kind, width: f32) -> [f32; 2] {
    let [w, h] = match kind {
        Kind::Commander => COMMANDER_CARD,
        Kind::Ghost => GHOST_CARD,
        _ => CARD,
    };
    [w * width, h]
}

/// A node's card at its place, lifted off the field: mark, name and active runs; what it is; a
/// machine's role lamps. The commander's is larger, its runs a dot-matrix figure. Offline nodes
/// are ghosted; the ghost place offers a pair.
fn card(s: &State, th: &Theme, p: &Placed, centre: [f32; 2], width: f32) -> El {
    let commander = p.kind == Kind::Commander;
    let size_of = card_size(p.kind, width);
    // The inspector narrows the ring. Keep the hub name in view beside its avatar.
    let compact = commander && size_of[0] < CARD[0];
    let selected = s.fleet.map.selected.as_ref() == Some(&p.node);
    let runs = p
        .machine
        .as_ref()
        .and_then(|m| m.machine.load)
        .filter(|_| p.online)
        .map(|l| l.running_runs);
    let lamps =
        p.machine.as_ref().and_then(|m| {
            let host = m.host.as_ref()?;
            let channels = crate::fleet::view::channels(s, th, &m.machine.id, host, false);
            Some(row().gap(space::X1 + 2.0).center_y().children(
                channels.iter().map(|c| {
                    crate::fleet::view::channel_lamp(th, c).help(format!("{}: {}", c.name, c.figure))
                }),
            ))
        });
    let lead: El = match p.kind {
        _ if p.you => you_mark(th).key("map-you-mark").help(th.tr("You are here")),
        Kind::Ghost => el().size(size::MARK, size::MARK),
        _ => parts::mark(th, if p.online { Status::Online } else { Status::Offline }),
    };
    let figure: Option<El> = runs.map(|n| {
        if commander && !compact {
            theme::instrument::number(th, n as usize, theme::instrument::INDEX, th.ink)
        } else {
            text::figure(th, n.to_string()).color(th.ink2)
        }
    });
    let node = p.node.clone();
    let focus = node.clone();
    let ink = if p.online { th.ink } else { th.ink2 };
    let e = col()
        .key(format!("map-node-{}", p.node.key()))
        .role("button")
        .label(format!("{}, {}", p.name, p.detail))
        .help(if p.online || p.kind == Kind::Ghost {
            p.detail.clone()
        } else {
            th.tr("Offline").to_owned()
        })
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
        .absolute(centre[0] - size_of[0] / 2.0, centre[1] - size_of[1] / 2.0)
        .size(size_of[0], size_of[1])
        .px(if compact { space::X2 } else { space::X3 })
        .py(space::X2 + if commander { 2.0 } else { 0.0 })
        .gap(space::X1)
        .child(
            row()
                .w_full()
                .gap(if compact { space::X1 } else { space::X2 })
                .center_y()
                .children(
                    commander.then(|| ftll_design::theme::brand::construct(th, 24.).key("map-construct")),
                )
                .child(lead)
                .child(
                    text::clipped(
                        th,
                        p.name.clone(),
                        if commander {
                            text::READ_STRONG
                        } else {
                            text::UI_STRONG
                        },
                    )
                    .color(ink)
                    .grow(1.0)
                    .shrink(),
                )
                .children(figure),
        )
        .child(text::caption(th, p.detail.clone()).color(th.ink3))
        .children(if commander && p.you {
            Some(
                row()
                    .w_full()
                    .center_y()
                    .children(lamps)
                    .child(el().grow(1.0))
                    .child(
                        text::caption(th, th.tr("You are here"))
                            .key("map-you-commander")
                            .color(th.ink2),
                    ),
            )
        } else {
            lamps
        })
        .on_press(move |s: &mut State| s.map_select(Some(node.clone())));
    let e = match (p.kind, p.online, selected) {
        (Kind::Ghost, ..) => e.fill(th.base),
        (_, false, _) => glass::card(th, e),
        (_, true, true) => theme::elevation_lift(th, glass::card(th, e).border(1.0, th.ink2)),
        (_, true, false) => theme::elevation_lift(th, glass::card(th, e)),
    };
    theme::motion::between(theme::motion::hover(e, th.hover))
}

/// One quiet glass bar, bottom left: each traffic kind (a filter), the route legend, and zoom.
fn bar(s: &State, th: &Theme, w: f32, h: f32) -> El {
    let map = &s.fleet.map;
    let filters = row()
        .gap(space::X1)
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
                    .hit()
                    .h(size::PILL)
                    .px(space::X2)
                    .gap(space::X1 + 2.0)
                    .center_y()
                    .child(
                        canvas(dot(
                            Shape::new(),
                            [4.0, 4.0],
                            3.0,
                            if on { kind_ink(th, kind) } else { th.line_strong },
                        ))
                        .size(8.0, 8.0),
                    )
                    .children((w >= 660.0).then(|| {
                        text::caption(th, th.tr(kind.label())).color(if on { th.ink } else { th.ink3 })
                    }))
                    .on_press(move |s: &mut State| s.map_toggle_kind(kind)),
                th.hover,
            )
        }));
    let legend = |stroke: Stroke, words: &'static str| {
        let c = Curve {
            points: vec![[0.0, 4.0], [18.0, 4.0]],
            lengths: vec![0.0, 18.0],
        };
        row()
            .gap(space::X1 + 2.0)
            .center_y()
            .child(canvas(c.stroke(Shape::new(), stroke, 1.4, th.ink2)).size(18.0, 8.0))
            .child(text::caption(th, th.tr(words)))
    };
    let zoom = |key: &str, words: &str, act: fn(&mut State)| {
        theme::button(th, key, words, Tone::Quiet).on_press(act)
    };
    let bar_h = size::PILL + 2.0 * space::X2;
    glass::card(
        th,
        row()
            .key("map-bar")
            .absolute(space::X4, h - bar_h - space::X4)
            .h(bar_h)
            .px(space::X2)
            .gap(space::X2)
            .center_y()
            .border(1.0, th.line)
            .child(filters)
            .children(
                (w >= 1000.0)
                    .then(|| {
                        [
                            parts::separator(th),
                            legend(Stroke::Solid, "Direct"),
                            legend(Stroke::Dashed, "Construct relay"),
                            legend(Stroke::Dotted, "Public relay"),
                        ]
                    })
                    .into_iter()
                    .flatten(),
            )
            .child(parts::separator(th))
            .child(zoom("map-zoom-out", "−", |s| s.map_zoom(1.0 / 1.25)))
            .child(zoom("map-zoom-in", "+", |s| s.map_zoom(1.25)))
            .child(zoom("map-fit", th.tr("Fit"), State::map_fit)),
    )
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
                        .child(body),
                ),
        ),
    )
}

fn you_card(s: &State, th: &Theme) -> El {
    let link = link_of(s.store.flows.as_ref(), &Node::You);
    col()
        .key("map-you")
        .w_full()
        .padding(space::X4)
        .gap(space::X2)
        .child(text::line(th, super::you_name(s), text::READ_STRONG).color(th.ink))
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
        .child(text::line(th, d.name.clone(), text::READ_STRONG).color(th.ink))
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
