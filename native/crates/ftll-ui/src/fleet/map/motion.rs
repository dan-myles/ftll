//! Keep a moving node and its link on the same curve. Only a change in the ring's
//! membership or order starts a spring. Traffic uses the live canvas between samples.

use std::collections::{BTreeMap, BTreeSet};
use std::f32::consts::{FRAC_PI_4, PI, TAU};

use super::{Node, PULSE, Peer, Placed};
use crate::theme::motion::GLIDE;

#[derive(Debug, Clone, Default)]
pub(super) struct Ring {
    pub dirty: bool,
    pub viewer: bool,
    pub order: Vec<Node>,
    pub online: BTreeSet<Peer>,
    offsets: BTreeMap<Node, f32>,
    start: f64,
    remaining: f32,
}

fn angle(i: usize, n: usize) -> f32 {
    (i as f32 + 0.5) / n as f32 * TAU - FRAC_PI_4
}

impl Ring {
    pub fn at(&self, node: &Node, i: usize, n: usize) -> f32 {
        angle(i, n) + self.offsets.get(node).copied().unwrap_or_default() * self.remaining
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
                let delta = before.get(node)? - angle(i, order.len());
                let shortest = (delta + PI).rem_euclid(TAU) - PI;
                (shortest.abs() > f32::EPSILON).then(|| (node.clone(), shortest))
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
