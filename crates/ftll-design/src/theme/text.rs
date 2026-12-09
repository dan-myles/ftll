//! Type: Geist for everything, Geist Mono for code. Five sizes and 12.5 mono; nothing in
//! capitals, no positive tracking. The system text scale multiplies every size.

use rune::{El, TextStyle};

use super::Theme;

const TNUM: &str = "'tnum' 1";

/// Chrome: rows, labels, menus, meta.
pub const UI: TextStyle = TextStyle::new(13.0, 400.0).lh(20.0).features(TNUM);
/// Selected, waiting, button labels, names.
pub const UI_STRONG: TextStyle = TextStyle::new(13.0, 500.0).lh(20.0).features(TNUM);
/// Transcript prose, decisions, composer, plan steps.
pub const READ: TextStyle = TextStyle::new(15.0, 400.0).lh(24.0);
/// Approval titles, option titles, markdown bold and h3.
pub const READ_STRONG: TextStyle = TextStyle::new(15.0, 600.0).lh(24.0).tracking(-0.1);
/// Section names, markdown h1 and h2.
pub const TITLE: TextStyle = TextStyle::new(20.0, 600.0).lh(28.0).tracking(-0.4);
/// One per screen: the thing the commander must see.
pub const DISPLAY: TextStyle = TextStyle::new(34.0, 600.0).lh(40.0).tracking(-1.2).features(TNUM);
/// Onboarding only: one line per screen.
pub const HERO: TextStyle = TextStyle::new(44.0, 600.0).lh(48.0).tracking(-1.8).features(TNUM);
/// Code, diff, terminal, paths, refs, model ids.
pub const CODE: TextStyle = TextStyle::new(12.5, 400.0).mono().lh(20.0);
/// The digit inside the count pill: the one size off the scale.
pub const COUNT: TextStyle = TextStyle::new(11.5, 600.0).lh(16.0).features(TNUM);

/// Every size the type scale allows, before the system text scale.
pub const SIZES: [f32; 7] = [13.0, 15.0, 20.0, 34.0, 44.0, 12.5, 11.5];

/// One line that never wraps, at the system text size.
pub fn line(th: &Theme, s: impl Into<String>, style: TextStyle) -> El {
    rune::text(s).font(th.text(style)).nowrap()
}

/// A line that truncates with an ellipsis where it runs out of room.
pub fn clipped(th: &Theme, s: impl Into<String>, style: TextStyle) -> El {
    rune::text(s).font(th.text(style)).truncate()
}

/// Running text that wraps.
pub fn para(th: &Theme, s: impl Into<String>, style: TextStyle) -> El {
    rune::text(s).font(th.text(style)).wrap()
}

/// The one `DISPLAY` line a screen has: it wraps rather than run off the column.
pub fn display(th: &Theme, s: impl Into<String>) -> El {
    para(th, s, DISPLAY)
}
