//! The current dream on the Dreams tab. Show the revisions the Construct reports,
//! including any that were saved before the time limit.

use ftll_design::theme::{
    brand::{self, palette},
    dither,
};
use ftll_protocol::hub::{
    board::Tab,
    dream::{self, Run, RunState, StepState},
    memory,
};
use rune::{El, col, row};

use crate::app::State;
use crate::hub::memory::Pick;
use crate::i18n::Translate;
use crate::theme::{
    self, Theme, glass, motion,
    parts::{self, Tone},
    text,
};

fn line(th: &Theme, name: String, meta: String, action: Option<El>) -> El {
    row()
        .w_full()
        .gap(14.)
        .center_y()
        .min_h(70.)
        .py(12.)
        .border_sides(glass::TOP, palette(th).border)
        .child(
            col()
                .grow(1.)
                .shrink()
                .min_w(0.)
                .gap(3.)
                .child(text::para(th, name, brand::geist(15., 510., 23.)).color(th.ink))
                .child(text::para(th, meta, brand::geist(14., 400., 21.)).color(th.ink3)),
        )
        .children(action.map(motion::cut))
}

pub(super) fn view(s: &State, th: &Theme, run: &Run) -> El {
    let id = run.id;
    let live = run.state.live();
    let heading = match run.state {
        RunState::Finished => th.tr("Dream complete").to_owned(),
        RunState::Partial if run.ended.is_some_and(|at| at >= run.cap_at) => {
            th.tr("Time limit reached").to_owned()
        }
        _ => super::head(th, run, s.sidebar.now()),
    };
    let description = if live {
        let n = run.inputs;
        if n == 0 {
            th.tr("Reading recent activity…").to_owned()
        } else {
            localized!(
                th,
                "Reviewing {n} inputs from recent runs.",
                "Revisando {n} entradas de ejecuciones recientes."
            )
        }
    } else {
        run.message.clone().unwrap_or_else(|| super::outcome(th, run))
    };
    let action = if live {
        let project = run.project.clone();
        Some(
            theme::button(th, &format!("dream-{id}-stop"), th.tr("Stop"), Tone::Secondary)
                .on_press(move |s: &mut State| s.dream_stop(project.clone(), id)),
        )
    } else if matches!(run.state, RunState::Finished | RunState::Partial) && run.revised().next().is_some() {
        Some(
            theme::button(
                th,
                &format!("dream-{id}-revert"),
                th.tr("Revert"),
                Tone::Secondary,
            )
            .on_press(move |s: &mut State| s.dream_revert(id)),
        )
    } else {
        None
    };
    let mut body = col().key(format!("dream-card-{id}")).w_full();
    if live {
        let drift = dither::Spec::drift(th, 3., true, s.appearance.pacer.tick()).intensity(0.8);
        body = body.child(parts::band(th, dither::id::DREAM, drift, parts::BAND));
    }
    body = body.child(line(th, heading, description, action).key("dream-heading"));
    if let Some(summary) = &run.summary {
        body = body.child(
            motion::above_controls(
                th,
                text::para(th, summary.clone(), brand::BODY).key("dream-summary"),
            )
            .color(th.ink2)
            .pb(16.),
        );
    }
    // Each segment is one observed step. The worker discovers files as it goes.
    if !run.steps.is_empty() {
        let p = palette(th);
        let total = run.steps.len();
        let done = run
            .steps
            .iter()
            .filter(|step| step.state == StepState::Done)
            .count();
        let count = localized!(
            th,
            "{done} of {total} steps done",
            "{done} de {total} pasos completados"
        );
        body = body
            .child(motion::words(
                th,
                text::line(th, count, brand::geist(13., 400., 20.))
                    .key(format!("dream-count-{done}-{total}"))
                    .color(th.ink3)
                    .pb(8.),
            ))
            .child(
                row()
                    .w_full()
                    .h(12.)
                    .gap(3.)
                    .mb(16.)
                    .children(run.steps.iter().enumerate().map(|(index, step)| {
                        // The worker discovers steps in order. Each segment
                        // keeps its place and takes its colour on completion.
                        motion::settle(rune::el().key(format!("dream-segment-{index}")))
                            .grow(1.)
                            .h_full()
                            .fill(if step.state == StepState::Done {
                                p.live
                            } else {
                                p.input
                            })
                    })),
            );
    }
    for step in &run.steps {
        let (mut name, mut meta) = super::step_words(th, run, step);
        match step.path.as_str() {
            dream::INPUTS if step.state == StepState::Done => {
                let n = run.inputs;
                name = localized!(th, "Read {n} inputs", "Se leyeron {n} entradas");
                meta = th.tr("Done").to_owned();
            }
            memory::RULES => name = th.tr("Rules").to_owned(),
            memory::NOTES => name = th.tr("Project notes").to_owned(),
            _ => {}
        }
        if step.path != dream::INPUTS {
            meta = match step.state {
                StepState::Done => localized!(th, "Done · {meta}", "Hecho · {meta}"),
                StepState::Reading if live => th.tr("In progress").to_owned(),
                StepState::Reading => th.tr("Stopped").to_owned(),
            };
        }
        let mut item = motion::unfold_late(row().key(format!("dream-{id}-step-{}", step.path)))
            .w_full()
            .min_h(47.)
            .center_y()
            .gap(10.)
            .border_sides(glass::TOP, palette(th).border)
            .child(
                text::clipped(th, name, brand::geist(14., 400., 21.))
                    .grow(1.)
                    .shrink()
                    .min_w(0.)
                    .color(th.ink),
            )
            .child(motion::words(
                th,
                text::line(th, meta, brand::geist(12., 400., 18.))
                    .key(format!("dream-progress-{:?}", step.state))
                    .color(th.ink3),
            ));
        if step.after > 0 {
            let path = step.path.clone();
            let revision = step.after;
            item = motion::hover(item.press_fill(th.select), th.hover)
                .role("button")
                .label(path.clone())
                .hit()
                .focusable(true)
                .on_press(move |s: &mut State| {
                    s.memory_pick(Pick::File(path.clone()));
                    s.memory_toggle_history();
                    s.memory_pick_revision(revision);
                });
        }
        body = body.child(item);
    }
    for habit in &run.habits {
        let review = theme::button(
            th,
            &format!("dream-{id}-habit-{}", habit.id),
            th.tr("Review"),
            Tone::Secondary,
        )
        .on_press(|s: &mut State| s.memory_pick(Pick::Habits));
        body = body.child(motion::above_controls(
            th,
            line(
                th,
                habit.text.clone(),
                th.tr("Proposed habit").to_owned(),
                Some(review),
            )
            .key(format!("dream-proposal-{}", habit.id)),
        ));
    }
    for task in &run.tasks {
        let seq = task.seq;
        let review = theme::button(
            th,
            &format!("dream-{id}-task-{seq}"),
            th.tr("Review"),
            Tone::Secondary,
        )
        .on_press(move |s: &mut State| {
            s.open_swarm_board();
            s.board_tab(Tab::Tasks);
            s.board_open(Some(seq));
        });
        body = body.child(motion::above_controls(
            th,
            line(
                th,
                task.title.clone(),
                localized!(th, "Task #{seq}", "Tarea #{seq}"),
                Some(review),
            )
            .key(format!("dream-task-{seq}")),
        ));
    }
    body
}
