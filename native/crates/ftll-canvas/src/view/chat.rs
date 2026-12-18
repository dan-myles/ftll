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

/// The narrowest and widest a docked conversation gets, and its gutter from the canvas edge.
pub const MIN_WIDTH: f32 = 320.0;
pub const MAX_WIDTH: f32 = 560.0;
pub const GUTTER: f32 = 0.0;

/// Below this canvas width the conversation takes the whole width.
pub const NARROW: f32 = 640.0;

/// Where the conversation is drawn, `[x, y, w, h]` in canvas points, and whether it is docked.
pub fn place(wish: ChatPlace, hold: Option<Hold>, size: [f32; 2]) -> ([f32; 4], bool) {
    let [cw, ch] = size;
    if cw < NARROW {
        return ([0.0, 0.0, cw, ch], true);
    }
    let widest = MAX_WIDTH.min(cw * 0.45).max(MIN_WIDTH);
    let dock = |side: Side, width: f32| {
        let w = width.clamp(MIN_WIDTH, widest);
        let x = match side {
            Side::Left => GUTTER,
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
            let w = w.resolve(cw).clamp(MIN_WIDTH, widest);
            let h = h.resolve(ch).clamp((ch * 0.6).max(420.0).min(ch), ch);
            let x = x.resolve(cw).clamp(0.0, cw - w);
            let y = y.resolve(ch).clamp(0.0, ch - h);
            ([x, y, w, h], false)
        }
    }
}
