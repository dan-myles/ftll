//! Paper 15, the file tree, search results and previews.

use super::brand;
use rune::TextStyle;

pub const PANEL: f32 = 670.;
pub const INDENT: f32 = 22.;
pub const TREE_ROW: f32 = 34.;
pub const GAP: f32 = 18.;
pub const META: TextStyle = brand::mono(12., 400., 18.);
pub const TREE_NAME: TextStyle = brand::geist(14., 400., 22.);
pub const RESULT: TextStyle = brand::geist(15., 550., 24.);
pub const PICKER_NAME: TextStyle = brand::geist(15., 480., 23.);
pub const SOURCE: TextStyle = brand::mono(13., 400., 25.);
pub const GUTTER: TextStyle = brand::mono(12., 400., 25.);
pub const HEADING: TextStyle = brand::geist(32., 480., 48.);
