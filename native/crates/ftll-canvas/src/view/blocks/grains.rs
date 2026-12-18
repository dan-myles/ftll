//! A particle field placed by expressions.

use std::rc::Rc;

use ftll_design::theme::brand;
use ftll_protocol::canvas::Node;
use rune::{El, Shape, canvas_with, canvas_with_live};

use super::{tone, word};
use crate::expr::{Program, Vars, hash};
use crate::view::layout::Geom;
use crate::view::{Ctx, Motion};

pub(super) fn grains(cx: &Ctx<'_>, node: &Node, g: &Geom, m: &Motion) -> El {
    let th = cx.theme;
    let p = brand::palette(th);
    let ink = tone(th, p, word(node, "tone"), p.silver);
    let n = (cx
        .number(node.props.get("n"))
        .unwrap_or(1200.0)
        .clamp(0.0, ftll_protocol::canvas::MAX_BLOCK_GRAINS as f32)
        * cx.scale) as u32;
    let field = |name: &str| -> Option<Rc<Program>> { cx.program(node, name) };
    let (x, y, size, fade) = (field("x"), field("y"), field("size"), field("fade"));
    let nums = |name: &str| cx.number(node.props.get(name));
    let (cx_, cy_, cs, cf) = (nums("x"), nums("y"), nums("size"), nums("fade"));
    let live: Vec<Vec<f32>> = [&x, &y, &size, &fade]
        .iter()
        .map(|p| p.as_ref().map(|p| cx.values(&p.bindings)).unwrap_or_default())
        .collect();
    let clock = cx.clock.clone();
    let (since, rest, moving) = (m.since, m.rest_t, m.moving);
    let [gx, gy, gw, gh] = g.rect;
    let holes = cx.holes.clone();
    let paint = move |box_: [f32; 2], _scale: f32, mut shape: Shape| {
        let t = if moving {
            (clock.get() - since) as f32
        } else {
            rest
        };
        let (w, h) = (
            if gw > 0.0 { gw } else { box_[0] },
            if gh > 0.0 { gh } else { box_[1] },
        );
        for i in 0..n {
            let v = Vars {
                t,
                i: i as f32,
                n: n as f32,
                u: i as f32 / n.max(1) as f32,
                w,
                h,
            };
            let get = |p: &Option<Rc<Program>>, k: usize, c: Option<f32>, d: f32| match p {
                Some(p) => p.eval(&v, &live[k]),
                None => c.unwrap_or(d),
            };
            let fx = get(&x, 0, cx_, hash(i as f32, 0.0, 0.0));
            let fy = get(&y, 1, cy_, hash(i as f32, 1.0, 0.0));
            let s = get(&size, 2, cs, 1.4).clamp(0.2, 12.0);
            let a = get(&fade, 3, cf, 0.8).clamp(0.0, 1.0);
            if super::covered(&holes, [gx + fx * w, gy + fy * h]) {
                continue;
            }
            shape = shape.rect([fx * w - s / 2.0, fy * h - s / 2.0, s, s], ink.alpha(a));
        }
        shape
    };
    if moving {
        canvas_with_live(cx.clock.rev(), paint)
    } else {
        canvas_with(move |size, scale| paint(size, scale, Shape::new()))
    }
}
