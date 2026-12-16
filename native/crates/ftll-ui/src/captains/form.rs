//! Fields shared by the New swarm and Start a batch sheets.
use ftll_design::theme::brand::{self, palette};
use rune::{Align, El, ScrollSpec, Side, TextEdit, col, row, text_input};

use crate::app::State;
use crate::theme::{Theme, icon, motion, parts, space, text};

pub(super) fn label(th: &Theme, words: &str) -> El {
    text::line(th, words, brand::geist(14., 500., 21.)).color(palette(th).foreground)
}

pub(super) fn field(
    th: &Theme,
    edit: &TextEdit,
    key: &str,
    name: &str,
    hint: &str,
    pick: fn(&mut State) -> &mut TextEdit,
    submit: fn(&mut State),
) -> El {
    let p = palette(th);
    text_input(edit, th.text(brand::geist(14., 400., 22.)))
        .key(key.to_owned())
        .label(name.to_owned())
        .placeholder(hint.to_owned(), p.muted_foreground)
        .color(p.foreground)
        .w_full()
        .min_h(if matches!(key, "named-swarm-goal" | "batch-start-brief") {
            100.
        } else {
            44.
        })
        .px(14.)
        .py(11.)
        .radius(brand::RADIUS_CARD)
        .fill(p.well)
        .border(1., p.input)
        .on_edit(pick)
        .on_submit(move |s: &mut State, _| submit(s))
}

pub(super) fn select(
    th: &Theme,
    key: &'static str,
    current: &str,
    open: bool,
    toggle: impl Fn(&mut State) + 'static,
    choices: impl FnOnce() -> Vec<El>,
) -> El {
    let p = palette(th);
    let face = row()
        .key(key)
        .role("button")
        .label(current.to_owned())
        .expanded(open)
        .focusable(true)
        .hit()
        .w_full()
        .min_h(44.)
        .px(14.)
        .center_y()
        .gap(space::X3)
        .fill(p.well)
        .motion(motion::HAND)
        .hover_fill(p.accent)
        .press_fill(th.select)
        .border(1., if open { p.ring } else { p.input })
        .radius(brand::RADIUS_CARD)
        .child(motion::words(
            th,
            text::clipped(th, current, brand::geist(14., 400., 22.))
                .key(format!("{key}-value-{}", rune::memo::digest(current).0))
                .color(p.foreground)
                .grow(1.)
                .shrink()
                .min_w(0.),
        ))
        .child(icon::small(&icon::CHEVRON_DOWN, p.muted_foreground))
        .on_press(toggle);
    col().w_full().child(face).children(open.then(|| {
        let menu = parts::menu(&th.solid(true), &format!("{key}-items"), choices())
            .w(300.)
            .max_h(220.)
            .scroll(ScrollSpec { stick_bottom: false });
        // The scroll viewport clips even a raised picker. Open the bottom fields
        // inward so their last choice stays inside the form.
        let above = matches!(
            key,
            "batch-collect" | "batch-routing" | "batch-start-parallel" | "named-swarm-lead"
        );
        let align = if key == "batch-start-parallel" {
            Align::End
        } else {
            Align::Start
        };
        if above {
            crate::widgets::above_composer(th, menu).anchored_fit(key, Side::Top, align, space::X1)
        } else {
            crate::widgets::below_picker(th, menu).anchored_fit(key, Side::Bottom, align, space::X1)
        }
        // The menu rises over the form with a solid backing on frame one.
        .motion_intent(rune::MotionIntent::CUT)
        .raise()
    }))
}
