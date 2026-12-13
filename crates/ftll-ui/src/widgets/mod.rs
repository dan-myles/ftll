//! Overlays any area can use: a context menu, a toast and a confirm dialog. Each is drawn in the
//! window from state, so headless snapshots show them and tests drive them like any button.

mod confirm;
mod menu;
mod toast;

pub use confirm::{Question, above_composer, below_picker, confirm, sheet, solid_sheet, text_sheet};
pub use menu::{Entry, MenuAt, menu};
pub use toast::{ToastAction, toast};
