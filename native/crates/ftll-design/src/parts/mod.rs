//! Lookout components built from [`crate::theme`]. Each takes the
//! [`Theme`] and, where a state can't be reached without a pointer or keyboard, a [`Look`] that
//! forces it, so the gallery can show every state in a still.
//!
//! Two registers: the clean one (controls, cards, hairlines, Geist) for everything you read and act
//! on, and the pixel one ([`mark`], [`ticks`], [`label`], [`cursor`], [`brand`], the dither
//! parts in [`machine`]) for machine things.

mod controls;
// Motion (A1): the dream and the batch rollup, drawn ahead of H8 and H10.
mod batch;
mod dream;
mod layout;
mod machine;
mod observatory;
// Fleet UI
mod pairing;
mod rows;
mod surfaces;

pub use batch::*;
pub use controls::*;
pub use dream::*;
pub use layout::*;
pub use machine::*;
pub use observatory::*;
pub use pairing::*;
pub use rows::*;
pub use surfaces::*;

use rune::{Color, El, LineCap, Shape, canvas, el};

use crate::theme::{Status, Theme, motion, size, text};

/// Connection and setup indicators. The adjacent label names the status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lamp {
    Live,
    On,
    Off,
    Unavailable,
    Signal,
    Fault,
    Offline,
}

/// The two-point inset keeps a lamp aligned when its status changes.
pub fn lamp(th: &Theme, state: Lamp, side: f32) -> El {
    let p = crate::theme::brand::palette(th);
    let core = el().size(side, side);
    let light = match state {
        Lamp::Live => {
            let extent = side + 6.;
            canvas(
                Shape::new()
                    .rounded_rect(
                        [0., 0., extent, extent],
                        4.,
                        p.live.alpha(crate::theme::tint::LAMP_GLOW),
                    )
                    .rounded_rect([3., 3., side, side], 1., p.live),
            )
            .size(extent, extent)
            .absolute(-1., -1.)
        }
        Lamp::On => {
            canvas(Shape::new().rounded_rect([0., 0., side, side], 1., p.foreground)).size(side, side)
        }
        Lamp::Off => core.border(1.5, p.faint_foreground),
        Lamp::Unavailable => {
            let mut dots = Shape::new();
            let far = side - 1.5;
            for x in [0., far * 0.5, far] {
                for y in [0., far * 0.5, far] {
                    if x != far * 0.5 || y != far * 0.5 {
                        dots = dots.rounded_rect([x, y, 1.5, 1.5], 0.75, p.faint_foreground);
                    }
                }
            }
            canvas(dots).size(side, side)
        }
        Lamp::Signal => {
            let dot = (side - 4.).max(2.);
            el().size(side + 4., side + 4.)
                .border(1.5, p.signal)
                .center()
                .child(el().size(dot, dot).fill(p.signal))
        }
        Lamp::Fault => canvas(Shape::new().view_box(10., 10.).stroke_svg(
            "M1.5 1.5 L8.5 8.5 M8.5 1.5 L1.5 8.5",
            1.8,
            LineCap::Butt,
            p.destructive,
        ))
        .size(side + 2., side + 2.),
        Lamp::Offline => core.radius(side * 0.5).border(1.5, p.faint_foreground),
    };
    el().role("presentation")
        .size(side + 4., side + 4.)
        .center()
        .child(light)
}

/// A state a still can't reach on its own. `Rest` leaves hover and press to the pointer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Look {
    #[default]
    Rest,
    Hover,
    Pressed,
    /// Keyboard focus: the focus ring.
    Focus,
    Disabled,
    /// Working: the label gives way to the thinking strip, the width held.
    Busy,
}

/// Stroked glyphs, 14 pt with a 1.5 pt stroke, drawn in the text colour. Only where they carry
/// meaning: search, chevrons on things that open, the send arrow, and the return and shift keys
/// Geist has no glyph for. Status is never a glyph: it is a pixel [`mark`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Glyph {
    Search,
    Chevron,
    Down,
    Up,
    Plus,
    Return,
    Shift,
    Stop,
    Play,
    Pause,
    Close,
    Paperclip,
    Check,
    Arrow,
}

impl Glyph {
    fn path(self) -> &'static str {
        match self {
            Glyph::Search => "M6.2 2.4 A3.8 3.8 0 1 1 6.19 2.4 M9.1 9.1 L11.8 11.8",
            Glyph::Chevron => "M5.2 3.4 L8.8 7 L5.2 10.6",
            Glyph::Down => "M3.6 5.4 L7 8.8 L10.4 5.4",
            Glyph::Up => "M7 11.2 L7 3 M3.6 6.2 L7 2.8 L10.4 6.2",
            Glyph::Plus => "M7 2.8 L7 11.2 M2.8 7 L11.2 7",
            Glyph::Return => "M11 3 L11 7.4 L3.4 7.4 M5.8 5 L3.2 7.4 L5.8 9.8",
            Glyph::Shift => "M7 2.4 L11.4 7 L9 7 L9 11 L5 11 L5 7 L2.6 7 Z",
            Glyph::Play => "M3.5 1.75 L11.67 7 L3.5 12.25 Z",
            Glyph::Pause => "M4.5 2 L4.5 12 M9.5 2 L9.5 12",
            Glyph::Stop => "M4.2 4.2 L9.8 4.2 L9.8 9.8 L4.2 9.8 Z",
            Glyph::Close => "M3.6 3.6 L10.4 10.4 M10.4 3.6 L3.6 10.4",
            Glyph::Paperclip => {
                "M9.6 4.6 L5.4 8.8 A1.2 1.2 0 0 0 7.1 10.5 L11 6.6 A2.4 2.4 0 0 0 7.6 3.2 L3.6 7.2"
            }
            Glyph::Check => "M3 7.4 L5.8 10 L11 4",
            Glyph::Arrow => "M3 7 L11 7 M7.6 3.6 L11 7 L7.6 10.4",
        }
    }
}

pub fn glyph(g: Glyph, c: Color) -> El {
    glyph_sized(g, c, size::GLYPH)
}

pub fn glyph_sized(g: Glyph, c: Color, side: f32) -> El {
    canvas(
        Shape::new()
            .view_box(size::GLYPH, size::GLYPH)
            .stroke_svg(g.path(), 1.5, LineCap::Round, c),
    )
    .size(side, side)
    .role("icon")
}

/// A status mark: 5 by 5 square pixels, 2 pt each, in the status colour. The silhouette carries
/// the state. Still: nothing breathes or pulses.
pub fn mark(th: &Theme, s: Status) -> El {
    mark_in(s, th.status(s)).label(th.word(s.name()))
}

/// A status mark in `c`: on a filled control, where the status colour would fight its fill.
///
/// Draw the whole bitmap on one canvas so a change of status never adds or removes layout
/// nodes. The runs share one coordinate system and change in the same frame.
pub fn mark_in(s: Status, c: Color) -> El {
    let (rects, n) = mark_rects(s);
    let mut shape = Shape::with_capacity(n);
    for rect in &rects[..n] {
        shape = shape.rect(rect.map(|v| f32::from(v) * size::PIXEL), c);
    }
    canvas(shape)
        .size(size::MARK, size::MARK)
        .role("icon")
        .label(s.name())
        .motion_intent(rune::MotionIntent::CUT | rune::MotionIntent::STEP)
}

/// `s`'s bitmap as rectangles `[x, y, w, h]` in pixels: each row's runs, merged with the same
/// run on the rows below. A fixed array and its length: no allocation, since every row of a
/// long list draws a mark.
fn mark_rects(s: Status) -> ([[u8; 4]; 13], usize) {
    let mut out = [[0u8; 4]; 13];
    let mut n = 0;
    for (y, line) in s.bitmap().iter().enumerate() {
        let b = line.as_bytes();
        let mut x = 0;
        while x < b.len() {
            if b[x] != b'#' {
                x += 1;
                continue;
            }
            let start = x;
            while x < b.len() && b[x] == b'#' {
                x += 1;
            }
            let (x0, w, y) = (start as u8, (x - start) as u8, y as u8);
            // The same run ending on the row above grows down; anything else starts a rectangle.
            match out[..n]
                .iter_mut()
                .find(|r| r[0] == x0 && r[2] == w && r[1] + r[3] == y)
            {
                Some(r) => r[3] += 1,
                None => {
                    out[n] = [x0, y, w, 1];
                    n += 1;
                }
            }
        }
    }
    (out, n)
}

/// Four L-shaped ticks just outside `e`'s corners: keyboard focus, and the thing `↵` answers.
/// At most one set per view. Each corner is matched by `group`, so when the set moves to another
/// element in the same commit its corners spring there on `SNAP` rather than fade in place;
/// under reduced motion they jump.
pub fn ticks(e: El, c: Color, group: &str) -> El {
    let (l, k, o) = (size::TICK, size::TICK_STROKE, -size::TICK_OUT);
    let corners = [
        ("tl", Some(o), Some(o), None, None),
        ("tr", None, Some(o), Some(o), None),
        ("bl", Some(o), None, None, Some(o)),
        ("br", None, None, Some(o), Some(o)),
    ];
    corners
        .into_iter()
        .fold(e, |e, (name, left, top, right, bottom)| {
            let id = format!("ticks-{group}-{name}");
            let arm = |w: f32, h: f32| {
                el().pin(
                    left.map(|_| 0.0),
                    top.map(|_| 0.0),
                    right.map(|_| 0.0),
                    bottom.map(|_| 0.0),
                )
                .size(w, h)
                .fill(c)
            };
            e.child(
                el().key(id.clone())
                    .matched(id)
                    .matched_in_place()
                    .motion(motion::SNAP)
                    .pin(left, top, right, bottom)
                    .size(l, l)
                    .child(arm(l, k))
                    .child(arm(k, l)),
            )
        })
}

/// A sentence-case label in `c`. See [`text::label`].
pub fn label(th: &Theme, s: impl Into<String>, c: Color) -> El {
    text::label(th, s).color(c)
}

/// A label as it decodes, `step` of [`motion::DECODE_STEPS`] in ([`motion::Decode`] keeps the
/// step). Only for short labels.
pub fn decode_label(th: &Theme, s: &str, c: Color, step: u32) -> El {
    label(th, motion::decoded(s, motion::decode_step(th, step)), c)
}

/// The terminal block cursor: where text will appear.
pub fn cursor(th: &Theme, h: f32) -> El {
    el().key("cursor").size(size::CURSOR, h).fill(th.ink)
}

/// Three still pixels: work under way where dither may not go (inside a button).
pub fn ellipsis(c: Color) -> El {
    let p = size::PIXEL;
    rune::row()
        .key("ellipsis")
        .role("icon")
        .label("working")
        .gap(p)
        .children((0..3).map(|_| el().size(p, p).fill(c)))
}

/// A 1 pt hairline across its parent.
pub fn hairline(th: &Theme) -> El {
    el().w_full().h(1.0).fill(th.line)
}

/// The compact chrome mark shares its transition with the onboarding hero.
pub fn brand(th: &Theme) -> El {
    connected_brand(th, 0)
}

/// The sidebar can shift the chrome without moving the wordmark's outline.
pub fn connected_brand(th: &Theme, horizon: usize) -> El {
    crate::theme::brand::chrome_mark(th, horizon)
        .key("brand")
        .matched("ftll-mark")
        .motion(motion::GLIDE)
}

/// A mark with a label, for legends and lists.
pub fn marked(th: &Theme, s: Status, label: &str) -> El {
    rune::row()
        .gap(crate::theme::space::X2)
        .center_y()
        .child(mark(th, s))
        .child(text::line(th, label, text::UI).color(th.ink))
}

/// What went wrong, in a full-width row: the Failed mark, then the message in ink, wrapping.
pub fn failure(th: &Theme, message: impl Into<String>) -> El {
    rune::row()
        .w_full()
        .gap(crate::theme::space::X2)
        .center_y()
        .child(mark(th, Status::Failed))
        .child(text::para(th, message, text::UI).color(th.ink).grow(1.0).shrink())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A status change must replace every pixel at once, without growing the layout tree.
    #[test]
    fn a_mark_draws_the_new_bitmap_in_one_node_on_the_first_frame() {
        let mut rt = rune::Runtime::new(
            Status::Idle,
            |s, _| mark_in(*s, Theme::new(true).ink),
            (size::MARK, size::MARK),
            rune::Env::new(true, 2.0),
        );
        rt.frame(0.0);
        for s in Status::ALL {
            rt.update(move |state, _| *state = s);
            rt.frame(1.0 / 120.0);
            assert_eq!(rt.elements().len(), 1, "{s:?}");
            let mut grid = [[0u8; 5]; 5];
            let pixel = size::PIXEL * 2.0;
            for instance in &rt.instances {
                let [x, y, w, h] = instance.rect.map(|v| v / pixel);
                assert!([x, y, w, h].iter().all(|v| v.fract() == 0.0));
                // Every run in the mark's one colour.
                assert_eq!(instance.fill, rt.instances[0].fill, "{s:?}");
                for row in &mut grid[y as usize..(y + h) as usize] {
                    for cell in &mut row[x as usize..(x + w) as usize] {
                        *cell += 1;
                    }
                }
            }
            for (y, line) in s.bitmap().iter().enumerate() {
                for (x, b) in line.bytes().enumerate() {
                    assert_eq!(grid[y][x], u8::from(b == b'#'), "{s:?} at {x},{y}");
                }
            }
        }
        // Online is a solid square. Running has three bars that share a baseline.
        assert_eq!(mark_rects(Status::Online).1, 1);
        let (bars, n) = mark_rects(Status::Running);
        assert_eq!(&bars[..n], &[[4, 0, 1, 5], [2, 2, 1, 3], [0, 4, 1, 1]]);
    }
}
