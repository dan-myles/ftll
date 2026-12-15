//! A five by seven LED matrix. Only readings use the display face.
//! A single canvas per number keeps the individual lamps out of the layout tree.
use super::{Theme, mark};
use rune::{Color, El, Shape, canvas};

const DIGITS: [[u8; 7]; 10] = [
    [14, 17, 17, 17, 17, 17, 14],
    [4, 12, 4, 4, 4, 4, 14],
    [14, 17, 1, 2, 4, 8, 31],
    [30, 1, 1, 14, 1, 1, 30],
    [2, 6, 10, 18, 31, 2, 2],
    [31, 16, 16, 30, 1, 1, 30],
    [14, 16, 16, 30, 17, 17, 14],
    [31, 1, 2, 4, 8, 8, 8],
    [14, 17, 17, 14, 17, 17, 14],
    [14, 17, 17, 15, 1, 1, 14],
];

/// The wider display sits above the Home ledger. Other counters share a row with a meter.
pub const DISPLAY: f32 = 6.;
pub const METER: f32 = 5.;
/// A position in a queue ("03 of 5") at the head of a decision.
pub const INDEX: f32 = 3.5;

pub fn number(th: &Theme, value: usize, pitch: f32, ink: Color) -> El {
    // Keep six-digit totals within a narrow Home column. Preserve the exact value.
    let columns = value.max(10).ilog10() as usize * 6 + 5;
    let pitch = (pitch * th.text_scale).min(super::size::SIDEBAR / 3. / columns as f32);
    let digits = format!("{value:02}");
    let mut shape = Shape::new();
    for (i, b) in digits.bytes().enumerate() {
        for (y, bits) in DIGITS[(b - b'0') as usize].iter().enumerate() {
            for x in 0..5 {
                let lit = bits & (16 >> x) != 0;
                let color = if lit { ink } else { th.hover };
                let rect = [
                    ((i * 6 + x) as f32 + 0.07) * pitch,
                    (y as f32 + 0.07) * pitch,
                    pitch * 0.86,
                    pitch * 0.86,
                ];
                shape = shape.rounded_rect(rect, pitch * 0.43, color);
            }
        }
    }
    canvas(shape)
        .role("img")
        .label(value.to_string())
        .motion_intent(rune::MotionIntent::STEP)
        .size((digits.len() * 6 - 1) as f32 * pitch, pitch * 7.)
}

pub fn wordmark(th: &Theme) -> El {
    let p = 2.;
    let mut shape = Shape::new();
    for (y, line) in mark::ROWS.iter().enumerate() {
        for (x, c) in line.bytes().take(mark::LETTERS).enumerate() {
            if c == b'#' {
                shape = shape.rounded_rect([x as f32 * p, y as f32 * p, p - 0.25, p - 0.25], p / 2., th.ink);
            }
        }
    }
    canvas(shape)
        .role("img")
        .label("FTLL")
        .size(mark::LETTERS as f32 * p, mark::H as f32 * p)
}

/// A numbered division of a page. Its index lines up with the status column below it.
pub fn heading(th: &Theme, index: usize, name: &str, waiting: bool) -> El {
    use super::{glass, size, space, text};
    rune::row()
        .role("heading")
        .label(name.to_owned())
        .w_full()
        .h(size::THREAD)
        .gap(space::X3)
        .center_y()
        .border_sides(glass::BOTTOM, th.line_strong)
        .child(text::caption(th, format!("{index:02}")))
        .child(text::line(th, name, text::READ_STRONG).color(if waiting { th.signal } else { th.ink }))
}

/// A [`heading`] whose number changes as words when sections come and go above it (a join
/// request arriving on the Machines screen makes Machines the second section). `key` is unique in
/// the window and stable between builds.
pub fn heading_numbered(th: &Theme, key: &str, index: usize, name: &str, waiting: bool) -> El {
    use super::{glass, size, space, text};
    let number = format!("{index:02}");
    rune::row()
        .role("heading")
        .label(name.to_owned())
        .w_full()
        .h(size::THREAD)
        .gap(space::X3)
        .center_y()
        .border_sides(glass::BOTTOM, th.line_strong)
        .child(rune::row().key(key.to_owned()).child(super::motion::words(
            th,
            text::caption(th, number.clone()).key(format!("{key}.{number}")),
        )))
        .child(text::line(th, name, text::READ_STRONG).color(if waiting { th.signal } else { th.ink }))
}

/// A recessed readout with square ends, shared by counters and meter histories.
pub fn strip(th: &Theme, e: El) -> El {
    e.fill(th.well).border(1., th.line_strong)
}
