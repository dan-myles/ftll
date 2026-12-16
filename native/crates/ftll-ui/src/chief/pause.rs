//! Set an absolute deadline on the host so closing the window cannot strand a pause.

use ftll_design::theme::brand::{self, palette};
use ftll_protocol::chief::Command;
use rune::{El, col, el, row};

use crate::app::State;
use crate::i18n::Translate;
use crate::theme::{self, Theme, glass, motion, parts, parts::Tone, radius, text};

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Duration {
    #[default]
    Hour,
    Morning,
    Manual,
}

impl State {
    fn confirm_pause(&mut self) {
        let stop_work = self.chief.stop_work;
        let now = self.sidebar.now();
        let until = match self.chief.duration {
            Duration::Hour => now + 3_600_000,
            Duration::Morning => {
                // The person choosing 9 AM may be in a different zone than the host.
                match crate::organize::when::parse(
                    "tomorrow 9am",
                    now,
                    &self
                        .organize
                        .zone
                        .clone()
                        .unwrap_or_else(ftll_client::device::local_zone),
                ) {
                    Ok(at) => at,
                    Err(error) => {
                        self.chief.error = Some(error.into());
                        self.chief.pause = false;
                        return;
                    }
                }
            }
            Duration::Manual => return self.control_chief(Command::Pause { stop_work }),
        };
        self.control_chief(Command::PauseUntil { until, stop_work });
    }
}

pub(super) fn sheet(s: &State, th: &Theme) -> El {
    crate::widgets::solid_sheet(
        th,
        "chief-pause-sheet",
        "chief-pause-glass",
        |th| (s.chief.pause && s.chief_visible()).then(|| choices(s, th)),
        |s: &mut State| s.chief.pause = false,
    )
}

fn choices(s: &State, th: &Theme) -> El {
    let colors = palette(th);
    let title = th.tr("Pause your construct");
    let action = match s.chief.duration {
        Duration::Hour => th.tr("Pause for one hour"),
        Duration::Morning => th.tr("Pause until tomorrow"),
        Duration::Manual => th.tr("Pause"),
    };
    let body = if s.chief.stop_work {
        th.tr("Your construct won’t start new work. It will ask its running threads to stop.")
    } else {
        th.tr("Your construct won’t start new work while paused. Active threads will keep running.")
    };
    let choices = [
        ("hour", th.tr("For one hour"), Duration::Hour),
        ("morning", th.tr("Until tomorrow at 9 AM"), Duration::Morning),
        ("manual", th.tr("Until I resume"), Duration::Manual),
    ];
    let label = th.tr("Stop running work");
    col()
        .key("chief-pause-options")
        .role("dialog")
        .label(title)
        .w(408.)
        .gap(18.)
        .child(text::line(th, title, brand::geist(24., 500., 36.)).color(colors.foreground))
        .child(text::para(th, body, brand::geist(15., 400., 23.)).color(colors.muted_foreground))
        .child(
            col()
                .role("radiogroup")
                .w_full()
                .gap(18.)
                .children(choices.into_iter().map(|(key, name, duration)| {
                    let picked = s.chief.duration == duration;
                    let ink = if picked {
                        colors.live
                    } else {
                        colors.muted_foreground
                    };
                    motion::hover(
                        row()
                            .key(format!("chief-duration-{key}"))
                            .role("radio")
                            .checked(picked)
                            .label(name)
                            .focusable(true)
                            .hit()
                            .w_full()
                            .gap(12.)
                            .pb(12.)
                            .center_y()
                            .border_sides(glass::BOTTOM, colors.border)
                            .child(
                                el().size(18., 18.)
                                    .radius(radius::pill(18.))
                                    .border(1.5, ink)
                                    .center()
                                    .children(picked.then(|| {
                                        el().size(9., 9.).radius(radius::pill(9.)).border(1.5, ink)
                                    })),
                            )
                            .child(
                                text::line(th, name, brand::geist(15., 400., 23.)).color(colors.foreground),
                            ),
                        colors.accent,
                    )
                    .on_press(move |s: &mut State| s.chief.duration = duration)
                })),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(12.)
                .child(
                    text::line(th, label, brand::geist(14., 400., 21.))
                        .grow(1.)
                        .color(colors.foreground),
                )
                .child(
                    parts::switch(th, "chief-stop", s.chief.stop_work)
                        .label(label)
                        .checked(s.chief.stop_work)
                        .on_press(|s: &mut State| s.chief.stop_work = !s.chief.stop_work),
                ),
        )
        .child(
            row()
                .w_full()
                .flex_wrap()
                .gap(12.)
                .center_y()
                .child(el().grow(1.))
                .child(
                    theme::button(th, "chief-cancel", th.tr("Cancel"), Tone::Quiet)
                        .on_press(|s: &mut State| s.chief.pause = false),
                )
                .child(theme::button(th, "chief-keep", action, Tone::Primary).on_press(State::confirm_pause)),
        )
}
