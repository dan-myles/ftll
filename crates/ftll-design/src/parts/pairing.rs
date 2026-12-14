//! Pairing: what a person checks and copies when a device joins a fleet. The link's QR code, the
//! link itself in mono, and the six-word comparison phrase both screens show. Shared by the
//! Machines screen and onboarding, so a phrase looks the same wherever it is compared.

use rune::{El, col, el, row};

use crate::theme::{Theme, radius, space, text};

/// One QR module, in points: a 33-module code (a pairing link) is 165 pt with its quiet zone.
pub const QR_MODULE: f32 = 4.0;
/// Modules of light margin a scanner needs around the code.
const QUIET: usize = 2;

/// `link` as a QR code, dark modules on a light ground in either appearance (scanners read dark
/// on light best), `module` points per module. Each row's dark runs are one rect, so a code is
/// a few hundred instances. `None` when the text is too long for a code.
pub fn qr(th: &Theme, link: &str, module: f32) -> Option<El> {
    let code = qrcode::QrCode::new(link.as_bytes()).ok()?;
    let width = code.width();
    let colors = code.to_colors();
    let (ground, ink) = if th.dark {
        (th.ink, th.base)
    } else {
        (th.raised, th.ink)
    };
    let side = (width + 2 * QUIET) as f32 * module;
    let mut square = el()
        .key("pairing-qr")
        .role("img")
        .label(th.word("QR code of the pairing link"))
        .size(side, side)
        .fill(ground)
        .radius(radius::PIXEL);
    for y in 0..width {
        let mut x = 0;
        while x < width {
            if colors[y * width + x] != qrcode::Color::Dark {
                x += 1;
                continue;
            }
            let start = x;
            while x < width && colors[y * width + x] == qrcode::Color::Dark {
                x += 1;
            }
            square = square.child(
                el().absolute((start + QUIET) as f32 * module, (y + QUIET) as f32 * module)
                    .size((x - start) as f32 * module, module)
                    .fill(ink),
            );
        }
    }
    Some(square)
}

/// The comparison phrase as a readout: six numbered cells in a recessed strip, two rows of three,
/// so reading it aloud ("three, atlas") keeps its place. A person approves only when both screens
/// show the same words in the same cells.
pub fn phrase(th: &Theme, words: &str) -> El {
    use crate::theme::glass;
    let words: Vec<&str> = words.split_whitespace().collect();
    let rows = words.chunks(3).count();
    let strip = crate::theme::instrument::strip(
        th,
        col().key("pairing-phrase").role("group").label(format!(
            "{}: {}",
            th.word("Phrase"),
            words.join(" ")
        )),
    )
    .children(words.chunks(3).enumerate().map(|(r, three)| {
        let line = row().children(three.iter().enumerate().map(|(c, word)| {
            let cell = row()
                .w(space::X12 * 3.0)
                .px(space::X3)
                .py(space::X2)
                .gap(space::X2)
                .center_y()
                .child(text::figure(th, (r * 3 + c + 1).to_string()))
                .child(text::line(th, *word, text::CODE).color(th.ink));
            if c + 1 < three.len() {
                cell.border_sides(glass::RIGHT, th.line)
            } else {
                cell
            }
        }));
        if r + 1 < rows {
            line.border_sides(glass::BOTTOM, th.line)
        } else {
            line
        }
    }));
    // A row around it keeps the strip at its cells' width inside a stretching column.
    row().w_full().child(strip)
}

/// The link as text to copy: mono, cut at the field's width with the whole of it in the label.
pub fn link_text(th: &Theme, link: &str) -> El {
    el().key("pairing-link")
        .role("textbox")
        .label(link.to_owned())
        .w_full()
        .min_w(0.0)
        .px(space::X3)
        .py(space::X2)
        .radius(radius::CONTROL)
        .fill(th.well)
        .border(1.0, th.line)
        .child(text::clipped(th, link, text::CODE).color(th.ink2).w_full())
}
