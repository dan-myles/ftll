//! Keep a moving node and its link on the same curve. Only a change in the ring's
//! membership or order starts a spring. Traffic uses the live canvas between samples.

use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::{FRAC_PI_4, TAU};

use super::{Node, PULSE, Peer, Placed};
use crate::theme::motion::GLIDE;

#[derive(Debug, Clone, Default)]
pub(super) struct Ring {
    pub dirty: bool,
    pub viewer: bool,
    pub order: Vec<Node>,
    pub online: BTreeSet<Peer>,
    offsets: BTreeMap<Node, [f32; 2]>,
    start: f64,
    remaining: f32,
}

/// Unit coordinates keep the same path if the window changes size mid-glide.
fn position(i: usize, n: usize) -> [f32; 2] {
    if n == 1 {
        return [0.93, -0.7];
    }
    if n == 2 {
        return [[-0.93, -0.65], [0.93, 0.72]][i];
    }
    if n == 3 {
        return [[-0.82, -0.65], [0.82, -0.65], [-0.77, 0.75]][i];
    }
    // Paper places four peers around the Construct in two staggered rows.
    if n == 4 {
        return [[-0.67, -0.76], [-0.74, 0.88], [0.63, -0.77], [0.71, 0.77]][i];
    }
    // Keep the top and bottom centre clear for the Construct and its label.
    // For a fifth peer, spread two on the left and three on the right.
    // A sixth takes the top left without sending the others across the hub.
    if n == 5 {
        return [
            [0.78, -0.84],
            [-0.86, -0.54],
            [-0.82, 0.8],
            [0.82, 0.93],
            [0.93, 0.],
        ][i];
    }
    if n == 6 {
        return [
            [-0.82, -0.93],
            [0.82, -0.93],
            [-0.93, 0.],
            [-0.82, 0.93],
            [0.82, 0.93],
            [0.93, 0.],
        ][i];
    }
    let angle = (i as f32 + 0.5) / n as f32 * TAU - FRAC_PI_4;
    [angle.cos(), angle.sin()]
}

impl Ring {
    /// Take the chord. Following the ellipse around its widest point would
    /// pull the card away from its new position before moving it toward it.
    pub fn at(&self, node: &Node, i: usize, n: usize) -> [f32; 2] {
        let [x, y] = position(i, n);
        let [dx, dy] = self.offsets.get(node).copied().unwrap_or_default();
        [x + dx * self.remaining, y + dy * self.remaining]
    }

    pub fn arrange(&mut self, nodes: Vec<Placed>, now: f64) {
        // The fleet and traffic arrive separately. A departed or offline machine
        // can still have a nonzero rate in the last sample.
        self.online = nodes
            .iter()
            .filter(|p| p.online)
            .filter_map(|p| p.node.peer())
            .collect();
        let order: Vec<_> = nodes.into_iter().skip(1).map(|p| p.node).collect();
        self.dirty = false;
        if self.order == order {
            return;
        }
        let before: BTreeMap<_, _> = self
            .order
            .iter()
            .enumerate()
            .map(|(i, node)| (node, self.at(node, i, self.order.len())))
            .collect();
        self.offsets = order
            .iter()
            .enumerate()
            .filter_map(|(i, node)| {
                let &[x, y] = before.get(node)?;
                let [u, v] = position(i, order.len());
                (x != u || y != v).then(|| (node.clone(), [x - u, y - v]))
            })
            .collect();
        self.order = order;
        self.start = now;
        self.remaining = 1.0;
    }

    /// Return true on the last step too, to paint the exact destination.
    pub fn step(&mut self, now: f64) -> bool {
        if self.offsets.is_empty() {
            return false;
        }
        self.remaining = GLIDE.sample(1.0, 0.0, 0.0, (now - self.start) as f32).0;
        if self.remaining < 0.0001 {
            self.offsets.clear();
        }
        true
    }
}

/// Fraction of the inspector's width reserved on the stage. The camera can
/// still pan and zoom independently, even while the inspector opens.
#[derive(Debug, Clone, Default)]
pub(super) struct Fit {
    pub fraction: f32,
    from: f32,
    to: f32,
    start: f64,
}

impl Fit {
    pub fn step(&mut self, open: bool, now: f64, instant: bool) -> bool {
        let to = if open { 1.0 } else { 0.0 };
        if to != self.to {
            self.from = self.fraction;
            self.to = to;
            self.start = now;
        }
        if self.fraction == to {
            return false;
        }
        let x = GLIDE.sample(self.from, 0.0, to, (now - self.start) as f32).0;
        self.fraction = if instant || (x - to).abs() < 0.0001 { to } else { x };
        true
    }
}

/// One direction of one traffic kind. A sample changes speed from the current
/// position along the link, so a burst or a zoom never reverses the dots.
/// A quiet lane takes six pulse lengths to cross. The busiest takes two.
#[derive(Clone, Copy, Debug)]
pub(super) struct Travel {
    pub bytes: u64,
    pub count: usize,
    speed: f64,
    at: f64,
    distance: f64,
}

impl Travel {
    pub fn sample(previous: Option<&Self>, bytes: u64, now: f64) -> Self {
        let power = (bytes as f64 / 2048.0).log2().clamp(0.0, 16.0);
        Self {
            bytes,
            count: (power * 1.1 + 1.0) as usize,
            speed: if bytes == 0 {
                0.0
            } else {
                (1.0 + power / 8.0) / (6.0 * PULSE)
            },
            at: now,
            distance: previous.map_or(0.0, |old| old.distance(now).fract()),
        }
    }

    pub fn distance(&self, now: f64) -> f64 {
        self.distance + (now - self.at) * self.speed
    }
}
