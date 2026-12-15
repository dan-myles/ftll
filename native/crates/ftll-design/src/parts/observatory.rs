//! Thread messages, change counts and composer controls.
use crate::theme::{Theme, glass, radius, size, space, text};
use rune::{El, el, row};

/// A prompt on the right keeps the square corner pointing at its author.
pub fn message(th: &Theme, e: El) -> El {
    e.px(space::X4)
        .py(space::X3)
        .corners([radius::CHIP, radius::PIXEL, radius::CHIP, radius::CHIP])
        .fill(th.bubble)
}

/// A rule between groups of controls.
pub fn separator(th: &Theme) -> El {
    el().w(1.0).h(space::X4).fill(th.line_strong).mx(space::X1)
}

/// A file with both kinds of changes always shows at least one cell of each.
/// The counts to its left carry the exact numbers and the signs.
pub fn change_ratio(th: &Theme, added: u32, removed: u32) -> El {
    const CELLS: u64 = 8;
    let total = u64::from(added) + u64::from(removed);
    let green = (u64::from(added) * CELLS + total / 2)
        .checked_div(total)
        .unwrap_or(0)
        .clamp(u64::from(added > 0), CELLS - u64::from(removed > 0));
    row()
        .role("presentation")
        .gap(size::PIXEL)
        .children((0..CELLS).map(|n| {
            el().size(space::X1, space::X2).fill(if total == 0 {
                th.line
            } else if n < green {
                th.ok
            } else {
                th.fail
            })
        }))
}

/// How full something is, on the same eight cells as [`change_ratio`]: lit cells in `ink`, the
/// rest a hairline grey. Anything above nothing lights one cell. The figure beside it carries the
/// exact reading; the meter is presentation only.
pub fn level_meter(th: &Theme, used: u64, total: u64, ink: rune::Color) -> El {
    const CELLS: u64 = 8;
    let lit = (used.min(total) * CELLS + total / 2)
        .checked_div(total)
        .unwrap_or(0)
        .max(u64::from(used > 0 && total > 0));
    // Motion (A1): each cell's ink is a layer over the unlit cell that fades on `SETTLE`, a beat
    // later than the cell before it, so a meter fills (and empties) along its length.
    use rune::AnimExt;
    row()
        .role("presentation")
        .gap(size::PIXEL)
        .children((0..CELLS).map(|n| {
            el().size(space::X1, space::X2).fill(th.line_strong).child(
                el().size(space::X1, space::X2)
                    .fill(ink)
                    .opacity(if n < lit { 1.0 } else { 0.0 })
                    .opacity_motion(crate::theme::motion::SETTLE.delay(n as f32 * 0.02)),
            )
        }))
}

/// A single panel with an inset control strip. The input and the toolbar share
/// their outer corners so the menus can still open above the controls.
pub fn console(th: &Theme, e: El) -> El {
    glass::card_at(th, e, radius::CARD).border(1.0, th.line_strong)
}

/// The strip draws the panel's sides and foot itself: its fill reaches the panel's edge, so the
/// one outline runs unbroken round the field and its controls.
pub fn console_controls(th: &Theme, e: El) -> El {
    e.px(space::X2)
        .py(space::X2)
        .corners([radius::PIXEL, radius::PIXEL, radius::CARD, radius::CARD])
        .fill(th.well)
        .border(1.0, th.line_strong)
}

/// Keep the signal and stop control distinct, even without colour.
pub fn stop(th: &Theme, named: bool) -> El {
    let button = super::send_button(th, true, false);
    if named {
        let label = th.word("Stop");
        let width = rune::text::measure(label, &[], th.text(text::UI_STRONG), None)
            .0
            .ceil();
        button
            .w(size::SEND + (width + space::X2).max(space::X10))
            .gap(space::X1)
            .child(text::line(th, label, text::UI_STRONG).color(th.ink))
    } else {
        button
    }
}
