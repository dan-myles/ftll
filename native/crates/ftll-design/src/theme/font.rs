//! The type scale: every role an app screen sets text in. The sizes, weights and line heights are
//! the ones Paper's Code mode boards and Construct study 01 use most. Pick a role, never numbers;
//! `scripts/slop-check.sh` fails on a numbered `brand::geist` or `brand::mono` in `ftll-ui`.

use rune::TextStyle;

use super::brand::{geist, mono};

/// Timestamps in words, hints, small print.
pub const CAPTION: TextStyle = geist(12., 400., 20.);
/// Rows, meta, controls: the most common text in Code mode.
pub const UI: TextStyle = geist(13., 425., 20.);
/// Names and buttons at UI size.
pub const UI_STRONG: TextStyle = geist(13., 500., 20.);
/// Fields, list rows and descriptions a step above UI.
pub const TEXT: TextStyle = geist(14., 450., 22.);
/// Row and card titles, the selected row.
pub const LABEL: TextStyle = geist(14., 550., 22.);
/// Reading text: the conversation, briefs, longer descriptions.
pub const BODY: TextStyle = geist(15., 400., 24.);
/// A title over reading text.
pub const BODY_STRONG: TextStyle = geist(15., 550., 24.);
/// A larger line of reading text: what you asked the Construct.
pub const LEAD: TextStyle = geist(18., 450., 25.);
/// A section or panel heading.
pub const SUBHEAD: TextStyle = geist(17., 530., 24.);
/// A screen's heading, and the Construct's voice.
pub const HEADING: TextStyle = geist(21., 450., 28.);
/// A heading that carries weight: a canvas headline, a monogram.
pub const HEADING_STRONG: TextStyle = geist(21., 540., 28.);
/// The one large line on an empty or first-run screen.
pub const DISPLAY: TextStyle = geist(30., 480., 45.);

/// Counts, ids and small data.
pub const META_SMALL: TextStyle = mono(11., 400., 20.);
/// Branches, times and paths beside text.
pub const META: TextStyle = mono(12., 400., 20.);
/// Code, commands and values shown on their own.
pub const CODE: TextStyle = mono(13., 400., 20.);
