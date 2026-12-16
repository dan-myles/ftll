//! An external link can offer a draft. Only a person can open it.

use ftll_design::theme::brand::{self, palette};
use rune::{El, ScrollSpec, col, row};

use super::Pending;
use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{
    self, Theme, glass,
    parts::{Keys, Tone},
    radius, text,
};

impl State {
    pub(crate) fn cancel_prompt(&mut self) {
        if matches!(self.prompt_link, Some(Pending::Review { .. })) {
            self.prompt_link = None;
        }
    }
}

pub(crate) fn sheet(s: &State, th: &Theme) -> El {
    crate::widgets::solid_sheet(
        th,
        "prompt-sheet",
        "prompt-panel",
        |th| {
            let Pending::Review { project, prompt } = s.prompt_link.as_ref()? else {
                return None;
            };
            let name = s
                .store
                .shell
                .projects
                .iter()
                .find(|p| p.id == *project)
                .map_or(project.as_str(), |p| p.name.as_str());
            let p = palette(th);
            let title = localized!(th, "Open this prompt?", "¿Abrir este mensaje?");
            let message = localized!(th, "Message", "Mensaje");
            let review = localized!(
                th,
                "Review the message before sending it to an agent.",
                "Revisa el mensaje antes de enviarlo a un agente."
            );
            let label = localized!(th, "Open draft", "Abrir borrador");
            Some(
                col()
                    .key("prompt-review")
                    .role("dialog")
                    .label(title.clone())
                    .w(504.)
                    .gap(21.)
                    .child(text::line(th, title, brand::geist(24., 480., 36.)).color(p.foreground))
                    .child(
                        text::clipped(
                            th,
                            format!("{name} / {}", th.tr("New thread")),
                            text::NEW_THREAD_TIME,
                        )
                        .color(p.muted_foreground),
                    )
                    .child(
                        col()
                            .w_full()
                            .gap(8.)
                            .child(text::line(th, message, brand::geist(14., 500., 21.)).color(p.foreground))
                            .child(
                                col()
                                    .key("prompt-preview")
                                    .w_full()
                                    .min_h(100.)
                                    .max_h(240.)
                                    .scroll(ScrollSpec { stick_bottom: false })
                                    .px(14.)
                                    .py(11.)
                                    .radius(radius::CHOICE)
                                    .fill(p.well)
                                    .border(1., p.input)
                                    .child(
                                        text::para(th, prompt, brand::geist(14., 400., 22.))
                                            .color(p.foreground)
                                            .selectable(true),
                                    ),
                            ),
                    )
                    .child(text::para(th, review, brand::geist(14., 400., 21.)).color(p.muted_foreground))
                    .child(
                        row()
                            .w_full()
                            .gap(9.)
                            .border_sides(glass::TOP, p.border)
                            .pt(18.)
                            .center_y()
                            .child(row().grow(1.))
                            .child(
                                theme::button(th, "prompt-cancel", th.tr("Cancel"), Tone::Quiet)
                                    .press_on_return()
                                    .on_press(State::cancel_prompt),
                            )
                            .child(
                                theme::button_keys(th, "prompt-open", &label, Tone::Primary, Keys::Return)
                                    .autofocus()
                                    .default_button()
                                    .on_press(State::open_prompt_draft),
                            ),
                    ),
            )
        },
        State::cancel_prompt,
    )
}

pub(crate) fn review_scene(s: &mut State) {
    crate::composer::scenes::idle(s);
    s.follow_link("ftll://new?project=p-ftll&prompt=Explain+how+the+diff+panel+keeps+the+cursor+visible.");
}
