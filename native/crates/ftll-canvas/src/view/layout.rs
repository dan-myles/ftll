//! Places: one forward pass over the nodes in order, resolving `at`, `w`, `h`, `pin` and
//! references into rectangles and curves in canvas points. Text is never measured.

use std::collections::HashMap;

use ftll_protocol::canvas::{Document, Node, NodeId, Pin, Spot, Value};

use super::blocks::{dial::Rim, graph::Graph, path::Trace};
use crate::catalog;

/// A node's place.
#[derive(Debug, Clone, PartialEq)]
pub struct Geom {
    /// `[x, y, w, h]`; `h` is 0 when its content decides.
    pub rect: [f32; 4],
    /// A cubic curve for blocks drawn along one, in canvas points.
    pub curve: Option<[[f32; 2]; 4]>,
    rim: Option<Rim>,
    pub trace: Option<Trace>,
    pub ends: Option<[[f32; 2]; 2]>,
    pub graph: Option<Graph>,
    /// Reserve the same number of consequence rows across a comparison.
    pub delta_rows: usize,
}

impl Geom {
    /// A plain box with nothing drawn along it. New fields default here, so places built
    /// elsewhere (the chip row) don't need to know them.
    pub fn boxed(rect: [f32; 4]) -> Geom {
        Geom {
            rect,
            curve: None,
            rim: None,
            trace: None,
            ends: None,
            graph: None,
            delta_rows: 0,
        }
    }

    /// A point on it: a pin on its box, or a share along its curve.
    pub fn spot(&self, spot: Spot) -> [f32; 2] {
        let [x, y, w, h] = self.rect;
        match spot {
            Spot::Along(t) => match self.curve {
                Some(c) => bezier(&c, t),
                None if let Some(trace) = &self.trace => {
                    let [dx, dy] = trace.anchor(t);
                    [x + dx, y + dy]
                }
                None if let Some([a, b]) = self.ends => [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t],
                None if let Some([dx, dy]) = self.graph.as_ref().and_then(|graph| graph.anchor(t)) => {
                    [x + dx, y + dy]
                }
                None => self.rim.map_or([x + w * t, y + h / 2.0], |rim| rim.point(t, 1.0)),
            },
            Spot::Pin(p) => {
                let (fx, fy) = pin_share(p);
                [x + w * fx, y + h * fy]
            }
        }
    }
}

pub fn pin_share(p: Pin) -> (f32, f32) {
    match p {
        Pin::Tl => (0.0, 0.0),
        Pin::T => (0.5, 0.0),
        Pin::Tr => (1.0, 0.0),
        Pin::L => (0.0, 0.5),
        Pin::C => (0.5, 0.5),
        Pin::R => (1.0, 0.5),
        Pin::Bl => (0.0, 1.0),
        Pin::B => (0.5, 1.0),
        Pin::Br => (1.0, 1.0),
    }
}

pub fn bezier(c: &[[f32; 2]; 4], t: f32) -> [f32; 2] {
    let t = t.clamp(0.0, 1.0);
    let u = 1.0 - t;
    let (a, b, cc, d) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
    [
        a * c[0][0] + b * c[1][0] + cc * c[2][0] + d * c[3][0],
        a * c[0][1] + b * c[1][1] + cc * c[2][1] + d * c[3][1],
    ]
}

/// The unit normal of the curve at `t`.
pub fn normal(c: &[[f32; 2]; 4], t: f32) -> [f32; 2] {
    let t = t.clamp(0.0, 1.0);
    let u = 1.0 - t;
    let dx = 3.0 * u * u * (c[1][0] - c[0][0])
        + 6.0 * u * t * (c[2][0] - c[1][0])
        + 3.0 * t * t * (c[3][0] - c[2][0]);
    let dy = 3.0 * u * u * (c[1][1] - c[0][1])
        + 6.0 * u * t * (c[2][1] - c[1][1])
        + 3.0 * t * t * (c[3][1] - c[2][1]);
    let len = (dx * dx + dy * dy).sqrt().max(1e-4);
    [-dy / len, dx / len]
}

/// How far an unplaced chip row sits from the work area's left and bottom edges.
const CHIP_INSET: f32 = 48.0;

/// Every node's place, given the area top-level nodes sit in (`work`, in canvas points).
pub fn solve(doc: &Document, work: [f32; 4], live: &dyn Fn(&Value) -> Option<f32>) -> HashMap<NodeId, Geom> {
    let mut out: HashMap<NodeId, Geom> = HashMap::with_capacity(doc.nodes.len());
    // Chips that say nowhere line up along the bottom of the work area, in order: the one
    // decision a screen asks for sits where the studies put it.
    let mut row_x = work[0] + CHIP_INSET;
    // The bottom of what top-level blocks take so far, for blocks that say nowhere.
    let mut flow_y = work[1] + CHIP_INSET - FLOW_GAP;
    // What top-level blocks take so far, about: a block placed by share onto one of them moves
    // down below it, so words never land on words when the window is narrower than Iris thought.
    let mut taken: Vec<[f32; 4]> = Vec::new();
    // The last block flowed, when it was a loose option: the next one may stand beside it.
    let mut beside: Option<[f32; 4]> = None;
    for node in flow_order(doc) {
        if matches!(node.kind.as_str(), "say" | "decide" | "open")
            && node.id.parent().is_none()
            && !node.props.contains_key("at")
        {
            // A decision's words come from the queue, which layout doesn't see.
            let words = match node.kind.as_str() {
                "decide" => 26,
                _ => node.text.first().map_or(16, |t| t.chars().count()),
            } as f32;
            let w = words * 8.4 + 44.0;
            let y = work[1] + work[3] - CHIP_INSET - 36.0;
            out.insert(node.id.clone(), Geom::boxed([row_x, y, 0.0, 36.0]));
            row_x += w + 12.0;
            continue;
        }
        let parent = node
            .id
            .parent()
            .and_then(|p| out.get(&p).map(|g| g.rect))
            .unwrap_or(work);
        // A compare's options that say nowhere stand side by side in its width.
        if let Some(parent_id) = node.id.parent()
            && !node.props.contains_key("at")
            && let Some(compare) = doc.node(&parent_id).filter(|p| p.kind == "compare")
        {
            let siblings: Vec<_> = doc
                .nodes
                .iter()
                .filter(|n| n.id.parent().as_ref() == Some(&parent_id))
                .collect();
            let k = siblings.iter().position(|n| n.id == node.id).unwrap_or(0) as f32;
            let n = siblings.len().max(1) as f32;
            let delta_rows = siblings
                .iter()
                .map(|n| {
                    catalog::DELTAS
                        .iter()
                        .filter(|key| n.props.contains_key(**key))
                        .count()
                })
                .max()
                .unwrap_or(0);
            let width = if parent[2] > 0.0 { parent[2] } else { work[2] * 0.8 };
            let col = (width - COLUMN_GAP * (n - 1.0)) / n;
            let title = if compare.text.first().is_some_and(|s| !s.is_empty())
                || compare.props.contains_key("title")
            {
                36.0
            } else {
                0.0
            };
            out.insert(
                node.id.clone(),
                Geom {
                    delta_rows,
                    ..Geom::boxed([parent[0] + k * (col + COLUMN_GAP), parent[1] + title, col, 0.0])
                },
            );
            continue;
        }
        let mut geom = place(node, parent, &out, live);
        // A top-level block that says nowhere flows below what is already placed, in reading
        // order, rather than landing on the work area's corner over the title.
        if node.id.parent().is_none() {
            let ground = matches!(
                node.kind.as_str(),
                "strand" | "field" | "grains" | "group" | "path" | "line"
            );
            let flowed = !ground && !node.props.contains_key("at");
            if flowed {
                geom.rect[0] = work[0] + CHIP_INSET;
                geom.rect[1] = flow_y + FLOW_GAP;
                // Loose options one after another stand side by side, like a compare's.
                if super::loose_option(node)
                    && let Some(prev) = beside
                    && prev[0] + prev[2] + COLUMN_GAP + geom.rect[2] <= work[0] + work[2]
                {
                    geom.rect[0] = prev[0] + prev[2] + COLUMN_GAP;
                    geom.rect[1] = prev[1];
                }
            }
            // A strand that peels off another: where it leaves is what a drag on it previews, so
            // no block lands on that point.
            if node.kind == "strand"
                && matches!(node.props.get("from"), Some(Value::Ref(_)))
                && let Some(curve) = geom.curve
            {
                let [x, y] = curve[0];
                taken.push([
                    x - SPLIT_CLEAR,
                    y - SPLIT_CLEAR,
                    2.0 * SPLIT_CLEAR,
                    2.0 * SPLIT_CLEAR,
                ]);
            }
            // Placed by share (`at=6%,70%`), not hung on another block on purpose, or flowed.
            if flowed || (!ground && matches!(node.props.get("at"), Some(Value::Pair(_)))) {
                let h = estimated_height(doc, node, &geom, work);
                let w = estimated_width(node, &geom);
                clear_of(&taken, &mut geom, [w, h], work);
            }
            if !ground {
                beside = (flowed && super::loose_option(node)).then_some(geom.rect);
            }
            if !ground && geom.curve.is_none() {
                let h = estimated_height(doc, node, &geom, work);
                taken.push([geom.rect[0], geom.rect[1], estimated_width(node, &geom), h]);
                flow_y = flow_y.max(geom.rect[1] + h);
            }
        }
        out.insert(node.id.clone(), geom);
    }
    out
}

/// The order nodes are placed in: the document's, except that with a decision on the canvas,
/// loose body text (top-level, placed nowhere, not a title, nothing hung on it) flows after the
/// rest, so the decision stays in view under the title and the reasoning follows it.
fn flow_order(doc: &Document) -> Vec<&Node> {
    let decision = doc
        .nodes
        .iter()
        .any(|n| catalog::DECISIONS.contains(&n.kind.as_str()));
    let hung = |id: &NodeId| {
        doc.nodes.iter().any(|n| {
            n.props
                .values()
                .any(|v| matches!(v, Value::Ref(r) if r.node == *id))
        })
    };
    let later = |n: &Node| {
        decision
            && n.kind == "text"
            && n.id.parent().is_none()
            && !n.props.contains_key("at")
            && !matches!(n.props.get("style"), Some(Value::Word(w)) if w == "title" || w == "display")
            && !hung(&n.id)
    };
    let (rest, prose): (Vec<&Node>, Vec<&Node>) = doc.nodes.iter().partition(|n| !later(n));
    rest.into_iter().chain(prose).collect()
}

/// How far around the point a strand peels off another no block lands.
const SPLIT_CLEAR: f32 = 64.0;

/// Moves `geom` off any block in `taken` it would land on: below it, or beside it or above it
/// when below leaves the work area. Left where it was when nowhere is clear.
fn clear_of(taken: &[[f32; 4]], geom: &mut Geom, [w, h]: [f32; 2], work: [f32; 4]) {
    // Overlaps smaller than this are a pin's slack, not a collision.
    const SLACK: f32 = 4.0;
    let hit = |x: f32, y: f32| {
        taken.iter().find(|b| {
            x + w - SLACK > b[0] && b[0] + b[2] - SLACK > x && y + h - SLACK > b[1] && b[1] + b[3] - SLACK > y
        })
    };
    // Up and down only: a block's width is the most its words take, and they wrap.
    let inside = |y: f32| y >= work[1] && y + h <= work[1] + work[3];
    let [x, y] = [geom.rect[0], geom.rect[1]];
    let Some(&first) = hit(x, y) else { return };
    // Below, as far down as the blocks it meets go.
    let mut below = first[1] + first[3] + FLOW_GAP;
    for _ in 0..taken.len() {
        match hit(x, below) {
            Some(b) => below = b[1] + b[3] + FLOW_GAP,
            None => break,
        }
    }
    let beside = first[0] + first[2] + FLOW_GAP;
    let above = first[1] - FLOW_GAP - h;
    let fits_beside = beside + w.min(240.0) <= work[0] + work[2];
    let spot = [[x, below], [beside, y], [x, above]]
        .into_iter()
        .filter(|&[sx, _]| sx != beside || fits_beside)
        .find(|&[x, y]| inside(y) && hit(x, y).is_none());
    if let Some([x, y]) = spot {
        geom.rect[0] = x;
        geom.rect[1] = y;
    }
}

/// The gap above a block flowed below the ones placed before it.
const FLOW_GAP: f32 = 24.0;

/// About how wide a block draws: words size the small blocks, so their width is a most.
fn estimated_width(node: &Node, g: &Geom) -> f32 {
    let chars = |k: usize| node.text.get(k).map_or(0, |t| t.chars().count()) as f32;
    let words = match node.kind.as_str() {
        "metric" => Some((chars(0) * 7.5).max(80.0)),
        "tag" => Some(chars(0) * 8.0 + 32.0),
        "label" => Some(chars(0) * 7.5),
        "text" => Some(
            chars(0)
                * match node.props.get("style") {
                    Some(Value::Word(w)) if w == "title" || w == "display" => 13.0,
                    Some(Value::Word(w)) if w == "caption" || w == "label" => 7.0,
                    _ => 8.5,
                },
        ),
        _ => None,
    };
    match words {
        Some(w) if g.rect[2] > 0.0 => w.min(g.rect[2]),
        Some(w) => w,
        None => g.rect[2],
    }
    .max(1.0)
}

/// About how tall a block draws when its content decides: enough to flow the next one below it.
fn estimated_height(doc: &Document, node: &Node, g: &Geom, work: [f32; 4]) -> f32 {
    if g.rect[3] > 0.0 {
        return g.rect[3];
    }
    let chars: usize = node.text.iter().map(|t| t.chars().count()).sum();
    let lines = |per_line: f32, width: f32| (chars as f32 * per_line / width.max(160.0)).ceil().max(1.0);
    let width = if g.rect[2] > 0.0 { g.rect[2] } else { 420.0 };
    match node.kind.as_str() {
        "text" => {
            let (per, lh) = match node.props.get("style") {
                Some(Value::Word(w)) if w == "title" || w == "display" => (11.0, 30.0),
                Some(Value::Word(w)) if w == "caption" || w == "label" => (7.0, 18.0),
                _ => (8.5, 24.0),
            };
            lines(per, width) * lh
        }
        "label" => 46.0,
        "metric" => 62.0,
        "tag" => 30.0,
        "deadline" => 18.0 + lines(8.0, width) * 22.0,
        "waiting" | "calm" => 52.0,
        "decided" => match node.props.get("items") {
            Some(Value::List(items)) => items.len() as f32 * 20.0,
            _ => 20.0,
        },
        "option" => option_height(node, width),
        // Its title, and its tallest card at the width its columns get.
        "compare" => {
            let title = node.text.first().is_some_and(|s| !s.is_empty()) || node.props.contains_key("title");
            let cards: Vec<&Node> = doc
                .nodes
                .iter()
                .filter(|n| n.id.parent().as_ref() == Some(&node.id))
                .collect();
            let n = cards.len().max(1) as f32;
            let width = if g.rect[2] > 0.0 { g.rect[2] } else { work[2] * 0.8 };
            let col = (width - COLUMN_GAP * (n - 1.0)) / n;
            let tallest = cards.iter().map(|c| option_height(c, col)).fold(0.0, f32::max);
            let title = if title { 36.0 } else { 0.0 };
            title + tallest.max(140.0)
        }
        "whatif" => 200.0,
        _ => 40.0,
    }
}

/// An option card at `width`: its heading, a line for each line its changes take, its undo row
/// and its confirm (measured from the cards as drawn).
fn option_height(node: &Node, width: f32) -> f32 {
    let lines = |chars: usize, per: f32, room: f32| (chars as f32 * per / room.max(60.0)).ceil().max(1.0);
    let head = node
        .text
        .get(1)
        .or(node.text.first())
        .map_or(1.0, |t| lines(t.chars().count(), 7.6, width - 32.0));
    // A change's value wraps in the column right of its label.
    let rows: f32 = catalog::DELTAS
        .iter()
        .filter_map(|k| match node.props.get(*k) {
            Some(Value::Text(t)) => Some(lines(t.chars().count(), 7.0, width - 80.0)),
            Some(_) => Some(1.0),
            None => None,
        })
        .sum();
    132.0 + 24.0 * (head + rows)
}

/// The gap between a compare's columns.
const COLUMN_GAP: f32 = 20.0;

fn len(v: Option<&Value>, of: f32, live: &dyn Fn(&Value) -> Option<f32>) -> Option<f32> {
    match v? {
        Value::Pt(p) | Value::Num(p) => Some(*p),
        Value::Pct(p) => Some(p / 100.0 * of),
        other => live(other),
    }
}

fn point(
    v: Option<&Value>,
    parent: [f32; 4],
    known: &HashMap<NodeId, Geom>,
    live: &dyn Fn(&Value) -> Option<f32>,
) -> Option<[f32; 2]> {
    match v? {
        Value::Pair(p) => Some([
            parent[0] + len(Some(&p.0), parent[2], live).unwrap_or(0.0),
            parent[1] + len(Some(&p.1), parent[3], live).unwrap_or(0.0),
        ]),
        Value::Ref(r) => {
            let [x, y] = if let Some(g) = known.get(&r.node) {
                g.spot(r.spot)
            } else {
                let g = known.get(&r.node.parent()?)?;
                let (_, id) = r.node.as_str().rsplit_once('.')?;
                let [dx, dy] = g.graph.as_ref()?.named(id)?;
                [g.rect[0] + dx, g.rect[1] + dy]
            };
            Some([x + r.dx, y + r.dy])
        }
        _ => None,
    }
}

fn place(
    node: &Node,
    parent: [f32; 4],
    known: &HashMap<NodeId, Geom>,
    live: &dyn Fn(&Value) -> Option<f32>,
) -> Geom {
    let block = catalog::block(&node.kind);
    let (dw, dh) = block.map_or((0.0, 0.0), |b| b.size);
    if node.kind == "strand" {
        let from = point(node.props.get("from"), parent, known, live)
            .unwrap_or([parent[0], parent[1] + parent[3] * 0.6]);
        let to = point(node.props.get("to"), parent, known, live)
            .unwrap_or([parent[0] + parent[2], parent[1] + parent[3] * 0.3]);
        let curve = match point(node.props.get("bend"), parent, known, live) {
            // Through the bend: a quadratic lifted to a cubic.
            Some(b) => {
                let c = [
                    2.0 * b[0] - (from[0] + to[0]) / 2.0,
                    2.0 * b[1] - (from[1] + to[1]) / 2.0,
                ];
                [
                    from,
                    [
                        from[0] + 2.0 / 3.0 * (c[0] - from[0]),
                        from[1] + 2.0 / 3.0 * (c[1] - from[1]),
                    ],
                    [
                        to[0] + 2.0 / 3.0 * (c[0] - to[0]),
                        to[1] + 2.0 / 3.0 * (c[1] - to[1]),
                    ],
                    to,
                ]
            }
            // An S: level where it starts and where it ends, like a feed changing lanes.
            None => {
                let k = (to[0] - from[0]) * 0.45;
                [from, [from[0] + k, from[1]], [to[0] - k, to[1]], to]
            }
        };
        let xs = curve.iter().map(|p| p[0]);
        let ys = curve.iter().map(|p| p[1]);
        let (x0, x1) = xs.fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)));
        let (y0, y1) = ys.fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)));
        return Geom {
            curve: Some(curve),
            ..Geom::boxed([x0, y0, x1 - x0, y1 - y0])
        };
    }
    let w = len(node.props.get("w"), parent[2], live).unwrap_or(match node.kind.as_str() {
        // A chip sizes to its words; layout estimates them so a reference to its edge lands
        // where the chip ends (a decision's words come from the queue, so estimate those).
        "say" | "open" => node.text.first().map_or(16, |t| t.chars().count()) as f32 * 8.4 + 44.0,
        "decide" => 26.0 * 8.4 + 44.0,
        _ => dw,
    });
    let h = len(node.props.get("h"), parent[3], live).unwrap_or(dh);
    let at = point(node.props.get("at"), parent, known, live).unwrap_or([parent[0], parent[1]]);
    let default_pin = match node.props.get("at") {
        Some(Value::Ref(r)) if matches!(r.spot, Spot::Along(_)) => Pin::C,
        _ => Pin::Tl,
    };
    let pin = match node.props.get("pin") {
        Some(Value::Word(w)) => match w.as_str() {
            "t" => Pin::T,
            "tr" => Pin::Tr,
            "l" => Pin::L,
            "c" => Pin::C,
            "r" => Pin::R,
            "bl" => Pin::Bl,
            "b" => Pin::B,
            "br" => Pin::Br,
            _ => Pin::Tl,
        },
        _ => default_pin,
    };
    let (fx, fy) = pin_share(pin);
    // Words centred on their pin need a width to centre in: estimate it from the longest line.
    let w = if w == 0.0 && fx == 0.5 && matches!(node.kind.as_str(), "text" | "label") {
        let longest = node.text.iter().map(|t| t.chars().count()).max().unwrap_or(0) as f32;
        (longest * if node.kind == "label" { 8.6 } else { 9.0 }).min(parent[2])
    } else {
        w
    };
    // Content-sized blocks hang from their pin by an estimate of one line.
    let hh = if h > 0.0 { h } else { 24.0 };
    let ww = if w > 0.0 { w } else { 120.0 };
    let mut rect = [at[0] - ww * fx, at[1] - hh * fy, w, h];
    let ends = if node.kind == "line" && (node.props.contains_key("from") || node.props.contains_key("to")) {
        let [x, y, _, _] = rect;
        let a = point(node.props.get("from"), parent, known, live).unwrap_or([x, y + h / 2.]);
        let b = point(node.props.get("to"), parent, known, live).unwrap_or([x + w, y + h / 2.]);
        rect = [
            a[0].min(b[0]) - 1.,
            a[1].min(b[1]) - 1.,
            (a[0] - b[0]).abs() + 2.,
            (a[1] - b[1]).abs() + 2.,
        ];
        Some([a, b])
    } else {
        None
    };
    Geom {
        ends,
        rect,
        rim: (node.kind == "dial"
            || node.kind == "timeline" && (node.props.contains_key("from") || node.props.contains_key("to")))
        .then(|| Rim::new(node, rect)),
        curve: None,
        trace: if node.kind == "path" {
            Trace::new(node, w, h)
        } else {
            None
        },
        graph: (node.kind == "graph").then(|| Graph::new(node, w, h)),
        delta_rows: 0,
    }
}
