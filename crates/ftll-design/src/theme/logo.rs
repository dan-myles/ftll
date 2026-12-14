//! FTLL's logo: the candidates the v3.1 logo tournament judged (docs/DESIGN.md §13), each drawn
//! natively (vector paths, pixel rects or Space Grotesk set by hand), and the winner, [`WINNER`], which
//! the brand slot, the app icon and the onboarding hero draw.
//!
//! Every candidate has the same three renderings: [`lockup`] (the sidebar's brand slot, a line of
//! text tall), [`app_icon`] (a rounded tile, always on the dark ground) and [`hero`] (onboarding).

use rune::{Color, El, Shape, TextStyle, canvas, el, row};

use super::{Theme, mark, space};

/// A logo direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Candidate {
    /// "FTLL" in Space Grotesk 650, tracked in: the name, set with care, nothing else.
    Wordmark,
    /// "ftll" in Space Grotesk 600, tracked tight: quieter, closer to a command.
    Lower,
    /// An italic F of three slanted bars beside the wordmark: the letter leaning forward.
    ItalicF,
    /// Three slanted bars, shorter as they go: light streaks at speed, beside "ftll".
    Streaks,
    /// The slanted F reversed out of a rounded tile, the tile doubling as the app icon.
    Tile,
    /// v3's pixel FTLL without its trail.
    Pixel,
    /// v3's pixel FTLL with its dither trail: the mark the user called dumb, kept as control.
    PixelTrail,
    /// A 5 by 7 pixel F with a three-pixel trail, beside the wordmark.
    PixelF,
}

impl Candidate {
    pub const ALL: [Candidate; 8] = [
        Candidate::Wordmark,
        Candidate::Lower,
        Candidate::ItalicF,
        Candidate::Streaks,
        Candidate::Tile,
        Candidate::Pixel,
        Candidate::PixelTrail,
        Candidate::PixelF,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Candidate::Wordmark => "wordmark",
            Candidate::Lower => "lower",
            Candidate::ItalicF => "italic-f",
            Candidate::Streaks => "streaks",
            Candidate::Tile => "tile",
            Candidate::Pixel => "pixel",
            Candidate::PixelTrail => "pixel-trail",
            Candidate::PixelF => "pixel-f",
        }
    }
}

/// The tournament's finalists, marked on the contact sheet.
pub const FINALISTS: &[Candidate] = &[Candidate::Streaks, Candidate::Tile, Candidate::PixelF];

/// The logo FTLL ships. The tournament's winner: the pixel letters as the wordmark, the pixel F
/// with its dithered trail as the app icon.
pub const WINNER: Candidate = Candidate::PixelF;

/// The italic F: a slanted stem and two slanted arms, on a 24 grid.
const ITALIC_F: &str = "M8.4 3 H20.8 L20 7 H11.8 L11.2 10 H17.6 L16.8 14 H10.4 L8.8 21 H4.4 Z";
/// Three streaks, each shorter and later than the one above, on a 24 grid.
const STREAKS: &str =
    "M6.6 3.5 H22.5 L21.2 8.5 H5.3 Z M10.4 11 H20.4 L19.6 14 H9.6 Z M14 16.5 H18.6 L18.2 18 H13.6 Z";

fn path(d: &'static str, c: Color, side: f32) -> El {
    canvas(Shape::new().view_box(24.0, 24.0).fill_svg(d, c)).size(side, side)
}

/// The wordmark at cap height `h`, in `c`: Space Grotesk set by hand, so it tracks with its size.
fn word(text: &str, h: f32, weight: f32, track: f32, c: Color) -> El {
    // Space Grotesk's cap height is 0.70 of its size.
    let size = h / 0.70;
    rune::text(text)
        .font(TextStyle::new(size, weight).lh(size).tracking(size * track))
        .color(c)
        .nowrap()
}

/// The pixel F: the wordmark's own F (2-pixel strokes, columns 0 to 5 of [`mark::ROWS`]), with a
/// trail of four columns behind its foot, thinning in Bayer order as the mark's wake does.
fn pixel_f(px: f32, c: Color, trail: Color, with_trail: bool) -> El {
    const TRAIL: usize = 4;
    let lead = if with_trail { TRAIL } else { 0 };
    let mut m = el()
        .role("img")
        .label("FTLL")
        .size((6 + lead) as f32 * px, mark::H as f32 * px);
    for (y, line) in mark::ROWS.iter().enumerate() {
        let bytes = &line.as_bytes()[..6];
        let mut x = 0;
        while x < bytes.len() {
            if bytes[x] != b'#' {
                x += 1;
                continue;
            }
            let start = x;
            while x < bytes.len() && bytes[x] == b'#' {
                x += 1;
            }
            m = m.child(
                el().absolute((start + lead) as f32 * px, y as f32 * px)
                    .size((x - start) as f32 * px, px)
                    .fill(c),
            );
        }
    }
    if with_trail {
        // Behind the stem's two foot rows: densest beside it, a few sub-pixels at the far end.
        for col in 0..TRAIL {
            let keep = (col as f32 + 1.0) / (TRAIL as f32 + 1.0);
            for row in mark::H - 2..mark::H {
                for sy in 0..2 {
                    for sx in 0..2 {
                        if mark::bayer(row * 2 + sy, col * 2 + sx) < keep {
                            m = m.child(
                                el().absolute(
                                    col as f32 * px + sx as f32 * px / 2.0,
                                    row as f32 * px + sy as f32 * px / 2.0,
                                )
                                .size(px / 2.0, px / 2.0)
                                .fill(trail),
                            );
                        }
                    }
                }
            }
        }
    }
    m
}

/// The candidate at height `h` (the brand slot's line), letters in `ink`, quieter parts in `ink2`.
pub fn lockup(c: Candidate, h: f32, ink: Color, ink2: Color) -> El {
    let cap = h * 0.72;
    let gap = h * 0.4;
    match c {
        Candidate::Wordmark => word("FTLL", cap, 650.0, -0.02, ink),
        Candidate::Lower => word("ftll", cap * 1.05, 600.0, -0.05, ink),
        Candidate::ItalicF => row()
            .gap(gap)
            .center_y()
            .child(path(ITALIC_F, ink, h))
            .child(word("FTLL", cap, 650.0, -0.02, ink)),
        Candidate::Streaks => row()
            .gap(gap)
            .center_y()
            .child(path(STREAKS, ink, h))
            .child(letters(cap, ink, ink2)),
        Candidate::Tile => row()
            .gap(gap)
            .center_y()
            .child(tile(h, ink, inverse(ink)))
            .child(letters(cap, ink, ink2)),
        Candidate::Pixel => mark::rects(h / 9.0, ink, ink2, false),
        Candidate::PixelTrail => mark::rects(h / 9.0, ink, ink2, true),
        // The wordmark alone: the F mark is the app icon's, so the header never reads "F FTLL".
        Candidate::PixelF => letters(cap, ink, ink2),
    }
}

/// FTLL in the mark's pixel letters at cap height `cap`, without the wake: the wordmark the
/// finalists share.
fn letters(cap: f32, ink: Color, ink2: Color) -> El {
    mark::rects(cap / 9.0, ink, ink2, false)
}

/// The ground under `ink`: what a mark reversed out of an ink tile is drawn in.
fn inverse(ink: Color) -> Color {
    let dark = Theme::new(true);
    if ink == dark.ink {
        dark.base
    } else {
        Theme::new(false).base
    }
}

/// The slanted F reversed out of a rounded `fill` tile `side` square.
fn tile(side: f32, fill: Color, mark_ink: Color) -> El {
    el().size(side, side)
        .radius(side * 0.24)
        .fill(fill)
        .center()
        .child(path(ITALIC_F, mark_ink, side * 0.7))
}

/// The app icon's canvas, in pixels: macOS's icon grid is 1024 square.
pub const ICON_CANVAS: f32 = 1024.0;
/// The tile inside [`ICON_CANVAS`]: macOS's grid sets an app icon's body 824 square, 100 in from
/// every edge.
pub const ICON_TILE: f32 = 824.0;
/// The tile's corner radius, as a fraction of its side (`scripts/app-icon.sh` masks the same
/// rounded rectangle).
pub const ICON_RADIUS: f32 = 0.225;

/// The app icon, `side` square: the candidate's mark on the dark ground in a rounded tile, the
/// same in either appearance.
pub fn app_icon(c: Candidate, side: f32) -> El {
    let dark = Theme::new(true);
    let (ground, ink, ink2) = (dark.base, dark.ink, dark.ink2);
    let tile_el = el()
        .size(side, side)
        .radius(side * ICON_RADIUS)
        .fill(ground)
        .border(1.0, dark.line_strong)
        .center();
    let inner = side * 0.56;
    let mark = match c {
        Candidate::Wordmark => word("FTLL", inner * 0.34, 650.0, -0.02, ink),
        Candidate::Lower => word("ftll", inner * 0.4, 600.0, -0.05, ink),
        Candidate::ItalicF | Candidate::Tile => path(ITALIC_F, ink, inner),
        Candidate::Streaks => path(STREAKS, ink, inner),
        Candidate::Pixel => mark::rects(inner / 41.0 * 1.1, ink, ink2, false),
        Candidate::PixelTrail => mark::rects(inner / 41.0 * 1.1, ink, ink2, true),
        // Centred as one unit, trail and F together, a little larger than the others: it is
        // the only mark drawn on the pixel grid, and the grid needs the size to read.
        // Centred by eye: the trail's sparse pixels weigh less than the F, so the pair sits a
        // pixel and a half left of the box's centre.
        Candidate::PixelF => {
            let px = inner * 1.15 / 10.0;
            pixel_f(px, ink, ink, true).mr(3.0 * px)
        }
    };
    tile_el.child(mark)
}

/// The onboarding hero's logo: the lockup at display size.
pub fn hero(th: &Theme, c: Candidate) -> El {
    lockup(c, 56.0, th.ink, th.ink2)
}

/// The brand slot's logo in `th`, `h` tall.
pub fn brand(th: &Theme, h: f32) -> El {
    lockup(WINNER, h, th.ink, th.ink2)
}

/// The width the hero lockup takes beside its gap, for layouts that centre it.
pub const HERO_GAP: f32 = space::X6;
