//! Type: Geist for everything you read, Geist Mono for code, figures and the label voice. The
//! system text scale multiplies every size.
//!
//! Capitals and positive tracking exist in one place only: [`label`], the mono label voice that
//! names a section, a state or a step. The source lint fails `.text_case(` and `.tracking(`
//! anywhere outside this module.

use rune::{El, TextCase, TextStyle};

use super::Theme;

const TNUM: &str = "'tnum' 1";

/// Rows, meta, controls.
pub const UI: TextStyle = TextStyle::new(13.0, 400.0).lh(20.0).features(TNUM);
/// Names, the selected row, buttons.
pub const UI_STRONG: TextStyle = TextStyle::new(13.0, 500.0).lh(20.0).features(TNUM);
/// A sidebar section's name (Swarms, Threads): a step over its rows.
pub const SECTION: TextStyle = TextStyle::new(13.0, 600.0).lh(20.0).features(TNUM);
/// Prose, decisions, the composer.
pub const READ: TextStyle = TextStyle::new(14.0, 400.0).lh(22.0);
/// Option titles, plan steps that need you, markdown bold and h3.
pub const READ_STRONG: TextStyle = TextStyle::new(14.0, 550.0).lh(22.0).tracking(-0.1);
/// The approval question, markdown h1 and h2.
pub const TITLE: TextStyle = TextStyle::new(18.0, 550.0).lh(26.0).tracking(-0.4);
/// One per screen.
pub const DISPLAY: TextStyle = TextStyle::new(32.0, 550.0).lh(38.0).tracking(-1.2).features(TNUM);
/// Onboarding titles only.
pub const HERO: TextStyle = TextStyle::new(46.0, 500.0).lh(50.0).tracking(-2.0).features(TNUM);
/// Code, diff, terminal, paths, refs, commands, model ids.
pub const CODE: TextStyle = TextStyle::new(12.5, 400.0).mono().lh(20.0);
/// The label voice: Geist Mono, tracked +0.1 em, set in capitals by [`label`].
pub const LABEL: TextStyle = TextStyle::new(11.0, 500.0).mono().lh(16.0).tracking(1.1);
/// Counts, meters, times, keys in buttons: Geist with tabular figures, a step under `UI`, so
/// columns of numbers line up without a second typeface in every row.
pub const FIGURE: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0).features(TNUM);

/// Every size the type scale allows, before the system text scale.
pub const SIZES: [f32; 8] = [13.0, 14.0, 18.0, 32.0, 46.0, 12.5, 11.0, 12.0];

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

/// A section's name, a waiting thing's label, a step name, a palette group. Never a sentence,
/// never a button. Since v3.1 it is quiet sentence case in Geist at `UI` size (the caller gives
/// it `ink3`, or `signal` for what waits): hierarchy comes from colour and space, not capitals.
/// With [`Theme::capitals`] on (Settings, "Mono labels in capitals") it is v3's Geist Mono
/// capitals, tracked.
///
/// Each label carries the trace name `label`, which is how the rendered lint knows capitals
/// came from here.
pub fn label(th: &Theme, s: impl Into<String>) -> El {
    let t = rune::text(s).trace_name(LABEL_TRACE).nowrap();
    if th.capitals {
        t.font(th.text(LABEL)).text_case(TextCase::Uppercase)
    } else {
        t.font(th.text(UI))
    }
}

/// The trace name every [`label`] carries.
pub const LABEL_TRACE: &str = "label";
