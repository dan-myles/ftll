//! Thread messages, change counts and composer controls.
use crate::theme::{Theme, glass, radius, size, space, text};
use rune::{El, el, row};

/// Paper's outgoing prompt, aligned to the right of the reading column.
pub fn message(th: &Theme, e: El) -> El {
    e.px(15.)
        .py(10.)
        .radius(radius::BUBBLE)
        .fill(th.bubble)
        .border(1., th.line)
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

/// The field and its controls share a single outline.
pub fn console(th: &Theme, e: El) -> El {
    glass::card_at(th, e, radius::COMPOSER).border(1., crate::theme::brand::palette(th).input)
}

/// Keep the toolbar opaque even when the draft overlaps the transcript.
pub fn console_controls(th: &Theme, e: El) -> El {
    row().w_full().px(1.).pb(1.).child(
        e.w_full()
            .px(12.)
            .pt(5.)
            .pb(11.)
            .corners([radius::PIXEL, radius::PIXEL, radius::COMPOSER, radius::COMPOSER])
            .fill(th.raised),
    )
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
            .child(text::line(th, label, text::UI_STRONG).color(th.on_action))
    } else {
        button
    }
}
