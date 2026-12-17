//! Overlays any area can use: a context menu, a toast and a confirm dialog. Each is drawn in the
//! window from state, so headless snapshots show them and tests drive them like any button.

mod confirm;
pub(crate) use confirm::{FormSheet, modal_layer, text_sheet_with};
mod menu;
mod toast;

pub use confirm::{
    Question, above_composer, below_picker, confirm, sheet, sheet_with, solid_sheet, text_sheet,
};
pub use menu::{Entry, MenuAt, menu};
pub(crate) use menu::{Style as MenuStyle, menu_panel, sidebar_menu};
pub use toast::{ToastAction, toast};

/// A failed read stays where its result belongs. Keep the action at its label
/// width even when this column spans a whole transcript or settings page.
pub(crate) fn retry(
    th: &crate::theme::Theme,
    key: &'static str,
    title: &str,
    reason: &str,
    action: fn(&mut crate::app::State),
) -> rune::El {
    use crate::i18n::Translate;
    use crate::theme::{self, parts};
    recovery(
        th,
        title,
        reason,
        theme::button(th, key, th.tr("Try again"), parts::Tone::Primary).on_press(action),
    )
}

pub(crate) fn recovery(th: &crate::theme::Theme, title: &str, reason: &str, action: rune::El) -> rune::El {
    use crate::theme::{self, parts, space, text};
    rune::col()
        .w_full()
        .role("status")
        .gap(space::X2)
        .child(
            rune::row()
                .center_y()
                .gap(space::X2)
                .child(parts::mark(th, theme::Status::Failed))
                .child(
                    text::para(th, title.to_owned(), text::READ_STRONG)
                        .color(th.ink)
                        .shrink(),
                ),
        )
        .child(
            text::para(th, reason.to_owned(), text::UI)
                .color(th.ink2)
                .wrap_anywhere()
                .selectable(true),
        )
        .child(rune::row().pt(space::X1).child(action))
}
