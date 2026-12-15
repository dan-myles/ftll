//! The fleet map's drawing: a recessed stage with registration rulers, the links as one canvas,
//! the traffic as another, node cards and rate readouts over them, and a side card for what is
//! open. Cards and readouts are elements (they take hover, focus and presses); lines and
//! particles are shapes, one layer each.

use ftll_protocol::flows::{FlowKind, LinkFlow};
use ftll_protocol::machine::Route;
use rune::{El, Key, KeyEvent, LineCap, Shape, Tx, canvas, col, el, row};

use super::{Kind, MAX_PARTICLES, Node, Placed, link_of, placed, rate_words, visible_rates};
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::parts::Tone;
use crate::theme::{self, Status, Theme, glass, parts, size, space, text};

/// The stage's height.
pub const STAGE_H: f32 = 520.0;
/// A node card's size; the commander's is larger.
const CARD: [f32; 2] = [184.0, 66.0];
const COMMANDER_CARD: [f32; 2] = [212.0, 74.0];
/// The side card's width.
const SIDE: f32 = 340.0;

/// What a kind of traffic looks like: its colour.
pub fn kind_ink(th: &Theme, kind: FlowKind) -> rune::Color {
    match kind {
        FlowKind::Turns => th.ink,
        FlowKind::Files => th.ok,
        FlowKind::Logs => th.ink2,
        FlowKind::Terminals => th.ink3,
        FlowKind::Devices => th.live,
        FlowKind::Scenes => th.merged,
    }
}

/// How a route draws: solid, dashed or dotted, and in words.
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

/// The Map tab: the toolbar, then the stage beside the open side card.
pub fn view(s: &State, th: &Theme, width: f32) -> El {
    let side = s.fleet.map.selected.is_some() || s.fleet.map.link.is_some();
    let stage_w = if side {
        (width - SIDE - space::X4).max(320.0)
    } else {
        width
    };
    col()
        .key("fleet-map")
        .w_full()
        .gap(space::X3)
        .child(toolbar(s, th))
        .child(
            row()
                .w_full()
                .gap(space::X4)
                .child(stage(s, th, stage_w))
                .children(side.then(|| side_card(s, th))),
        )
}

/// Filters for each traffic kind, the route legend, and zoom.
fn toolbar(s: &State, th: &Theme) -> El {
    let map = &s.fleet.map;
    let filters = row()
        .gap(space::X1)
        .center_y()
        .wrap()
        .children(FlowKind::ALL.map(|kind| {
            let on = !map.hidden.contains(&kind);
            let key = parts::hairline_key(th, row())
                .key(format!("map-filter-{kind:?}"))
                .role("checkbox")
                .label(th.tr(kind.label()))
                .checked(on)
                .focusable(true)
                .hit()
                .h(size::PILL)
                .px(space::X2)
                .gap(space::X2)
                .center_y()
                .child(
                    el().size(space::X2, space::X2)
                        .fill(if on { kind_ink(th, kind) } else { th.line })
                        .border(1.0, kind_ink(th, kind)),
                )
                .child(text::caption(th, th.tr(kind.label())).color(if on { th.ink } else { th.ink3 }))
                .on_press(move |s: &mut State| s.map_toggle_kind(kind));
            theme::motion::hover(parts::key_open(th, key, false), th.hover)
        }));
    let legend = |stroke: Stroke, words: &'static str| {
        row()
            .gap(space::X1 + 2.0)
            .center_y()
            .child(canvas(dash(Shape::new(), [0.0, 4.0], [18.0, 4.0], stroke, 1.5, th.ink2)).size(18.0, 8.0))
            .child(text::caption(th, th.tr(words)))
    };
    let zoom = |key: &str, words: &str, act: fn(&mut State)| {
        theme::button(th, key, words, Tone::Quiet).on_press(act)
    };
    row()
        .key("map-toolbar")
        .w_full()
        .gap(space::X4)
        .center_y()
        .child(filters.grow(1.0).shrink())
        .child(legend(Stroke::Solid, "Direct"))
        .child(legend(Stroke::Dashed, "Commander relay"))
        .child(legend(Stroke::Dotted, "Public relay"))
        .child(
            row()
                .gap(space::X1)
                .child(zoom("map-zoom-out", "−", |s| s.map_zoom(1.0 / 1.25)))
                .child(zoom("map-zoom-in", "+", |s| s.map_zoom(1.25)))
                .child(zoom("map-fit", th.tr("Fit"), State::map_fit)),
        )
}

/// One segment from `a` to `b` in `stroke`.
fn dash(mut shape: Shape, a: [f32; 2], b: [f32; 2], stroke: Stroke, width: f32, ink: rune::Color) -> Shape {
    let (on, off) = match stroke {
        Stroke::Solid => return shape.line(a, b, width, LineCap::Butt, ink),
        Stroke::Dashed => (6.0, 4.0),
        Stroke::Dotted => (width.max(1.5), 3.5),
    };
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let len = (dx * dx + dy * dy).sqrt();
    if len < 0.5 {
        return shape;
    }
    let (ux, uy) = (dx / len, dy / len);
    let mut t = 0.0;
    while t < len {
        let e = (t + on).min(len);
        shape = shape.line(
            [a[0] + ux * t, a[1] + uy * t],
            [a[0] + ux * e, a[1] + uy * e],
            width,
            LineCap::Butt,
            ink,
        );
        t += on + off;
    }
    shape
}

/// A node's centre on the stage.
fn at(s: &State, p: &Placed, w: f32) -> [f32; 2] {
    let map = &s.fleet.map;
    [
        w / 2.0 + map.pan[0] + p.at[0] * map.zoom,
        STAGE_H / 2.0 + map.pan[1] + p.at[1] * map.zoom,
    ]
}

/// The stage: rulers, links, traffic, readouts and cards. It takes the map's drag, double
/// press and keys.
fn stage(s: &State, th: &Theme, w: f32) -> El {
    let nodes = placed(s, [w / 2.0, STAGE_H / 2.0]);
    let flows = s.store.flows.as_ref();
    let reduced = s.motion.reduced();
    let centre = nodes
        .first()
        .map(|c| at(s, c, w))
        .unwrap_or([w / 2.0, STAGE_H / 2.0]);

    // Rulers: the welcome cover's registration marks, on the stage's edges.
    let mut lines = Shape::new();
    for x in [space::X4, w - space::X4] {
        for y in [space::X4, STAGE_H - space::X4] {
            lines = lines
                .line([x - 5.0, y], [x + 5.0, y], 1.0, LineCap::Butt, th.ink3)
                .line([x, y - 5.0], [x, y + 5.0], 1.0, LineCap::Butt, th.ink3);
        }
    }
    let mut x = space::X8;
    while x < w - space::X8 {
        let tall = ((x - space::X8) / 24.0).round() as i32 % 4 == 0;
        let h = if tall { 5.0 } else { 2.5 };
        lines = lines
            .line(
                [x, space::X4],
                [x, space::X4 + h],
                1.0,
                LineCap::Butt,
                th.line_strong,
            )
            .line(
                [x, STAGE_H - space::X4],
                [x, STAGE_H - space::X4 - h],
                1.0,
                LineCap::Butt,
                th.line_strong,
            );
        x += 24.0;
    }

    // Links, then traffic.
    let mut traffic = Shape::new();
    let mut particles = 0usize;
    let mut chips: Vec<El> = Vec::new();
    for p in nodes.iter().skip(1) {
        let to = at(s, p, w);
        let link = link_of(flows, &p.node);
        let route = link
            .and_then(|l| l.route)
            .or_else(|| p.machine.as_ref().and_then(|m| m.machine.route));
        let rate = link.map_or(0, |l| visible_rates(&s.fleet.map, l));
        let weight = if rate > 0 {
            1.25 + ((rate as f32).log10() - 2.0).clamp(0.0, 4.0) * 0.5
        } else {
            1.0
        };
        let ink = if !p.online {
            th.line_strong
        } else if rate > 0 {
            th.ink2
        } else {
            th.ink3
        };
        let stroke = if p.online {
            stroke_of(route)
        } else {
            Stroke::Dotted
        };
        lines = dash(lines, centre, to, stroke, weight, ink);
        if let Some(l) = link.filter(|_| p.online) {
            if !reduced && particles < MAX_PARTICLES {
                traffic = flow(s, th, traffic, centre, to, l, &mut particles);
            }
            chips.push(chip(
                s,
                th,
                p,
                l,
                route,
                [(centre[0] + to[0]) / 2.0, (centre[1] + to[1]) / 2.0],
            ));
        }
    }

    let cards = nodes.iter().map(|p| card(s, th, p, at(s, p, w)));
    let order: Vec<Node> = nodes.iter().map(|p| p.node.clone()).collect();
    el().key("map-stage")
        .role("application")
        .label(th.tr("Fleet map"))
        .focusable(true)
        .w(w)
        .h(STAGE_H)
        .fill(th.well)
        .border(1.0, th.line_strong)
        .clip_rounded(0.0)
        .on_drag(|s: &mut State, d: &mut rune::Drag, _: &mut Tx| s.map_drag(d))
        .on_double_press(State::map_fit)
        .on_key(move |s: &mut State, k: &KeyEvent, _: &mut Tx| keys(s, k, &order))
        .child(canvas(lines).key("map-links").absolute(0.0, 0.0).size(w, STAGE_H))
        .children((particles > 0).then(|| {
            canvas(traffic)
                .key("map-traffic")
                .absolute(0.0, 0.0)
                .size(w, STAGE_H)
        }))
        .children(chips)
        .children(cards)
}

fn keys(s: &mut State, k: &KeyEvent, order: &[Node]) -> bool {
    match &k.key {
        Key::Right | Key::Down => s.map_step(order, 1),
        Key::Left | Key::Up => s.map_step(order, -1),
        Key::Escape => s.map_select(None),
        Key::Text(t) if t == "+" || t == "=" => s.map_zoom(1.25),
        Key::Text(t) if t == "-" => s.map_zoom(1.0 / 1.25),
        Key::Text(t) if t == "0" => s.map_fit(),
        _ => return false,
    }
    true
}

/// A link's traffic: for each kind not filtered out, squares travelling toward the side that
/// receives, as many and as fast as its rate. The way out and the way back run 3 pt apart.
fn flow(
    s: &State,
    th: &Theme,
    mut shape: Shape,
    from: [f32; 2],
    to: [f32; 2],
    link: &LinkFlow,
    count: &mut usize,
) -> Shape {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let len = (dx * dx + dy * dy).sqrt().max(1.0);
    let (nx, ny) = (-dy / len * 3.5, dx / len * 3.5);
    let clock = s.fleet.map.clock as f32;
    for (k, r) in link.rates.iter().enumerate() {
        if s.fleet.map.hidden.contains(&r.kind) {
            continue;
        }
        let ink = kind_ink(th, r.kind);
        for (bytes, out) in [(r.out_bytes, true), (r.in_bytes, false)] {
            if bytes == 0 {
                continue;
            }
            let lg = (bytes as f32).log2();
            let n = ((lg - 8.0).clamp(0.0, 14.0) * 1.5 + 1.0) as usize;
            // Points a second, so a short link and a long one read the same rate.
            let speed = (40.0 + lg * 6.0) / len;
            let side = if out { 1.0 } else { -1.0 };
            for i in 0..n {
                if *count >= super::MAX_PARTICLES {
                    return shape;
                }
                let phase = (k as f32 * 0.37 + i as f32 / n as f32 + clock * speed).fract();
                let f = if out { phase } else { 1.0 - phase };
                let (x, y) = (from[0] + dx * f + nx * side, from[1] + dy * f + ny * side);
                shape = shape.rect([x - 2.0, y - 2.0, 4.0, 4.0], ink);
                *count += 1;
            }
        }
    }
    shape
}

/// A link's readout at its middle: the rate while it flows; its route and round trip on hover.
fn chip(s: &State, th: &Theme, p: &Placed, link: &LinkFlow, route: Option<Route>, mid: [f32; 2]) -> El {
    let rate = visible_rates(&s.fleet.map, link);
    let words = route_words(th, route, link.rtt_ms);
    let open = s.fleet.map.link.as_ref() == Some(&p.node);
    let figure = if rate > 0 {
        rate_words(rate)
    } else {
        link.rtt_ms.map_or_else(|| "·".into(), |ms| format!("{ms} ms"))
    };
    let (w, h) = (
        rune::text::measure(&figure, &[], th.text(text::CAPTION), None).0 + 2.0 * space::X2,
        20.0,
    );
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
    theme::motion::hover(e, th.hover)
}

fn route_words(th: &Theme, route: Option<Route>, rtt: Option<u32>) -> String {
    let route = route.map_or(th.tr("Linked"), |r| th.tr(crate::machines::view::route_words(r)));
    match rtt {
        Some(ms) => localized!(
            th,
            "{route}, {ms} ms round trip",
            "{route}, {ms} ms de ida y vuelta"
        ),
        None => route.to_owned(),
    }
}

/// A node's card at its place: mark, name, active runs; what it is; for a machine, its role
/// lamps. Pressing it opens it in the side card.
fn card(s: &State, th: &Theme, p: &Placed, centre: [f32; 2]) -> El {
    let size_of = if p.kind == Kind::Commander {
        COMMANDER_CARD
    } else {
        CARD
    };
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
    let node = p.node.clone();
    let mut e = col()
        .key(format!("map-node-{}", p.node.key()))
        .role("button")
        .label(format!("{}, {}", p.name, p.detail))
        .help(if p.online {
            p.detail.clone()
        } else {
            th.tr("Offline").to_owned()
        })
        .checked(selected)
        .focusable(true)
        .hit()
        .absolute(centre[0] - size_of[0] / 2.0, centre[1] - size_of[1] / 2.0)
        .size(size_of[0], size_of[1])
        .px(space::X3)
        .py(space::X2)
        .gap(space::X1)
        .motion(theme::motion::GLIDE)
        .child(
            row()
                .w_full()
                .gap(space::X2)
                .center_y()
                .child(parts::mark(
                    th,
                    if p.online { Status::Online } else { Status::Offline },
                ))
                .child(
                    text::clipped(th, p.name.clone(), text::UI_STRONG)
                        .color(if p.online { th.ink } else { th.ink3 })
                        .grow(1.0)
                        .shrink(),
                )
                .children(runs.map(|n| text::figure(th, n.to_string()).color(th.ink2))),
        )
        .child(text::caption(th, p.detail.clone()).color(th.ink3))
        .children(lamps)
        .on_press(move |s: &mut State| s.map_select(Some(node.clone())));
    e = if !p.online {
        e.border(1.0, th.line)
    } else if selected {
        parts::selected_row(th, glass::card(th, e))
    } else {
        glass::card(th, e)
    };
    theme::motion::hover(e, th.hover)
}

/// What is open: a machine's tile, an app, or a link's lanes and rates.
fn side_card(s: &State, th: &Theme) -> El {
    let map = &s.fleet.map;
    let body: El = if let Some(node) = &map.link {
        link_card(s, th, node)
    } else {
        match map.selected.as_ref() {
            Some(Node::Machine(id)) => s
                .store
                .fleet
                .as_ref()
                .and_then(|f| f.machines.iter().find(|m| &m.machine.id == id))
                .map_or_else(col, |m| crate::machines::view::tile(s, th, 0, m)),
            Some(Node::Commander) => s
                .store
                .fleet
                .as_ref()
                .and_then(|f| {
                    let home = f.home.as_ref()?;
                    f.machines.iter().find(|m| &m.machine.id == home)
                })
                .map_or_else(col, |m| crate::machines::view::tile(s, th, 0, m)),
            Some(Node::App(id)) => app_card(s, th, id),
            None => col(),
        }
    };
    col()
        .key("map-side")
        .w(SIDE)
        .gap(space::X2)
        .child(row().w_full().child(el().grow(1.0)).child(
            theme::button(th, "map-side-close", th.tr("Close"), Tone::Quiet).on_press(|s: &mut State| {
                s.map_select(None);
            }),
        ))
        .child(body)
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
    glass::card(
        th,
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
            )),
    )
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
        .child(text::caption(
            th,
            route_words(th, route, link.and_then(|l| l.rtt_ms)),
        ));
    let head = |a: &str, b: &str, c: &str| {
        row()
            .w_full()
            .border_sides(glass::BOTTOM, th.line)
            .py(space::X1)
            .child(text::caption(th, a.to_owned()).grow(1.0))
            .child(text::caption(th, b.to_owned()).w(88.0))
            .child(text::caption(th, c.to_owned()).w(88.0))
    };
    body = body.child(head(th.tr("Kind"), th.tr("Out"), th.tr("In")));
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
                .child(el().size(space::X2, space::X2).fill(kind_ink(th, kind)))
                .child(text::caption(th, th.tr(kind.label())).color(th.ink).grow(1.0))
                .child(text::figure(th, r.map_or("·".into(), |r| rate_words(r.out_bytes))).w(88.0))
                .child(text::figure(th, r.map_or("·".into(), |r| rate_words(r.in_bytes))).w(88.0)),
        );
    }
    glass::card(th, body)
}
