use std::collections::{HashMap, VecDeque};
use std::f32::consts::{FRAC_PI_2, TAU};

use ftll_design::theme::brand;
use ftll_protocol::canvas::{Node, Value};
use rune::{El, LineCap, Path, Shape, canvas};

use super::{dial::captions, tone, word};
use crate::view::{Ctx, layout::Geom};

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Graph {
    ids: HashMap<String, usize>,
    names: Vec<String>,
    radial: bool,
    points: Vec<[f32; 2]>,
    links: Vec<(usize, usize)>,
}

fn items<'a>(node: &'a Node, name: &str) -> impl Iterator<Item = &'a str> {
    let items = match node.props.get(name) {
        Some(Value::List(items)) => items.as_slice(),
        _ => &[],
    };
    items.iter().filter_map(|v| match v {
        Value::Text(s) => Some(s.as_str()),
        _ => None,
    })
}

impl Graph {
    pub(crate) fn new(node: &Node, w: f32, h: f32) -> Self {
        let mut lookup = HashMap::new();
        let mut names = Vec::new();
        for item in items(node, "nodes").take(64) {
            let (id, label) = item.split_once(':').unwrap_or((item, item));
            if !id.is_empty() && !lookup.contains_key(id) {
                lookup.insert(id.to_owned(), names.len());
                names.push(label.to_owned());
            }
        }
        let mut links = Vec::new();
        if names.is_empty() && !node.props.contains_key("nodes") {
            names.resize(4, String::new());
            links.extend([(0, 1), (0, 2), (0, 3)]);
        } else {
            for link in items(node, "edges").take(128) {
                let Some((a, b)) = link.split_once('>') else {
                    continue;
                };
                if let (Some(&a), Some(&b)) = (lookup.get(a), lookup.get(b))
                    && a != b
                {
                    links.push((a, b));
                }
            }
        }
        let n = names.len();
        let mut incoming = vec![0; n];
        let mut children = vec![Vec::new(); n];
        for &(a, b) in &links {
            incoming[b] += 1;
            children[a].push(b);
        }
        let mut roots: VecDeque<_> = (0..n).filter(|&i| incoming[i] == 0).collect();
        let mut level = vec![0usize; n];
        while let Some(i) = roots.pop_front() {
            for &j in &children[i] {
                level[j] = level[j].max(level[i] + 1);
                incoming[j] -= 1;
                if incoming[j] == 0 {
                    roots.push_back(j);
                }
            }
        }
        let mut sizes = vec![0; n];
        for &l in &level {
            sizes[l] += 1;
        }
        let mut slots = vec![0; n];
        let last = level.iter().copied().max().unwrap_or(0);
        let layout = word(node, "layout");
        let radial = layout == Some("radial") || incoming.iter().any(|&v| v != 0);
        let points = level
            .into_iter()
            .enumerate()
            .map(|(i, l)| {
                let along = if last == 0 { 0.5 } else { l as f32 / last as f32 };
                let cross = (slots[l] as f32 + 0.5) / sizes[l] as f32;
                slots[l] += 1;
                let [u, v] = if n == 1 {
                    [0.5, 0.5]
                } else if radial {
                    let angle = TAU * i as f32 / n as f32 - FRAC_PI_2;
                    [0.5 + 0.45 * angle.cos(), 0.5 + 0.49 * angle.sin()]
                } else if layout == Some("flow") {
                    [along, cross]
                } else {
                    [cross, along]
                };
                let margin = (w * 0.12).min(60.);
                let top = (h * 0.1).min(20.);
                [margin + (w - 2. * margin) * u, top + (h - 3. * top) * v]
            })
            .collect();
        Self {
            ids: lookup,
            names,
            radial,
            points,
            links,
        }
    }

    pub(crate) fn named(&self, id: &str) -> Option<[f32; 2]> {
        self.points.get(*self.ids.get(id)?).copied()
    }

    pub(crate) fn anchor(&self, t: f32) -> Option<[f32; 2]> {
        let i = (self.points.len().saturating_sub(1) as f32 * t).round() as usize;
        self.points.get(i).copied()
    }
}

pub(super) fn graph(cx: &Ctx<'_>, node: &Node, g: &Geom) -> Option<El> {
    let graph = g.graph.as_ref()?;
    let [_, _, w, h] = g.rect;
    let p = brand::palette(cx.theme);
    let ink = tone(cx.theme, p, word(node, "tone"), p.copper);
    let mut shape = Shape::new();
    let mut labels = Vec::new();
    let layout = if graph.radial {
        Some("radial")
    } else {
        word(node, "layout")
    };
    for &(a, b) in &graph.links {
        let start = graph.points[a];
        let end = graph.points[b];
        let [x, y] = start;
        let [u, v] = end;
        let mx = (x + u) * 0.5;
        let my = (y + v) * 0.5;
        let (c, d) = match layout {
            Some("flow") => ([mx, y], [mx, v]),
            Some("radial") => ([mx, my], [mx, my]),
            _ => ([x, my], [u, my]),
        };
        let path = Path::new().move_to(start).cubic_to(c, d, end);
        shape = shape.stroke_path(&path, 1.25, LineCap::Round, p.silver.alpha(0.72));
        let angle = (v - d[1]).atan2(u - d[0]);
        if (u - x).hypot(v - y) > 35. {
            let (s, c) = angle.sin_cos();
            let tip = [u - c * 9., v - s * 9.];
            shape = shape.fill(
                [
                    tip,
                    [u - c * 15. + s * 3., v - s * 15. - c * 3.],
                    [u - c * 15. - s * 3., v - s * 15. + c * 3.],
                ],
                p.silver,
            );
        }
    }
    for (i, (&[x, y], label)) in graph.points.iter().zip(&graph.names).enumerate() {
        let color = if i == 0 { ink } else { p.silver };
        shape = shape
            .rounded_rect([x - 8., y - 8., 16., 16.], 8., p.background)
            .rounded_rect([x - 6., y - 6., 12., 12.], 6., color)
            .rounded_rect([x - 4., y - 4., 8., 8.], 4., p.background);
        if i == 0 {
            shape = shape.rounded_rect([x - 2.5, y - 2.5, 5., 5.], 2.5, ink);
        }
        if !label.is_empty() {
            let point = if layout == Some("flow") {
                [x, y + 20.]
            } else {
                [x, y + if y < h * 0.5 { -18. } else { 18. }]
            };
            labels.push((point, label.as_str(), p.foreground));
        }
    }
    Some(captions(cx, canvas(shape), [w, h], labels))
}
