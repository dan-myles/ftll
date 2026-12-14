//! Type: Space Grotesk for everything you read, JetBrains Mono for code, figures and the label voice. The
//! system text scale multiplies every size.
//!
//! [`caption`] sets instrument annotations. [`label`] handles the optional capital letters that
//! name a section, a state or a step. The source lint fails `.text_case(` and `.tracking(`
//! anywhere outside this module.

use rune::{El, TextCase, TextStyle};

use super::Theme;

const TNUM: &str = "'tnum' 1";

/// Rows, meta, controls.
pub const UI: TextStyle = TextStyle::new(13.0, 470.0).lh(20.0).features(TNUM);
/// Names, the selected row, buttons.
pub const UI_STRONG: TextStyle = TextStyle::new(13.0, 610.0).lh(20.0).features(TNUM);
/// A sidebar section's name (Swarms, Threads): a step over its rows.
pub const SECTION: TextStyle = TextStyle::new(13.0, 660.0).lh(20.0).features(TNUM);
/// Prose, decisions, the composer.
pub const READ: TextStyle = TextStyle::new(15.0, 430.0).lh(24.0).features(TNUM);
/// Option titles, plan steps that need you, markdown bold and h3.
pub const READ_STRONG: TextStyle = TextStyle::new(15.0, 610.0).lh(24.0).tracking(-0.1).features(TNUM);
/// The approval question, markdown h1 and h2.
pub const TITLE: TextStyle = TextStyle::new(20.0, 610.0)
    .lh(28.0)
    .tracking(-0.55)
    .features(TNUM);
/// One per screen.
pub const DISPLAY: TextStyle = TextStyle::new(32.0, 640.0).lh(38.0).tracking(-1.2).features(TNUM);
/// Onboarding titles only.
pub const HERO: TextStyle = TextStyle::new(56.0, 650.0).lh(56.0).tracking(-2.4).features(TNUM);
/// Code, diff, terminal, paths, refs, commands, model ids.
pub const CODE: TextStyle = TextStyle::new(12.0, 400.0).mono().lh(20.0);
/// The label voice: JetBrains Mono, tracked +0.1 em, set in capitals by [`label`].
pub const LABEL: TextStyle = TextStyle::new(11.0, 500.0).mono().lh(16.0).tracking(1.1);
/// Compact prose, key hints and tabular figures in tight layouts.
pub const FIGURE: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0).features(TNUM);
/// Short instrument readings and timestamps.
pub const READING: TextStyle = TextStyle::new(11.0, 500.0).mono().lh(16.0);

/// Every size the type scale allows, before the system text scale.
pub const SIZES: [f32; 7] = [
    UI.size,
    READ.size,
    TITLE.size,
    DISPLAY.size,
    HERO.size,
    LABEL.size,
    FIGURE.size,
];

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
/// never a button. Since v3.1 it is quiet sentence case in Space Grotesk at `UI` size (the caller gives
/// it `ink3`, or `signal` for what waits): hierarchy comes from colour and space, not capitals.
/// With [`Theme::capitals`] on (Settings, "Mono labels in capitals") it is v3's JetBrains Mono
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

/// A short instrument caption, with just enough spacing to separate the figures.
pub const CAPTION_TRACE: &str = "instrument-caption";
pub const CAPTION: TextStyle = READING.tracking(0.35);

pub fn caption(th: &Theme, s: impl Into<String>) -> El {
    clipped(th, s, CAPTION).trace_name(CAPTION_TRACE).color(th.ink3)
}

/// A caption for a figure (a time, a count, a number) that holds its width: the words around it
/// give way first, and it never truncates.
pub fn figure(th: &Theme, s: impl Into<String>) -> El {
    line(th, s, CAPTION).trace_name(CAPTION_TRACE).color(th.ink3)
}
