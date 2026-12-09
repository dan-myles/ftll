//! The rendered-tree lint: what one frame actually drew, read from `Runtime::elements()`.

use std::fmt;

use rune::{Color, ElementInfo, ResolvedTextStyle, TextStyle};

use crate::theme::glass::Surface;
use crate::theme::{Theme, blur, over, radius, text};

/// DESIGN.md section 7.2 rule 2: at most three persistent blurred surfaces and one transient.
pub const MAX_PERSISTENT_BLURS: usize = 3;
pub const MAX_TRANSIENT_BLURS: usize = 1;
/// At most this many elements carry a loop.
pub const MAX_LOOPS: usize = 6;
/// No blurred surface spans this share of the window or more.
pub const MAX_BLUR_SPAN: f32 = 0.5;

/// Radii a frame may draw besides the scale: concentric insets of it (a chip's 7, a palette
/// item's 10, a board card's 11, the tab trough's 12), the onboarding card, and zero.
pub const CONCENTRIC: [f32; 5] = [
    radius::CHIP + 1.0,
    radius::CONTROL + 1.0,
    radius::BOARD_CARD,
    radius::CONTROL + 3.0,
    radius::ONBOARDING,
];

#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub path: String,
    pub what: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.path, self.what)
    }
}

/// A blurred element's class: what `theme::glass` tagged it, or rune-kit's own popup surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Blurred {
    Persistent,
    Transient,
    Stray,
}

fn classify(e: &ElementInfo) -> Blurred {
    match (Surface::of(e), e.backdrop_blur) {
        (Some(Surface::Bar), b) if near(b, blur::BAR) => Blurred::Persistent,
        (Some(Surface::Toast), b) if near(b, blur::BAR) => Blurred::Transient,
        (Some(Surface::Float), b) if near(b, blur::FLOAT) => Blurred::Transient,
        (None, b) if near(b, blur::FLOAT) => Blurred::Transient,
        _ => Blurred::Stray,
    }
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

/// Everything wrong with one frame of `elements`, drawn with `th` in a `viewport` window. A
/// `specimen` is a component shown alone, not a window, so the blurred-area cap doesn't apply.
/// Elements playing an exit are checked too: a fading ancestor, an element blur and the blur
/// budget hold on those frames as much as on any other, since exiting glass still blurs until
/// it is gone.
pub fn lint(th: &Theme, elements: &[ElementInfo], viewport: (f32, f32), specimen: bool) -> Vec<Problem> {
    let palette = Palette::new(th);
    let mut out = Vec::new();
    let mut problem = |e: &ElementInfo, what: String| {
        out.push(Problem {
            path: e.path.clone(),
            what,
        })
    };
    let shown = |e: &&ElementInfo| e.opacity > 0.0 && e.visible[2] > 0.0 && e.visible[3] > 0.0;
    let fading_ancestor = |e: &ElementInfo| {
        std::iter::successors(e.parent, |&i| elements.get(i).and_then(|p| p.parent))
            .filter_map(|i| elements.get(i))
            .find(|a| a.opacity < 0.999 || a.layer_opacity < 0.999)
    };
    for e in elements.iter().filter(shown) {
        if e.blur > 0.0 {
            problem(
                e,
                format!(
                    "blurs its own content ({} pt): El::blur and Transition::blur are banned",
                    e.blur
                ),
            );
        }
        if e.backdrop_blur > 0.0 {
            if let Some(a) = fading_ancestor(e) {
                problem(
                    e,
                    format!(
                        "blurs inside the fading ancestor {}, so it loses its backdrop",
                        a.path
                    ),
                );
            }
            if classify(e) == Blurred::Stray {
                problem(
                    e,
                    format!("blurs at {} outside the bar and float glass", e.backdrop_blur),
                );
            }
            let span = e.visible[2] * e.visible[3] / (viewport.0 * viewport.1);
            if span >= MAX_BLUR_SPAN {
                problem(
                    e,
                    format!(
                        "blurs {:.0}% of the window; glass floats, it never fills it",
                        span * 100.0
                    ),
                );
            }
        }
        if e.exiting {
            continue;
        }
        if Surface::of(e) == Some(Surface::Card) && !e.moving && (e.fill.a < 0.999 || e.opacity < 0.999) {
            problem(e, "is a content card drawn translucent; cards are opaque".into());
        }
        if th.blur
            && e.backdrop_blur == 0.0
            && near_rgb(e.fill, th.float)
            && (e.fill.a - th.float.a).abs() < 0.01
            && Surface::of(e).is_none()
        {
            problem(
                e,
                "has the float tint but no blur, so what's beneath shows through sharp".into(),
            );
        }
        if e.fill.a > 0.0 && !palette.allows(e.fill) {
            problem(e, format!("fill {} is not a theme colour", hex(e.fill)));
        }
        if let Some(c) = e
            .text_color
            .filter(|c| c.a > 0.0 && e.text.as_deref().is_some_and(|t| !t.trim().is_empty()))
            && !palette.allows(c)
        {
            problem(e, format!("text colour {} is not a theme colour", hex(c)));
        }
        if let Some(style) = e
            .text_style
            .as_ref()
            .filter(|_| e.text.as_deref().is_some_and(|t| !t.trim().is_empty()))
            && !text::SIZES
                .iter()
                .any(|&size| (size * th.text_scale - style.size).abs() < 0.05)
        {
            problem(e, format!("text size {} is off the type scale", style.size));
        }
        if !radius_allowed(e) {
            problem(e, format!("radius {} is off the scale", e.radius));
        }
    }
    let drawn: Vec<&ElementInfo> = elements.iter().filter(shown).collect();
    let of = |class| {
        drawn
            .iter()
            .filter(|e| e.backdrop_blur > 0.0 && classify(e) == class)
            .collect::<Vec<_>>()
    };
    let (persistent, transient) = (of(Blurred::Persistent), of(Blurred::Transient));
    let mut tally = |what: String| {
        out.push(Problem {
            path: "frame".into(),
            what,
        })
    };
    if persistent.len() > MAX_PERSISTENT_BLURS {
        tally(format!(
            "{} persistent surfaces blur, more than {MAX_PERSISTENT_BLURS}",
            persistent.len()
        ));
    }
    if transient.len() > MAX_TRANSIENT_BLURS {
        tally(format!(
            "{} transient surfaces blur at once, more than {MAX_TRANSIENT_BLURS}",
            transient.len()
        ));
    }
    let loops = drawn
        .iter()
        .filter(|e| !e.exiting && e.loop_phase.is_some())
        .count();
    if loops > MAX_LOOPS {
        tally(format!("{loops} elements loop, more than {MAX_LOOPS}"));
    }
    let area: f32 = persistent.iter().map(|e| e.visible[2] * e.visible[3]).sum();
    let cap = blur::PERSISTENT_SHARE * viewport.0 * viewport.1;
    if !specimen && area > cap {
        tally(format!(
            "persistent blur covers {:.1}% of the {}x{} window, more than {:.0}%",
            area / (viewport.0 * viewport.1) * 100.0,
            viewport.0,
            viewport.1,
            blur::PERSISTENT_SHARE * 100.0
        ));
    }
    out
}

fn near_rgb(a: Color, b: Color) -> bool {
    let close = |x: f32, y: f32| (x - y).abs() <= 2.5 / 255.0;
    close(a.r, b.r) && close(a.g, b.g) && close(a.b, b.b)
}

fn radius_allowed(e: &ElementInfo) -> bool {
    let r = e.radius;
    let near = |x: f32| (r - x).abs() < 0.01;
    let round = 2.0 * r + 0.01 >= e.rect[2].min(e.rect[3]);
    near(0.0) || round || radius::SCALE.iter().any(|&s| near(s)) || CONCENTRIC.iter().any(|&s| near(s))
}

struct Palette {
    roles: Vec<Color>,
    composites: Vec<Color>,
}

impl Palette {
    fn new(th: &Theme) -> Palette {
        let roles: Vec<Color> = th.roles().into_iter().map(|(_, c)| c).collect();
        let composites = roles
            .iter()
            .flat_map(|a| roles.iter().map(move |b| over(*a, *b)))
            .collect();
        Palette { roles, composites }
    }

    fn allows(&self, c: Color) -> bool {
        let close = |a: f32, b: f32| (a - b).abs() <= 2.5 / 255.0;
        let same_hue = |r: &Color| close(r.r, c.r) && close(r.g, c.g) && close(r.b, c.b);
        self.roles.iter().any(same_hue) || self.composites.iter().any(|k| same_hue(k) && close(k.a, c.a))
    }
}

fn hex(c: Color) -> String {
    c.hex()
}

const CONTROL_ROLES: [&str; 8] = [
    "button", "textbox", "link", "tab", "option", "menuitem", "radio", "checkbox",
];

/// The narrowest a line of `style` may be cut to and still say something: one average glyph
/// and an ellipsis.
pub fn min_readable(style: &ResolvedTextStyle) -> f32 {
    rune::text::measure("n…", &[], TextStyle::new(style.size, style.weight), None).0
}

/// Text and controls a frame hides or cuts, whatever the cause: no room at all, cut narrower
/// than [`min_readable`], clipped by an ancestor or the window without being meant to truncate,
/// drawing past its own box, or spilling out of the surface it sits on. Along an axis a scroll
/// area scrolls, its content may leave the view, wholly or in part; along the other axis it is
/// held like any other, so content clipped away across a scroll is caught.
pub fn layout(elements: &[ElementInfo], viewport: (f32, f32)) -> Vec<Problem> {
    let mut out = Vec::new();
    let ancestors = |e: &ElementInfo| {
        std::iter::successors(e.parent, |&i| elements.get(i).and_then(|p| p.parent))
            .filter_map(|i| elements.get(i))
    };
    let scrolls = |e: &ElementInfo, until: Option<&ElementInfo>| {
        let mut axes = [false, false];
        for a in ancestors(e) {
            axes = [axes[0] || a.scroll_axes[0], axes[1] || a.scroll_axes[1]];
            if until.is_some_and(|u| std::ptr::eq(u, a)) {
                break;
            }
        }
        axes
    };
    for e in elements.iter().filter(|e| !e.exiting && e.opacity > 0.01) {
        let has_text = e.text.as_deref().is_some_and(|t| !t.trim().is_empty());
        if !has_text && !CONTROL_ROLES.contains(&e.role) {
            continue;
        }
        let what = e.text.clone().or_else(|| e.label.clone()).unwrap_or_default();
        let mut problem = |p: String| {
            out.push(Problem {
                path: e.path.clone(),
                what: format!("{what:?} {p}"),
            })
        };
        let [sx, sy] = scrolls(e, None);
        let [_, _, vw, vh] = e.visible;
        if e.rect[2] < 1.0 || e.rect[3] < 1.0 {
            problem(format!("has no room: rect {:?}", e.rect));
            continue;
        }
        let clip = ancestors(e)
            .filter(|a| a.clips)
            .fold([f32::MIN, f32::MIN, f32::MAX, f32::MAX], |c, a| {
                let v = a.visible;
                [
                    c[0].max(v[0]),
                    c[1].max(v[1]),
                    c[2].min(v[0] + v[2]),
                    c[3].min(v[1] + v[3]),
                ]
            });
        let left = |axis: usize| {
            let (start, end) = (e.rect[axis], e.rect[axis] + e.rect[axis + 2]);
            (clip[axis + 2].min(end) - clip[axis].max(start)).max(0.0)
        };
        let (left_x, left_y) = (left(0), left(1));
        if left_x < 1.0 || left_y < 1.0 {
            if (left_x < 1.0 && !sx) || (left_y < 1.0 && !sy) {
                problem(format!(
                    "is clipped away across its scroll: rect {:?}, {left_x:.1} by {left_y:.1} pt left",
                    e.rect
                ));
            }
            continue;
        }
        let room = e.rect[2] - e.inset[0] - e.inset[2];
        let drawn = e.text_size.filter(|_| has_text).map_or(0.0, |t| t[0]);
        let cut = e.text_cut || drawn > room + 0.5 || vw < e.rect[2] - 0.5;
        if has_text
            && cut
            && let Some(style) = &e.text_style
            && vw.min(room) < min_readable(style) - 0.5
        {
            problem(format!(
                "is cut to {:.1} pt, narrower than one glyph and an ellipsis ({:.1} pt)",
                vw.min(room),
                min_readable(style)
            ));
        }
        if has_text && !e.truncate && !e.wrap && drawn > room + 0.5 {
            problem(format!("draws {drawn:.1} pt of text in {room:.1} pt"));
        }
        let cut_x = vw < e.rect[2] - 0.5 && !sx;
        let cut_y = vh < e.rect[3] - 0.5 && !sy;
        if (cut_x || cut_y) && !e.truncate {
            problem(format!("is clipped: rect {:?}, visible {:?}", e.rect, e.visible));
        }
        let outside_x = !sx && (e.rect[0] < -0.5 || e.rect[0] + e.rect[2] > viewport.0 + 0.5);
        let outside_y = !sy && (e.rect[1] < -0.5 || e.rect[1] + e.rect[3] > viewport.1 + 0.5);
        if (outside_x || outside_y) && !e.truncate {
            problem(format!(
                "runs out of the {}x{} window: {:?}",
                viewport.0, viewport.1, e.rect
            ));
        }
        if let Some(surface) = ancestors(e).find(|a| a.fill.a > 0.0 && a.radius > 0.0) {
            let [mx, my] = scrolls(e, Some(surface));
            let s = surface.rect;
            let r = e.rect;
            let right = r[0]
                + r[2].max(if e.truncate {
                    0.0
                } else {
                    drawn + e.inset[0] + e.inset[2]
                });
            let spills_x = !mx && (r[0] < s[0] - 1.0 || right > s[0] + s[2] + 1.0);
            let spills_y = !my && (r[1] < s[1] - 1.0 || r[1] + r[3] > s[1] + s[3] + 1.0);
            if spills_x || spills_y {
                problem(format!(
                    "spills out of its surface {}: {:?} in {:?}",
                    surface.path, r, s
                ));
            }
        }
    }
    out
}
