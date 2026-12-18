use ftll_design::theme::brand;
use ftll_protocol::canvas::{Node, Value};
use rune::{El, LineCap, Path, Shape, canvas, canvas_with_live};

use super::{DRAW_SECONDS, tone, word};
use crate::expr::{Vars, ease};
use crate::view::{
    Ctx, Motion,
    layout::{Geom, bezier},
};

type Point = [f32; 2];

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Trace {
    paths: Vec<Vec<Point>>,
    length: f32,
}

fn distance(a: Point, b: Point) -> f32 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

struct Reader<'a>(&'a str);

impl Reader<'_> {
    fn space(&mut self) {
        self.0 = self
            .0
            .trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
    }

    fn number(&mut self) -> Option<f32> {
        self.space();
        let bytes = self.0.as_bytes();
        let mut end = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
        while bytes.get(end).is_some_and(|c| c.is_ascii_digit() || *c == b'.') {
            end += 1;
        }
        let v = self.0.get(..end)?.parse::<f32>().ok()?;
        self.0 = &self.0[end..];
        (-4.0..=4.0).contains(&v).then_some(v)
    }
}

impl Trace {
    pub(crate) fn new(node: &Node, w: f32, h: f32) -> Option<Self> {
        let mut input = Reader(match node.props.get("d") {
            Some(Value::Text(d)) => d,
            None => "M0 .8 C.32 .8 .68 .2 1 .2",
            _ => return None,
        });
        let mut paths: Vec<Vec<Point>> = Vec::new();
        // Keep every command. On long paths use fewer line segments per curve,
        // still fitting at most 512 points including moves and closes.
        let curves = input.0.bytes().filter(|v| matches!(v, b'Q' | b'C')).count();
        let steps = (1 + 384 / curves.max(1)).min(24);
        for _ in 0..128 {
            input.space();
            if input.0.is_empty() {
                break;
            }
            let op = input.0.as_bytes()[0];
            input.0 = input.0.get(1..)?;
            let mut point = || Some([input.number()? * w, input.number()? * h]);
            if op == b'M' {
                paths.push(vec![point()?]);
                continue;
            }
            let path = paths.last_mut()?;
            let a = *path.last()?;
            match op {
                b'L' => path.push(point()?),
                b'Z' => path.push(path[0]),
                b'Q' | b'C' => {
                    let b = point()?;
                    let c = point()?;
                    let curve = if op == b'Q' {
                        let control = |p: Point| [(p[0] + 2. * b[0]) / 3., (p[1] + 2. * b[1]) / 3.];
                        [a, control(a), control(c), c]
                    } else {
                        [a, b, c, point()?]
                    };
                    for i in 1..=steps {
                        path.push(bezier(&curve, i as f32 / steps as f32));
                    }
                }
                _ => return None,
            }
        }
        input.space();
        let length = paths
            .iter()
            .flat_map(|p| p.windows(2))
            .map(|v| distance(v[0], v[1]))
            .sum::<f32>();
        (input.0.is_empty() && length.is_finite() && length > 0.).then_some(Self { paths, length })
    }

    /// Same arc length as the trimmed stroke, including disjoint subpaths.
    pub(crate) fn anchor(&self, share: f32) -> Point {
        let mut remaining = share * self.length;
        for segment in self.paths.iter().flat_map(|p| p.windows(2)) {
            let a = segment[0];
            let b = segment[1];
            let len = distance(a, b);
            if remaining <= len && len > 0. {
                let u = remaining / len;
                return [a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u];
            }
            remaining -= len;
        }
        self.paths
            .iter()
            .rev()
            .find_map(|p| p.last().copied())
            .unwrap_or_default()
    }
}

pub(super) fn path(cx: &Ctx<'_>, node: &Node, g: &Geom, m: &Motion) -> Option<El> {
    let trace = g.trace.as_ref()?;
    let th = cx.theme;
    let p = brand::palette(th);
    let mut path = Path::new();
    for points in &trace.paths {
        path = path.move_to(points[0]);
        for &pt in &points[1..] {
            path = path.line_to(pt);
        }
        if points.first() == points.last() {
            path = path.close();
        }
    }
    let mut shape = Shape::new();
    if let Some(fill) = word(node, "fill") {
        shape = shape.fill_path(&path, tone(th, p, Some(fill), p.silver));
    }
    if word(node, "line").is_some() || word(node, "fill").is_none() {
        let weight = cx.number(node.props.get("weight")).unwrap_or(2.).clamp(0.25, 32.);
        let ink = tone(th, p, word(node, "line").or_else(|| word(node, "tone")), p.silver);
        shape = shape.stroke_path(&path, weight, LineCap::Round, ink);
    }
    let trim = cx.program(node, "trim");
    let live = trim
        .as_ref()
        .map(|program| cx.values(&program.bindings))
        .unwrap_or_default();
    let end = if trim.is_some() {
        1.
    } else {
        cx.number(node.props.get("trim")).unwrap_or(1.)
    };
    let [_, _, w, h] = g.rect;
    let draw = m.entering && m.moving && word(node, "enter").is_none_or(|v| v == "draw");
    let paint = move |t: f32| {
        let end = trim.as_ref().map_or(end, |p| {
            p.eval(
                &Vars {
                    t,
                    w,
                    h,
                    ..Vars::default()
                },
                &live,
            )
        });
        let reveal = if draw {
            ease(1, (t / DRAW_SECONDS).clamp(0., 1.))
        } else {
            1.
        };
        shape.drawn(end.clamp(0., 1.) * reveal)
    };
    Some(if m.moving {
        let clock = cx.clock.clone();
        let since = m.since;
        canvas_with_live(cx.clock.rev(), move |_, _, _| paint((clock.get() - since) as f32))
    } else {
        canvas(paint(m.rest_t))
    })
}
