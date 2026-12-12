//! Lookout's thread controls. The dish signs an agent's work. A file's tiny
//! histogram shows the split between additions and deletions, never an estimate.
use crate::theme::{Theme, glass, radius, size, space, text};
use rune::{Color, El, Shape, canvas, el, row};

/// A stepped silhouette of the dish on the ridge, drawn on a ten-pixel grid.
pub fn dish(ink: Color) -> El {
    const DISH: &str = "M0 1h1v1h1v1h1v1h1v1h1v1h1v1H3V6H2V5H1V4H0Z
        M3 7h2v1H3Z M2 8h1v1H2Z M5 8h1v1H5Z M1 9h6v1H1Z
        M5 2h1v1H5Z M6 1h1v1H6Z M7 0h2v2H7Z";
    canvas(Shape::new().view_box(10.0, 10.0).fill_svg(DISH, ink))
        .role("presentation")
        .size(space::X5, space::X5)
}

/// A prompt on the right keeps the square corner pointing at its author.
pub fn message(th: &Theme, e: El) -> El {
    e.px(space::X4)
        .py(space::X3)
        .corners([radius::FLOAT, radius::CHIP, radius::FLOAT, radius::FLOAT])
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

/// A single panel with an inset control strip. The input and the toolbar share
/// their outer corners so the menus can still open above the controls.
pub fn console(th: &Theme, e: El) -> El {
    glass::card_at(th, e, radius::CARD).border(1.0, th.line_strong)
}

pub fn console_controls(th: &Theme, e: El) -> El {
    e.px(space::X2)
        .py(space::X2)
        .corners([radius::PIXEL, radius::PIXEL, radius::CARD, radius::CARD])
        .fill(th.panel)
        .border_sides(glass::TOP, th.line)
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
