//! The particle strand.

use ftll_design::theme::brand;
use ftll_protocol::canvas::Node;
use rune::{El, Shape, canvas_with, canvas_with_live};

use super::{tone, word};
use crate::expr::{Vars, hash};
use crate::view::layout::{Geom, bezier, normal};
use crate::view::{Ctx, Motion};

/// A strand: grains in lanes along its curve, flowing at `flow` shares a second, drawn in along
/// its length as it enters. Painted on one live canvas across the whole stage, so moving grains
/// repaint without rebuilding the view.
pub(super) fn strand(cx: &Ctx<'_>, node: &Node, g: &Geom, m: &Motion) -> El {
    let th = cx.theme;
    let p = brand::palette(th);
    let ink = tone(th, p, word(node, "tone"), p.silver);
    let num = |name: &str, d: f32| cx.number(node.props.get(name)).unwrap_or(d);
    let lanes = num("lanes", 4.0).clamp(1.0, 16.0) as u32;
    let spread = num("spread", 10.0).clamp(0.0, 80.0);
    let n = (num("n", 600.0).clamp(0.0, ftll_protocol::canvas::MAX_BLOCK_GRAINS as f32) * cx.scale) as u32;
    let flow = num("flow", 1.0).clamp(-super::MAX_FLOW, super::MAX_FLOW) * super::FLOW_UNIT;
    let holes = cx.holes.clone();
    let wobble = cx.program(node, "wobble");
    let live = wobble
        .as_ref()
        .map(|w| cx.values(&w.bindings))
        .unwrap_or_default();
    let curve = g.curve.unwrap_or_default();
    // Only a strand that moves draws itself in; one held still (Reduce Motion) is whole.
    let draw = m.entering && m.moving && word(node, "enter").is_none_or(|e| e == "draw");
    let since = m.since;
    let clock = cx.clock.clone();
    let rest = m.rest_t;
    let moving = m.moving;
    let paint = move |_size: [f32; 2], _scale: f32, mut shape: Shape| {
        let t = if moving {
            (clock.get() - since) as f32
        } else {
            rest
        };
        let reveal = if draw {
            crate::expr::ease(1, (t / DRAW_SECONDS).min(1.0))
        } else {
            1.0
        };
        let per = n.div_ceil(lanes.max(1)).max(1);
        for lane in 0..lanes {
            let offset = (lane as f32 - (lanes as f32 - 1.0) / 2.0) * spread;
            for k in 0..per {
                let i = lane * per + k;
                if i >= n {
                    break;
                }
                let base = k.reverse_bits() as f32 / 4_294_967_296.0;
                if base > reveal {
                    continue;
                }
                let s = (base + flow * t).rem_euclid(1.0);
                let jitter = (hash(i as f32, lane as f32, 1.0) - 0.5) * spread * 0.22;
                let side = match &wobble {
                    Some(w) => w.eval(
                        &Vars {
                            t,
                            i: i as f32,
                            n: n as f32,
                            u: s,
                            w: 0.0,
                            h: 0.0,
                        },
                        &live,
                    ),
                    None => 0.0,
                };
                let at = bezier(&curve, s);
                let nn = normal(&curve, s);
                let d = offset + jitter + side;
                let p = [at[0] + nn[0] * d, at[1] + nn[1] * d];
                if super::covered(&holes, p) {
                    continue;
                }
                let size = 1.0 + hash(i as f32, 2.0, lane as f32) * 0.9;
                let alpha = 0.35 + hash(i as f32, 3.0, 0.0) * 0.6;
                shape = shape.rect(
                    [p[0] - size / 2.0, p[1] - size / 2.0, size, size],
                    ink.alpha(alpha),
                );
            }
        }
        shape
    };
    let e = if moving {
        canvas_with_live(cx.clock.rev(), paint)
    } else {
        canvas_with(move |size, scale| paint(size, scale, Shape::new()))
    };
    e.absolute(0.0, 0.0).w(cx.size[0]).h(cx.size[1])
}

/// How long a strand takes to draw in along its length, in seconds.
pub const DRAW_SECONDS: f32 = 1.2;
