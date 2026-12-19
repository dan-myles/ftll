//! The conversation's place: Iris's wish from the document, the person's own on this device, and
//! the bounds both live inside. The bounds are here and nowhere else.

use ftll_protocol::canvas::{ChatPlace, Side};

/// The person's own placement of the conversation, on this device. It wins over Iris's until
/// they choose Iris's layout again.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hold {
    pub side: Side,
    pub width: f32,
}

/// The narrowest and widest a docked conversation gets, and its gutter from the canvas edge. The
/// narrowest keeps Iris's large type at Paper's Construct measure, about 400 pt of words, on a
/// wide canvas; a narrower one gives up to `MIN_WIDTH - LEAST` of it to the figure.
pub const MIN_WIDTH: f32 = 520.0;
pub const LEAST: f32 = 400.0;
pub const MAX_WIDTH: f32 = 560.0;
pub const GUTTER: f32 = 0.0;
/// Construct mode's rail floats over the canvas's left edge (Paper's Construct studies): a
/// conversation on the left starts past it, and none goes under it.
pub const RAIL_CLEAR: f32 = 104.0;

/// Below this canvas width the conversation takes the whole width.
pub const NARROW: f32 = 640.0;

/// Where the conversation is drawn, `[x, y, w, h]` in canvas points, and whether it is docked.
pub fn place(wish: ChatPlace, hold: Option<Hold>, size: [f32; 2]) -> ([f32; 4], bool) {
    let [cw, ch] = size;
    if cw < NARROW {
        return ([RAIL_CLEAR, 0.0, (cw - RAIL_CLEAR).max(0.0), ch], true);
    }
    let least = MIN_WIDTH.min(cw * 0.4).max(LEAST);
    let widest = MAX_WIDTH.min(cw * 0.45).max(least);
    let dock = |side: Side, width: f32| {
        let w = width.clamp(least, widest);
        let x = match side {
            Side::Left => RAIL_CLEAR + GUTTER,
            Side::Right => cw - w - GUTTER,
        };
        ([x, 0.0, w, ch], true)
    };
    if let Some(hold) = hold {
        return dock(hold.side, hold.width);
    }
    match wish {
        ChatPlace::Dock { side, width } => dock(side, width),
        ChatPlace::Float { x, y, w, h } => {
            let w = w.resolve(cw).clamp(least, widest);
            let h = h.resolve(ch).clamp((ch * 0.6).max(420.0).min(ch), ch);
            let x = x.resolve(cw).clamp(RAIL_CLEAR.min(cw - w), cw - w);
            let y = y.resolve(ch).clamp(0.0, ch - h);
            ([x, y, w, h], false)
        }
    }
}

/// Whether the conversation at `rect` sits on the canvas's left side.
pub fn on_left(rect: [f32; 4], canvas_width: f32) -> bool {
    rect[0] + rect[2] / 2.0 < canvas_width / 2.0
}
