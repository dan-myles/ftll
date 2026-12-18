//! The rendered-tree lint: what one frame actually drew, read from `Runtime::elements()`.

use std::fmt;

use rune::{Color, ElementInfo, ResolvedTextStyle, TextStyle};

use crate::theme::dither::{MAP_STAGE, TRACE, TRACE_HOLE, TRACE_MAP, TRACE_ONBOARDING};
use crate::theme::glass::{self, Surface};
use crate::theme::text::{LABEL_TRACE, UI};
use crate::theme::{Theme, blur, connection, icon, over, radius, size, text, tint};

/// Nothing persistent blurs: bars, panes, cards and the dock are flat or opaque.
pub const MAX_PERSISTENT_BLURS: usize = 0;
/// One transient float blurs at a time.
pub const MAX_TRANSIENT_BLURS: usize = 1;
/// Nothing loops: the only motion at rest is none.
pub const MAX_LOOPS: usize = 0;
/// No blurred surface spans this share of the window or more.
pub const MAX_BLUR_SPAN: f32 = 0.5;
/// Decorative slots share this budget. The map field has its own bounds below the tabs.
pub const MAX_DITHER_SHARE: f32 = 0.10;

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
    Scroll,
    Transient,
    Stray,
}

fn classify(e: &ElementInfo) -> Blurred {
    if e.trace_name == Some(glass::SCROLL_GLASS) && near(e.backdrop_blur, blur::SCROLL) {
        return Blurred::Scroll;
    }
    match (Surface::of(e), e.backdrop_blur) {
        (Some(Surface::Toast | Surface::Float), b) if near(b, blur::FLOAT) => Blurred::Transient,
        (None, b) if near(b, blur::FLOAT) => Blurred::Transient,
        (Some(Surface::Bar | Surface::Pane | Surface::Card), _) => Blurred::Persistent,
        _ => Blurred::Stray,
    }
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

/// Whether `e` is a dither slot, and an in-app one.
fn slot(e: &ElementInfo) -> Option<bool> {
    match e.trace_name {
        Some(TRACE) => Some(true),
        Some(TRACE_ONBOARDING | TRACE_MAP) => Some(false),
        _ => None,
    }
}

fn intersect(a: [f32; 4], b: [f32; 4]) -> Option<[f32; 4]> {
    let x0 = a[0].max(b[0]);
    let y0 = a[1].max(b[1]);
    let x1 = (a[0] + a[2]).min(b[0] + b[2]);
    let y1 = (a[1] + a[3]).min(b[1] + b[3]);
    (x1 - x0 > 0.5 && y1 - y0 > 0.5).then_some([x0, y0, x1 - x0, y1 - y0])
}

fn inside(inner: [f32; 4], outer: [f32; 4]) -> bool {
    inner[0] >= outer[0] - 0.5
        && inner[1] >= outer[1] - 0.5
        && inner[0] + inner[2] <= outer[0] + outer[2] + 0.5
        && inner[1] + inner[3] <= outer[1] + outer[3] + 0.5
}

/// Everything wrong with one frame of `elements`, drawn with `th` in a `viewport` window. A
/// `specimen` is a component shown alone, not a window, so the window-share caps don't apply.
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
    let ancestors = |e: &ElementInfo| {
        std::iter::successors(e.parent, |&i| elements.get(i).and_then(|p| p.parent))
            .filter_map(|i| elements.get(i).map(|a| (i, a)))
            .collect::<Vec<_>>()
    };
    let fading_ancestor = |e: &ElementInfo| {
        ancestors(e)
            .into_iter()
            .map(|(_, a)| a)
            .find(|a| a.opacity < 0.999 || a.layer_opacity < 0.999)
    };
    let slots: Vec<(usize, &ElementInfo)> = elements
        .iter()
        .enumerate()
        .filter(|(_, e)| shown(e) && !e.exiting && slot(e).is_some())
        .collect();
    let holes: Vec<(usize, [f32; 4])> = elements
        .iter()
        .filter(|e| e.trace_name == Some(TRACE_HOLE))
        .filter_map(|e| e.parent.map(|p| (p, e.visible)))
        .collect();
    for (index, e) in elements.iter().enumerate().filter(|(_, e)| shown(e)) {
        if e.blur > 0.0 {
            problem(
                e,
                format!(
                    "blurs its own content ({} pt): El::blur and Transition::blur are banned",
                    e.blur
                ),
            );
        }
        // An emulated behind-window blur stands in for the OS's material in a snapshot: in the
        // app the OS draws it, so it is neither a persistent blur of ours nor a float.
        if e.backdrop_blur > 0.0 && e.trace_name == Some(crate::theme::wallpaper::EMULATED) {
            continue;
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
            match classify(e) {
                Blurred::Stray => problem(e, format!("blurs at {} outside the float glass", e.backdrop_blur)),
                Blurred::Persistent => problem(
                    e,
                    "is a persistent surface that blurs; only floats over moving content blur".into(),
                ),
                Blurred::Scroll => {
                    let tint = glass::scroll_tint(th);
                    if !th.blur
                        || th.solid
                        || !near_rgb(e.fill, tint)
                        || !near(e.fill.a, tint.a)
                        || !matches!(e.key.as_deref(), Some("composer-frost" | "jump-backing"))
                        || e.rect[2] > size::MEASURE + 0.5
                        || e.rect[3] > glass::OVERLAP + 0.5
                    {
                        problem(
                            e,
                            "uses scroll glass outside its control, tint or size limits".into(),
                        );
                    }
                }
                Blurred::Transient => {}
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
        // Check the shell directly. A sharp image behind a form is just as
        // visible between the fields as behind a palette or a picker.
        if matches!(
            Surface::of(e),
            Some(Surface::Float | Surface::SolidFloat | Surface::Toast)
        ) && e.fill.a < 0.999
            && !(th.blur
                && !th.solid
                && classify(e) == Blurred::Transient
                && near_rgb(e.fill, th.float)
                && near(e.fill.a, th.float.a))
        {
            problem(e, "has translucent glass without its rated tint and blur".into());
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
        // Icons come in the icon sizes (or those at the system text size, as the kit's own
        // controls scale theirs); pixel marks are 5 by 5 pixels. A pressed control scales its
        // icon a few percent, so the check allows that much.
        if e.role == "icon" && shown(&e) {
            let side = e.rect[2].max(e.rect[3]);
            let allowed = icon::SIZES
                .iter()
                .chain([&size::MARK])
                .flat_map(|&s| [s, s * th.text_scale])
                .any(|s| (s - side).abs() <= s * 0.04);
            if !allowed {
                problem(e, format!("is an icon {side} pt square, off the icon sizes"));
            }
        }
        // terminal: a terminal's cells are drawn in the colours its program chose.
        let program = e.trace_name == Some(crate::theme::terminal::TRACE);
        if e.fill.a > 0.0 && !program && !palette.allows(e.fill) {
            problem(e, format!("fill {} is not a theme colour", hex(e.fill)));
        }
        let has_text = e.text.as_deref().is_some_and(|t| !t.trim().is_empty());
        if let Some(c) = e.text_color.filter(|c| c.a > 0.0 && has_text && !program)
            && !palette.allows(c)
        {
            problem(e, format!("text colour {} is not a theme colour", hex(c)));
        }
        if let Some(style) = e.text_style.as_ref().filter(|_| has_text) {
            if !text::SIZES
                .iter()
                .any(|&size| (size * th.text_scale - style.size).abs() < 0.05)
            {
                problem(e, format!("text size {} is off the type scale", style.size));
            }
            let labelled = e.trace_name == Some(LABEL_TRACE);
            let caption = e.trace_name == Some(text::CAPTION_TRACE);
            if style.tracking > 0.01 {
                problem(e, "is tracked out: keep labels and captions untracked".into());
            }
            if caption || labelled {
                let expected = if caption { text::CAPTION } else { UI };
                if style.family.as_deref().is_some_and(|f| f.contains("Mono")) {
                    problem(e, "is a section label in mono: use sentence-case Geist".into());
                }
                if (style.size - th.text(expected).size).abs() > 0.05 {
                    problem(e, format!("is a label at {} pt, outside its style", style.size));
                }
                if style.tracking.abs() > 0.01 {
                    problem(e, "label tracking must be zero".into());
                }
            }
            for (si, s) in &slots {
                if *si > index || ancestors(e).iter().any(|(i, _)| i == si) {
                    continue;
                }
                let Some(over_slot) = intersect(e.visible, s.visible) else {
                    continue;
                };
                let in_hole = holes
                    .iter()
                    .any(|(parent, h)| parent == si && inside(over_slot, *h));
                // An opaque surface painted after the slot hides it; so does a float, which
                // blurs what lies beneath it into a smear.
                let shielded = ancestors(e).iter().any(|(i, a)| {
                    *i > *si && (a.fill.a >= 0.999 || a.backdrop_blur > 0.0) && inside(over_slot, a.visible)
                });
                let map_caption = s.trace_name == Some(TRACE_MAP)
                    && s.opacity <= tint::MAP_FIELD
                    && e.parent
                        .and_then(|i| elements.get(i))
                        .is_some_and(|a| a.trace_name == Some(connection::DIAGRAM_CAPTION))
                    && [connection::DIAGRAM_NAME, connection::DIAGRAM_DETAIL]
                        .into_iter()
                        .map(|token| th.text(token))
                        .any(|token| {
                            near(style.size, token.size)
                                && near(style.weight, token.weight)
                                && near(style.line_height, token.line_height)
                        });
                if !in_hole && !shielded && !map_caption {
                    problem(
                        e,
                        format!(
                            "sits over the dither slot {} with no opaque surface or hole between",
                            s.path
                        ),
                    );
                }
            }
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
    if of(Blurred::Scroll).len() > 2 {
        tally("more than two controls blur the transcript".into());
    }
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
    // A single static field can fill the map.
    let mut fields = slots.iter().filter(|(_, s)| s.trace_name == Some(TRACE_MAP));
    if let Some((_, field)) = fields.next() {
        let stage = field.parent.and_then(|i| elements.get(i));
        if !stage.is_some_and(|s| s.key.as_deref() == Some(MAP_STAGE) && inside(field.visible, s.visible)) {
            tally("the fleet field must stay within the map".into());
        }
        if fields.next().is_some() {
            tally("more than one fleet field".into());
        }
    }
    let dither: f32 = slots
        .iter()
        .filter(|(_, s)| slot(s) == Some(true))
        .map(|(_, s)| s.visible[2] * s.visible[3])
        .sum();
    let window = viewport.0 * viewport.1;
    if !specimen && dither >= MAX_DITHER_SHARE * window {
        tally(format!(
            "in-app dither covers {:.1}% of the window, {:.0}% or more",
            dither / window * 100.0,
            MAX_DITHER_SHARE * 100.0
        ));
    }
    out
}

/// What a frame draws in `signal` or its wash: fills, borders and text. Amber means "waiting on
/// you", so a frame with nothing waiting returns nothing.
pub fn amber(th: &Theme, elements: &[ElementInfo]) -> Vec<String> {
    let fill = crate::theme::brand::palette(th).signal_fill;
    let is =
        |c: Color| c.a > 0.0 && (near_rgb(c, th.signal) || near_rgb(c, th.signal_mark) || near_rgb(c, fill));
    elements
        .iter()
        .filter(|e| e.opacity > 0.0 && e.visible[2] > 0.0 && e.visible[3] > 0.0 && !e.exiting)
        .filter(|e| {
            is(e.fill)
                || e.border_color.is_some_and(is)
                || e.text_color
                    .is_some_and(|c| is(c) && e.text.as_deref().is_some_and(|t| !t.trim().is_empty()))
        })
        .map(|e| e.path.clone())
        .collect()
}

fn near_rgb(a: Color, b: Color) -> bool {
    let close = |x: f32, y: f32| (x - y).abs() <= 2.5 / 255.0;
    close(a.r, b.r) && close(a.g, b.g) && close(a.b, b.b)
}

fn radius_allowed(e: &ElementInfo) -> bool {
    // A text mark (a find match) reports Rune's fixed 4 pt whatever radius it draws with.
    if e.role == "mark" {
        return true;
    }
    let r = e.radius;
    let near = |x: f32| (r - x).abs() < 0.01;
    let round = 2.0 * r + 0.01 >= e.rect[2].min(e.rect[3]);
    round || radius::SCALE.iter().any(|&s| near(s))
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
        // Motion (A1): a rolling count's wheels keep their other faces mounted, clipped out of
        // view above and below the one they show, and lay them out themselves.
        if ancestors(e).any(|a| a.trace_name == Some(crate::theme::motion::COUNT_TRACE)) {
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
        // N2: a scaled subtree (a diagram fitted to the column) lays its text out at full size and
        // draws it at its scale, inside a box already in scaled points.
        let drawn = e
            .text_size
            .filter(|_| has_text)
            .map_or(0.0, |t| t[0] * e.scale.min(1.0));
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
        // Anchored menus live under the control that opens them but draw on their
        // own surface. Check their contents against that surface even at zero radius.
        if let Some(surface) = ancestors(e).find(|a| {
            a.fill.a > 0.0
                && (a.radius > 0.0
                    || matches!(
                        Surface::of(a),
                        Some(Surface::Card | Surface::Float | Surface::SolidFloat | Surface::Toast)
                    ))
        }) {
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

/// Text that runs under a docked side pane: any text outside the element keyed `side-pane` (and
/// off every float) whose drawn rect reaches into it. A docked pane takes its own width; the column beside it must
/// re-centre and narrow, never slide under it.
pub fn under_panel(elements: &[ElementInfo]) -> Vec<Problem> {
    let Some((pane_at, pane)) = elements
        .iter()
        .enumerate()
        .find(|(_, e)| e.key.as_deref() == Some("side-pane"))
    else {
        return Vec::new();
    };
    // Inside the pane, or on a float (a toast, a menu) that sits above both columns by design.
    let inside = |e: &ElementInfo| {
        std::iter::successors(e.parent, |&i| elements.get(i).and_then(|p| p.parent)).any(|i| {
            i == pane_at
                || elements
                    .get(i)
                    .and_then(Surface::of)
                    .is_some_and(|s| s.material() == crate::theme::glass::Material::Float)
        })
    };
    elements
        .iter()
        .filter(|e| e.text.as_deref().is_some_and(|t| !t.trim().is_empty()))
        .filter(|e| e.opacity > 0.0 && e.visible[2] > 0.5 && e.visible[3] > 0.5)
        .filter(|e| !inside(e))
        .filter(|e| intersect(e.visible, pane.rect).is_some_and(|r| r[2] > 0.5 && r[3] > 0.5))
        .map(|e| Problem {
            path: e.path.clone(),
            what: format!(
                "text {:?} runs under the docked panel",
                e.text
                    .as_deref()
                    .unwrap_or_default()
                    .chars()
                    .take(24)
                    .collect::<String>()
            ),
        })
        .collect()
}

/// The trace name every thread row in the sidebar carries, for [`rows_aligned`].
pub const ROW_TRACE: &str = "sidebar-row";

/// Filtered and cross-project rows lead with a status lamp and carry the machine below the title.
pub const LOCATION_ROW_TRACE: &str = "sidebar-row-location";

/// The trace name of the sidebar's rows that sit at the list's own inset rather than nested
/// under a project (swarms, the folds), for [`rows_aligned`].
pub const TOP_ROW_TRACE: &str = "sidebar-row-top";

/// The trace name of rows on the sidebar's rhythm in a pane beside it ([`crate::parts::two_line_row`]:
/// a swarm's agents and wakes), for [`rows_aligned`]: their own family, at their own edge.
pub const PANE_ROW_TRACE: &str = "pane-row";

/// Home aligns its two-line updates and shorter recent threads on one title column.
pub const HOME_ROW_TRACE: &str = "home-row";

/// The trace name of rows on the sidebar's rhythm in a swarm's Board (its tasks, posts and a
/// task's facts), for [`rows_aligned`]: a family of its own, at the Board's edge.
pub const BOARD_ROW_TRACE: &str = "board-row";

/// The trace name of a batch's item rows in its view (H10), for [`rows_aligned`]: a family of
/// its own, at the batch view's edge.
pub const BATCH_ROW_TRACE: &str = "batch-row";

/// Full-width threads in the project workspace have their own two heights.
pub const SWARM_THREAD_TRACE: &str = "swarm-thread-row";

/// Rows that don't line up. Each trace ([`ROW_TRACE`], [`TOP_ROW_TRACE`], [`PANE_ROW_TRACE`]) is
/// one family: within
/// it, any row outside that family's two heights, whose first text (the title) starts at another
/// x, or (among the top rows, which have a trailing column) whose last text ends at another x,
/// by more than half a point.
pub fn rows_aligned(elements: &[ElementInfo]) -> Vec<Problem> {
    [
        ROW_TRACE,
        LOCATION_ROW_TRACE,
        TOP_ROW_TRACE,
        PANE_ROW_TRACE,
        HOME_ROW_TRACE,
        BOARD_ROW_TRACE,
        BATCH_ROW_TRACE,
        SWARM_THREAD_TRACE,
    ]
    .into_iter()
    // Thread rows have no trailing column (the time leads their second line); the top rows'
    // counts and figures end on one x.
    .flat_map(|trace| family_aligned(elements, trace, trace == TOP_ROW_TRACE))
    .collect()
}

fn family_aligned(elements: &[ElementInfo], trace: &str, trailing: bool) -> Vec<Problem> {
    let shown = |e: &ElementInfo| e.opacity > 0.0 && e.visible[2] > 0.5 && e.visible[3] > 0.5;
    let texts_of = |at: usize| -> Vec<&ElementInfo> {
        elements
            .iter()
            .filter(|e| {
                e.text.as_deref().is_some_and(|t| !t.trim().is_empty()) && shown(e) && e.layer_opacity > 0.0
            })
            .filter(|e| {
                std::iter::successors(e.parent, |&i| elements.get(i).and_then(|p| p.parent)).any(|i| i == at)
            })
            .collect()
    };
    let rows: Vec<(usize, &ElementInfo)> = elements
        .iter()
        .enumerate()
        .filter(|(_, e)| e.trace_name == Some(trace) && shown(e))
        .collect();
    let Some((first_at, _)) = rows.first().copied() else {
        return Vec::new();
    };
    let edges = |at: usize| {
        let texts = texts_of(at);
        let left = texts.first().map(|t| t.rect[0]);
        let right = texts
            .iter()
            .map(|t| t.rect[0] + t.rect[2])
            .fold(f32::MIN, f32::max);
        (left, right)
    };
    let (left0, right0) = edges(first_at);
    let mut out = Vec::new();
    for &(at, e) in &rows {
        let (left, right) = edges(at);
        let mut what = Vec::new();
        use crate::theme::size;
        let rhythm = if trace == LOCATION_ROW_TRACE {
            [size::THREAD_LOCATION; 2]
        } else if trace == HOME_ROW_TRACE {
            [size::HOME_DETAIL, size::HOME_RECENT]
        } else if trace == SWARM_THREAD_TRACE {
            [size::SWARM_AGENT, size::SWARM_USER]
        } else {
            [size::THREAD, size::THREAD_TWO]
        };
        if rhythm.iter().all(|h| (e.rect[3] - h).abs() > 0.5) {
            what.push(format!(
                "{} pt tall, not {} or {}",
                e.rect[3], rhythm[0], rhythm[1]
            ));
        }
        if let (Some(a), Some(b)) = (left, left0)
            && (a - b).abs() > 0.5
        {
            what.push(format!("its title starts at {a}, not {b}"));
        }
        if trailing && (right - right0).abs() > 0.5 {
            what.push(format!("its last figure ends at {right}, not {right0}"));
        }
        if !what.is_empty() {
            out.push(Problem {
                path: e.path.clone(),
                what: format!("sidebar row out of line: {}", what.join("; ")),
            });
        }
    }
    out
}

/// The sidebar's sections open alike: the gap from each section's header (`*-heading`) to its
/// first row is one size (`size::SECTION_GAP`), to within half a point. `sections` pairs each
/// header's key with the key prefix its rows carry, or alternatives as `a|b`.
pub fn section_gaps(elements: &[ElementInfo], sections: &[(&str, &str)]) -> Vec<Problem> {
    let mut out = Vec::new();
    for (heading, rows) in sections {
        let Some(h) = elements.iter().find(|e| e.key.as_deref() == Some(*heading)) else {
            continue;
        };
        let bottom = h.rect[1] + h.rect[3];
        let first = elements
            .iter()
            // `rows` may name alternatives, `a|b`: the first row is whichever comes first.
            .filter(|e| {
                e.key
                    .as_deref()
                    .is_some_and(|k| rows.split('|').any(|p| k.starts_with(p)))
                    && e.rect[1] >= bottom - 0.5
            })
            .map(|e| e.rect[1])
            .fold(f32::INFINITY, f32::min);
        if !first.is_finite() {
            continue;
        }
        let gap = first - bottom;
        if (gap - crate::theme::size::SECTION_GAP).abs() > 0.5 {
            out.push(Problem {
                path: h.path.clone(),
                what: format!(
                    "{heading} sits {gap} pt over its first row, not {}",
                    crate::theme::size::SECTION_GAP
                ),
            });
        }
    }
    out
}
