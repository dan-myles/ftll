//! The components of DESIGN.md section 5, built only from [`crate::theme`]. Each takes the
//! [`Theme`] and, where a state can't be reached without a pointer or keyboard, a [`Look`] that
//! forces it, so the gallery can show every state in a still.

mod controls;
mod layout;
mod rows;
mod surfaces;

pub use controls::*;
pub use layout::*;
pub use rows::*;
pub use surfaces::*;

use rune::{Color, El, LineCap, Shape, canvas, el};

use crate::theme::{Status, Theme, motion, radius, size, tint};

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
    /// Working: the label becomes a running mark, the width held.
    Busy,
}

/// Stroked glyphs, 14 pt with a 1.5 pt stroke, drawn in the text colour. Only where they carry
/// meaning: search, a path's folder, a ref's branch, chevrons on things that open, the send
/// arrow, and the return and shift keys Geist has no glyph for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Glyph {
    Search,
    Chevron,
    Down,
    Up,
    Plus,
    Return,
    Shift,
    Folder,
    Branch,
    Stop,
    Close,
    Paperclip,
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
            Glyph::Folder => "M2 4.2 L2 10.8 L12 10.8 L12 5.2 L7 5.2 L5.8 3.6 L2 3.6 Z",
            Glyph::Branch => {
                "M4 2.6 L4 11.4 M4 8.6 C4 6.6 10 7.4 10 5 M10 3.2 A0.9 0.9 0 1 1 9.99 3.2 M4 2 A0.6 0.6 0 1 1 3.99 2"
            }
            Glyph::Stop => "M4.2 4.2 L9.8 4.2 L9.8 9.8 L4.2 9.8 Z",
            Glyph::Close => "M3.6 3.6 L10.4 10.4 M10.4 3.6 L3.6 10.4",
            Glyph::Paperclip => {
                "M9.6 4.6 L5.4 8.8 A1.2 1.2 0 0 0 7.1 10.5 L11 6.6 A2.4 2.4 0 0 0 7.6 3.2 L3.6 7.2"
            }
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

/// A 12 pt status mark, still. The silhouette carries the state; colour repeats it.
pub fn mark(th: &Theme, s: Status) -> El {
    mark_with(th, s, th.status(s), false)
}

/// The mark at a running thread's primary position (its sidebar row, its tool line, its row
/// under a captain's step): its halo breathes. Every other state, and every other position,
/// stays still.
pub fn live_mark(th: &Theme, s: Status) -> El {
    mark_with(th, s, th.status(s), s == Status::Running)
}

/// A primary mark drawn in `c`: on a filled control, where the status colour would fight its fill.
pub fn live_mark_in(th: &Theme, s: Status, c: Color) -> El {
    mark_with(th, s, c, s == Status::Running)
}

fn mark_with(th: &Theme, s: Status, c: Color, primary: bool) -> El {
    let shape = Shape::new().view_box(size::MARK, size::MARK);
    let ring = "M6 1.6 A4.4 4.4 0 1 1 5.99 1.6";
    let dot = "M6 5 A1 1 0 1 1 5.99 5";
    let core = match s {
        Status::Waiting => {
            shape
                .stroke_svg(ring, 1.5, LineCap::Round, c)
                .stroke_svg(dot, 2.2, LineCap::Round, c)
        }
        Status::Running | Status::Online => {
            shape.stroke_svg("M6 3.6 A2.4 2.4 0 1 1 5.99 3.6", 2.6, LineCap::Round, c)
        }
        Status::Failed => shape.stroke_svg("M3.2 3.2 L8.8 8.8 M8.8 3.2 L3.2 8.8", 1.7, LineCap::Round, c),
        Status::Done => shape.stroke_svg("M2.6 6.4 L5 8.7 L9.5 3.4", 1.7, LineCap::Round, c),
        Status::Offline => shape.stroke_svg("M6 2.2 A3.8 3.8 0 1 1 5.99 2.2", 1.3, LineCap::Round, c),
        Status::Idle => shape.stroke_svg(dot, 2.0, LineCap::Round, c.alpha(tint::IDLE_MARK)),
    };
    let mut m = el().size(size::MARK, size::MARK).role("icon").label(s.name());
    if primary && let Some(spec) = motion::breath(th) {
        let halo = size::MARK + 6.0;
        m = m.child(
            el().absolute(-3.0, -3.0)
                .size(halo, halo)
                .radius(radius::round(halo))
                .fill(c.alpha(tint::HALO))
                .looping(spec),
        );
    }
    m.child(canvas(core).size(size::MARK, size::MARK).absolute(0.0, 0.0))
}
