//! Pairing: what a person checks and copies when a device joins a fleet. The link's QR code, the
//! link itself in mono, and the six-word comparison phrase both screens show. Shared by the
//! Machines screen and onboarding, so a phrase looks the same wherever it is compared.

use rune::{El, Shape, canvas, col, el, row};

use crate::theme::{Theme, radius, space, text};

/// One QR module, in points.
pub const QR_MODULE: f32 = 4.0;
/// Modules of light margin a scanner needs around the code.
const QUIET: usize = 2;

/// The pairing link as a dark QR code on a light ground in either appearance.
/// Returns `None` when the link is too long to encode.
pub fn qr(th: &Theme, link: &str, module: f32) -> Option<El> {
    let (ground, ink) = if th.dark {
        (th.ink, th.base)
    } else {
        (th.raised, th.ink)
    };
    let label = th.word("QR code of the pairing link");
    // The countdown changes while the code stays put. Keep the drawing in the view's cache
    // so we can skip mask selection on each tick without keeping a copy of the pairing link.
    let key = rune::memo::digest(&("pairing-qr", link, module.to_bits(), ground, ink, label));
    let square = rune::memo::cached(key, || {
        let Ok(code) = qrcode::QrCode::new(link.as_bytes()) else {
            return el();
        };
        let width = code.width();
        let side = (width + 2 * QUIET) as f32 * module;
        let mut shape = Shape::new();
        // A run of dark modules is one rectangle. All runs share one layout node.
        for (y, line) in code.into_colors().chunks_exact(width).enumerate() {
            let mut x = 0;
            while x < width {
                if line[x] != qrcode::Color::Dark {
                    x += 1;
                    continue;
                }
                let start = x;
                while x < width && line[x] == qrcode::Color::Dark {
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
        canvas(shape)
            .key("pairing-qr")
            .role("img")
            .label(label)
            .size(side, side)
            .fill(ground)
            .radius(radius::PIXEL)
    });
    // Rune preserves the root key on a cache hit. Failed encodings have no key or layout slot.
    square.key_ref().is_some().then_some(square)
}

/// The comparison phrase as a readout: six numbered cells in a recessed strip, two rows of three,
/// so reading it aloud ("three, atlas") keeps its place. A person approves only when both screens
/// show the same words in the same cells.
pub fn phrase(th: &Theme, words: &str) -> El {
    use crate::theme::{brand, glass};
    let p = brand::palette(th);
    let words: Vec<&str> = words.split_whitespace().collect();
    let rows = words.chunks(3).count();
    let strip = col()
        .key("pairing-phrase")
        .role("group")
        .label(format!("{}: {}", th.word("Phrase"), words.join(" ")))
        .w_full()
        .radius(brand::RADIUS_PHRASE)
        .fill(p.well)
        .border(1., p.border)
        .children(words.chunks(3).enumerate().map(|(r, three)| {
            let line = row().w_full().children(three.iter().enumerate().map(|(c, word)| {
                let cell = row()
                    .w(0.)
                    .grow(1.)
                    .min_w(0.)
                    .px(space::X3)
                    .py(10.)
                    .gap(space::X2)
                    .center_y()
                    .child(
                        text::line(th, (r * 3 + c + 1).to_string(), brand::pixel(11., 400., 16.))
                            .color(p.muted_foreground),
                    )
                    .child(
                        text::para(th, *word, brand::geist(15., 400., 20.))
                            .color(th.ink)
                            .shrink()
                            .min_w(0.),
                    );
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_draws_the_current_link_even_when_its_length_stays_the_same() {
        let mut rt = rune::Runtime::new(
            String::new(),
            |link, _| row().children(qr(&Theme::new(true), link, QR_MODULE)),
            (256., 256.),
            rune::Env::new(true, 1.0),
        );
        for link in ["ftll://one", "ftll://one", "ftll://two"] {
            rt.update(move |s, _| *s = link.into());
            rt.frame(0.);
            let code = qrcode::QrCode::new(link).unwrap();
            let side = code.width() + 2 * QUIET;
            let (ground, runs) = rt.instances.split_first().unwrap();
            assert_eq!(
                ground.rect,
                [0., 0., side as f32 * QR_MODULE, side as f32 * QR_MODULE]
            );
            let mut modules = vec![false; side * side];
            for run in runs {
                let [x, y, w, h] = run.rect.map(|p| (p / QR_MODULE) as usize);
                assert_eq!(h, 1);
                let start = y * side + x;
                modules[start..start + w].fill(true);
            }
            for (i, dark) in modules.into_iter().enumerate() {
                let (x, y) = (i % side, i / side);
                let inside = QUIET..side - QUIET;
                let expected = inside.contains(&x)
                    && inside.contains(&y)
                    && code[(x - QUIET, y - QUIET)] == qrcode::Color::Dark;
                assert_eq!(dark, expected, "module at {x},{y}");
            }
        }
        rt.update(|s, _| *s = "a".repeat(5000));
        for _ in 0..2 {
            rt.update(|_, _| {});
            rt.frame(0.);
            assert!(rt.find("pairing-qr").is_none());
        }
    }
}
