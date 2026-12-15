//! Pairing: what a person checks and copies when a device joins a fleet. The link's QR code, the
//! link itself in mono, and the six-word comparison phrase both screens show. Shared by the
//! Machines screen and onboarding, so a phrase looks the same wherever it is compared.

use rune::{El, Shape, canvas, col, el, row};

use crate::theme::{Theme, radius, space, text};

/// One QR module, in points: a 33-module code (a pairing link) is 165 pt with its quiet zone.
pub const QR_MODULE: f32 = 4.0;
/// Modules of light margin a scanner needs around the code.
const QUIET: usize = 2;

/// `link` as a QR code, dark modules on a light ground in either appearance (scanners read dark
/// on light best), `module` points per module. The dark modules are one canvas: each row's runs
/// are a rect in one node, so the code costs layout one leaf, not a few hundred. `None` when the
/// text is too long for a code.
pub fn qr(th: &Theme, link: &str, module: f32) -> Option<El> {
    let (width, dark) = encoded(link)?;
    let (ground, ink) = if th.dark {
        (th.ink, th.base)
    } else {
        (th.raised, th.ink)
    };
    let side = (width + 2 * QUIET) as f32 * module;
    let mut shape = Shape::new();
    for y in 0..width {
        let mut x = 0;
        while x < width {
            if !dark[y * width + x] {
                x += 1;
                continue;
            }
            let start = x;
            while x < width && dark[y * width + x] {
                x += 1;
            }
            shape = shape.rect(
                [
                    (start + QUIET) as f32 * module,
                    (y + QUIET) as f32 * module,
                    (x - start) as f32 * module,
                    module,
                ],
                ink,
            );
        }
    }
    Some(
        el().key("pairing-qr")
            .role("img")
            .label(th.word("QR code of the pairing link"))
            .size(side, side)
            .fill(ground)
            .radius(radius::PIXEL)
            .child(canvas(shape).size(side, side)),
    )
}

/// `link`'s modules, dark or not, row by row, and the code's width. Encoding tries every mask
/// (about 0.75 ms, measured 2026-12-15), and a dialog builds again on each change while its link
/// stays the same, so the last link's modules are kept.
fn encoded(link: &str) -> Option<(usize, std::rc::Rc<[bool]>)> {
    type Last = Option<(String, usize, std::rc::Rc<[bool]>)>;
    thread_local! {
        static LAST: std::cell::RefCell<Last> = const { std::cell::RefCell::new(None) };
    }
    LAST.with_borrow_mut(|last| {
        if let Some((kept, width, dark)) = last.as_ref()
            && kept == link
        {
            return Some((*width, dark.clone()));
        }
        let code = qrcode::QrCode::new(link.as_bytes()).ok()?;
        let width = code.width();
        let dark: std::rc::Rc<[bool]> = code
            .to_colors()
            .into_iter()
            .map(|c| c == qrcode::Color::Dark)
            .collect();
        *last = Some((link.to_owned(), width, dark.clone()));
        Some((width, dark))
    })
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
