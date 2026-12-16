//! Fields and spacing shared by project and thread sheets.

use ftll_design::theme::brand;
use rune::{El, col, text_input};

use crate::theme::{Theme, parts, space, text};

// The common glass layer supplies the first 24 points of the sheet's inset.
pub(crate) fn sheet(th: &Theme, key: &'static str, title: &str) -> El {
    col()
        .key(key)
        .role("dialog")
        .label(title.to_owned())
        .w(552. - 2. * space::X6)
        .padding(28. - space::X6)
        .gap(21.)
        .child(text::para(th, title, brand::SHEET_TITLE).color(brand::palette(th).foreground))
}

pub(crate) fn actions(th: &Theme) -> El {
    parts::sheet_actions(th).pt(18.).gap(9.)
}

pub(crate) fn field(
    th: &Theme,
    edit: &rune::TextEdit,
    key: &str,
    label: &str,
    placeholder: &str,
    code: bool,
) -> El {
    let p = brand::palette(th);
    let style = if code {
        brand::mono(14., 400., 22.)
    } else {
        brand::geist(14., 400., 22.)
    };
    text_input(edit, th.text(style))
        .key(key.to_owned())
        .label(label.to_owned())
        .placeholder(placeholder.to_owned(), p.muted_foreground)
        .color(p.foreground)
        .w_full()
        .min_h(44.)
        .px(14.)
        .py(11.)
        .radius(brand::RADIUS_INPUT)
        .fill(p.well)
        .border(1., p.input)
        .single_line()
}

pub(crate) fn labelled(th: &Theme, label: &str, child: El) -> El {
    col()
        .w_full()
        .gap(space::X2)
        .child(text::line(th, label, brand::geist(14., 500., 21.)).color(brand::palette(th).foreground))
        .child(child)
}
