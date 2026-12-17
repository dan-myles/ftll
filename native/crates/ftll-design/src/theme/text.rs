//! Geist for words, Geist Mono for code and data, Geist Pixel for display figures.
//! The system text scale multiplies every size. Labels and captions keep their original case.

use rune::{El, TextStyle};

use super::Theme;

const TNUM: &str = "'tnum' 1";

/// ThreadRow, GroupHead and TitleBar in Paper.
pub const LIST_TITLE: TextStyle = super::brand::geist(14., 400., 19.);
pub const LIST_STRONG: TextStyle = super::brand::geist(14., 500., 19.);
pub const LIST_META: TextStyle = super::brand::mono(12., 400., 17.);
pub const GROUP: TextStyle = super::brand::geist(13., 500., 17.);
pub const BAR_TITLE: TextStyle = super::brand::geist(13., 500., 20.);
/// Tabular counts in the search result detail.
pub const RESULT_VALUE: TextStyle = super::brand::mono(28., 400., 42.).tracking(-0.98);
/// First contact and connection recovery in Paper 03 and 23.
pub const CONTACT: TextStyle = super::brand::geist(30., 480., 45.).tracking(-0.84);
pub const DIAL: TextStyle = super::brand::geist(26., 450., 39.).tracking(-0.65);
pub const DEVICE_TITLE: TextStyle = super::brand::PANEL_TITLE.tracking(-0.42);
pub const FLEET_HEAD: TextStyle = super::brand::geist(29., 480., 43.).tracking(-0.812);
/// Modal sheet heading in Paper 06.
pub const SHEET_TITLE: TextStyle = super::brand::geist(25., 510., 37.).tracking(-0.7);
/// The document name in the artifact reader.
pub const ARTIFACT_TITLE: TextStyle = super::brand::geist(23., 480., 35.).tracking(-0.644);
/// Home and Inbox in Paper.
pub const HOME_HEAD: TextStyle = super::brand::geist(32., 450., 48.).tracking(-1.12);
pub const HOME_SECTION: TextStyle = super::brand::SECTION;
pub const HOME_ROW: TextStyle = super::brand::geist(15., 500., 23.);
pub const NEW_THREAD_HEAD: TextStyle = HOME_HEAD.lh(40.);
pub const NEW_THREAD_TITLE: TextStyle = HOME_ROW;
pub const NEW_THREAD_META: TextStyle = super::brand::geist(13., 400., 20.);
pub const NEW_THREAD_TIME: TextStyle = super::brand::mono(12., 400., 18.);
pub const EMPTY_HEAD: TextStyle = super::brand::geist(30., 480., 45.).tracking(-0.84);
/// Rows, meta, controls.
pub const UI: TextStyle = TextStyle::new(13.0, 470.0).lh(20.0).features(TNUM);
/// Names, the selected row, buttons.
pub const UI_STRONG: TextStyle = TextStyle::new(13.0, 610.0).lh(20.0).features(TNUM);
/// A sidebar section's name (Swarms, Threads): a step over its rows.
pub const SECTION: TextStyle = TextStyle::new(13.0, 660.0).lh(20.0).features(TNUM);
/// Paper 13. Replies, the editor and activity rows have different line heights.
pub const REPLY: TextStyle = super::brand::geist(15., 400., 23.);
pub const EDITOR: TextStyle = super::brand::geist(16., 400., 24.);
pub const SCRIPT_MENU: TextStyle = super::brand::geist(14., 450., 21.);
pub const SCRIPT_TITLE: TextStyle = super::brand::geist(15., 510., 23.);
pub const ACTIVITY: TextStyle = super::brand::geist(14., 400., 21.);
pub const TURN_TITLE: TextStyle = super::brand::geist(15., 500., 23.);
pub const IMAGE_TITLE: TextStyle = super::brand::geist(24., 480., 36.).tracking(-0.672);
pub const GUIDE_TITLE: TextStyle = super::brand::geist(22., 480., 33.).tracking(-0.616);
pub const PATCH: TextStyle = super::brand::mono(13., 400., 23.);
pub const AUTHOR: TextStyle = super::brand::geist(14., 550., 21.);
pub const TIME: TextStyle = super::brand::geist(12., 400., 18.);
pub const TURN_DETAIL: TextStyle = super::brand::geist(13., 400., 20.);
pub const TURN_META: TextStyle = super::brand::mono(12., 400., 18.);
/// Prose and decisions.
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
/// A caption in sentence case, as in the Paper guide.
pub const CAPTION: TextStyle = TextStyle::new(12.5, 500.0).lh(18.0).features(TNUM);
/// Compact prose, key hints and tabular figures in tight layouts.
pub const FIGURE: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0).features(TNUM);
/// Short instrument readings and timestamps.
pub const READING: TextStyle = TextStyle::new(11.0, 500.0).mono().lh(16.0);

/// Every size the type scale allows, before the system text scale.
pub const SIZES: [f32; 31] = [
    29.,
    CONTACT.size,
    DIAL.size,
    SHEET_TITLE.size,
    super::brand::SECTION.size,
    super::brand::PANEL_TITLE.size,
    super::brand::PROJECT_NAME.size,
    ARTIFACT_TITLE.size,
    GUIDE_TITLE.size,
    // Construct inspector, inline decision, Pause and the return brief.
    17.,
    24.,
    26.,
    34.,
    EMPTY_HEAD.size,
    // Paper heading, onboarding, body and Pixel specimens.
    14.,
    18.,
    RESULT_VALUE.size,
    40.,
    44.,
    48.,
    72.,
    96.,
    120.,
    UI.size,
    READ.size,
    TITLE.size,
    DISPLAY.size,
    HERO.size,
    CAPTION.size,
    READING.size,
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

/// A section name, step or palette group. The caller supplies the colour.
pub fn label(th: &Theme, s: impl Into<String>) -> El {
    line(th, s, UI).trace_name(LABEL_TRACE)
}

/// The trace name every [`label`] carries.
pub const LABEL_TRACE: &str = "label";

pub const CAPTION_TRACE: &str = "caption";

pub fn caption(th: &Theme, s: impl Into<String>) -> El {
    clipped(th, s, CAPTION).trace_name(CAPTION_TRACE).color(th.ink3)
}

/// A caption for a figure (a time, a count, a number) that holds its width: the words around it
/// give way first, and it never truncates.
pub fn figure(th: &Theme, s: impl Into<String>) -> El {
    line(th, s, READING).color(th.ink3)
}

/// A message as a sentence, for errors and notices from a machine or a vault: trimmed, a capital
/// first, and a full stop unless it ends in one already (`.`, `!` or `?`). Nothing at all reads
/// "Something went wrong."
pub fn sentence(message: &str) -> String {
    let message = message.trim();
    let mut chars = message.chars();
    let mut out = match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect::<String>(),
        None => return "Something went wrong.".into(),
    };
    if !out.ends_with(['.', '!', '?']) {
        out.push('.');
    }
    out
}

#[cfg(test)]
mod tests {
    /// Every screen words a machine's error the same way.
    #[test]
    fn a_message_reads_as_one_sentence() {
        assert_eq!(super::sentence("  no such repo "), "No such repo.");
        assert_eq!(super::sentence("Already there."), "Already there.");
        assert_eq!(super::sentence("is it running?"), "Is it running?");
        assert_eq!(super::sentence("étoile refused"), "Étoile refused.");
        assert_eq!(super::sentence(" \n"), "Something went wrong.");
    }
}
