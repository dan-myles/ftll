//! The FTLL mark: four pixel letters with 2-pixel strokes, and the last L's foot running on as a
//! dithered wake. Faster than light, leaving a trail of dither. One bitmap, drawn two ways: as
//! plain rects (the sidebar, the title row, anywhere small and still) and by the dither shader
//! (onboarding, where it resolves out of the field).
//!
//! Letters are `ink`, the wake `ink2`. The mark is never amber: amber means "waiting".

use rune::{Color, El, el};

/// 41 columns by 9 rows. `#` is a pixel. Columns `WAKE_FROM` and on are the wake: they thin out
/// column by column in Bayer order.
pub const ROWS: [&str; 9] = [
    "######..######..##......##...............",
    "######..######..##......##...............",
    "##........##....##......##...............",
    "#####.....##....##......##...............",
    "#####.....##....##......##...............",
    "##........##....##......##...............",
    "##........##....##......##...............",
    "##........##....######..#################",
    "##........##....######..#################",
];

pub const COLS: usize = 41;
pub const H: usize = 9;
/// Where the letters end and the wake begins.
pub const WAKE_FROM: usize = 30;
/// The letters alone, for the menu bar: the wake left off. The last L keeps its foot, as wide as
/// the first L's.
pub const LETTERS: usize = WAKE_FROM;

/// Points per pixel in the sidebar and the title row.
pub const SMALL: f32 = 1.5;
/// Points per pixel of the brand in the titlebar: a touch under the type's cap height, so the
/// wordmark sits in the band rather than shouting from it.
pub const BRAND: f32 = 1.25;
/// Points per pixel in the onboarding hero.
pub const HERO: f32 = 6.0;
/// Points per pixel in the onboarding finish band.
pub const BAND: f32 = 4.0;

/// The mark's size in points at `px` points per pixel: the letters, since v3.1 drops the wake.
pub fn size(px: f32) -> (f32, f32) {
    (LETTERS as f32 * px, H as f32 * px)
}

/// How much of a wake column survives, 1 at its start down to a few pixels at the end.
pub fn wake_keep(c: usize) -> f32 {
    (1.0 - (c as f32 - (WAKE_FROM as f32 - 1.0)) / (COLS - WAKE_FROM + 1) as f32).clamp(0.06, 1.0)
}

/// Columns per shader sample: a 24-bit row of pixels is stored exactly in an f32.
pub const CHUNK: usize = 24;

/// The letters as shader samples: chunk k (columns 24k..24k+23) of row r at `[k * 9 + r]`. The
/// wake's columns are left out: v3.1's logo has no trail.
pub fn samples() -> [f32; SAMPLES] {
    let mut s = [0f32; SAMPLES];
    for (r, line) in ROWS.iter().enumerate() {
        for (c, ch) in line.chars().enumerate().take(LETTERS) {
            if ch == '#' {
                let k = c / CHUNK;
                let bits = s[k * H + r] as u32 | (1 << (CHUNK - 1 - c % CHUNK));
                s[k * H + r] = bits as f32;
            }
        }
    }
    s
}

/// How many samples a dither slot carries.
pub const SAMPLES: usize = 24;

/// The 4 by 4 Bayer threshold at sub-pixel `(row, col)`, in 0..1: a sub-pixel is drawn where its
/// threshold is under the density wanted.
pub fn bayer(row: usize, col: usize) -> f32 {
    (BAYER4[row % 4][col % 4] as f32 + 0.5) / 16.0
}

const BAYER4: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// The mark as rects, `px` points per pixel. Letter runs merge into one rect per row; each wake
/// pixel is a 2 by 2 of sub-pixels kept in Bayer order, the same gesture the shader makes.
/// `wake: false` draws the letters alone.
pub fn rects(px: f32, ink: Color, wake_ink: Color, wake: bool) -> El {
    let cols = if wake { COLS } else { LETTERS };
    let mut m = el()
        .key("ftll-mark")
        .role("img")
        .label("FTLL")
        .size(cols as f32 * px, H as f32 * px);
    for (r, line) in ROWS.iter().enumerate() {
        let bytes = line.as_bytes();
        let mut c = 0;
        while c < cols {
            if bytes[c] != b'#' {
                c += 1;
                continue;
            }
            if c >= WAKE_FROM {
                let keep = wake_keep(c);
                for sy in 0..2 {
                    for sx in 0..2 {
                        let t = (BAYER4[(r * 2 + sy) % 4][(c * 2 + sx) % 4] as f32 + 0.5) / 16.0;
                        if t < keep {
                            m = m.child(
                                el().absolute(
                                    c as f32 * px + sx as f32 * px / 2.0,
                                    r as f32 * px + sy as f32 * px / 2.0,
                                )
                                .size(px / 2.0, px / 2.0)
                                .fill(wake_ink),
                            );
                        }
                    }
                }
                c += 1;
                continue;
            }
            let start = c;
            while c < WAKE_FROM.min(cols) && bytes[c] == b'#' {
                c += 1;
            }
            m = m.child(
                el().absolute(start as f32 * px, r as f32 * px)
                    .size((c - start) as f32 * px, px)
                    .fill(ink),
            );
        }
    }
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_letters_round_trip_through_their_samples_and_the_wake_is_left_out() {
        let s = samples();
        for (r, line) in ROWS.iter().enumerate() {
            assert_eq!(line.len(), COLS);
            for (c, ch) in line.chars().enumerate() {
                let bits = s[(c / CHUNK) * H + r] as u32;
                assert_eq!(
                    (bits >> (CHUNK - 1 - c % CHUNK)) & 1 == 1,
                    ch == '#' && c < LETTERS,
                    "row {r} col {c}"
                );
            }
        }
    }

    #[test]
    fn the_wake_thins_toward_its_end() {
        let keeps: Vec<f32> = (WAKE_FROM..COLS).map(wake_keep).collect();
        assert!(keeps.windows(2).all(|w| w[1] <= w[0]));
        assert!(keeps[0] > 0.9 && *keeps.last().unwrap() < 0.2);
    }
}
