//! How the Swarms screen draws: its rail button, its title row, and the screen itself (every
//! swarm with its running batches, or what a swarm and a batch are and how to start one). Every
//! value comes from the design tokens.

use crate::i18n::Translate;
use rune::{El, ScrollSpec, col, el, row};

use super::{repo_of, running};
use crate::app::State;
use crate::sidebar::orchestrators::Orchestrator;
use crate::theme::parts::{self, Tone};
use crate::theme::{self, Status, Theme, icon, motion, size, space, text};

/// The list's measure.
const MEASURE: f32 = 720.0;

/// What a swarm is, in one line (K2's words, C1).
pub const SWARM: &str =
    "A swarm is a long-running orchestrator that plans work and hands it to threads across your machines.";
/// What a batch is, in one line.
pub const BATCH: &str = "A batch runs one brief over many items at once, a thread for each.";

/// The rail's button for the screen.
pub fn rail_button(s: &State, th: &Theme) -> El {
    let on = s.swarms.open && !s.sidebar.settings;
    let base = el()
        .key("rail-swarms")
        .role("button")
        .help(th.tr("Swarms"))
        .label(th.tr("Swarms"))
        .expanded(on)
        .focusable(true)
        .hit()
        .size(size::ICON_BUTTON, size::ICON_BUTTON)
        .center()
        .border(1., th.line_strong);
    let base = if on { base } else { motion::hover(base, th.hover) };
    base.child(icon::icon(
        &icon::NETWORK,
        if on { th.on_action } else { th.ink2 },
    ))
    .on_press(State::toggle_swarms)
}

/// The screen's title row in the L frame's top bar: its name, and how many are working.
pub fn bar_title(s: &State, th: &Theme) -> El {
    let working = s.orchestrators.iter().filter(|o| o.running).count();
    let batches: usize = s.orchestrators.iter().map(|o| running(s, o).len()).sum();
    let mut said = Vec::new();
    if working > 0 {
        said.push(localized!(th, "{working} working", "{working} trabajando"));
    }
    if batches > 0 {
        said.push(match batches {
            1 => th.tr("1 batch running").to_owned(),
            n => localized!(th, "{n} batches running", "{n} lotes en marcha"),
        });
    }
    row()
        .key("swarms-title")
        .h_full()
        .px(space::X5)
        .gap(space::X3)
        .center_y()
        .child(text::line(th, th.tr("Swarms"), text::UI_STRONG).color(th.ink))
        .children((!said.is_empty()).then(|| {
            motion::words(
                th,
                text::clipped(th, said.join(", "), text::UI)
                    .key(format!("swarms-working.{working}.{batches}"))
                    .color(th.ink3)
                    .shrink(),
            )
        }))
}

/// The screen, filling the main column.
pub fn view(s: &State, th: &Theme) -> El {
    let body = if s.orchestrators.is_empty() {
        empty(s, th)
    } else {
        list(s, th)
    };
    col()
        .key("swarms")
        .role("main")
        .label(th.tr("Swarms"))
        .grow(1.0)
        .shrink()
        .w_full()
        .h(0.0)
        .child(
            col()
                .key("swarms-scroll")
                .w_full()
                .grow(1.0)
                .h(0.0)
                .scroll(ScrollSpec { stick_bottom: false })
                .child(
                    col()
                        .w_full()
                        .max_w(MEASURE)
                        .px(space::X8)
                        .py(space::X6)
                        .gap(space::X5)
                        .child(head(s, th))
                        .children(has_repo(s).then(|| {
                            row().child(
                                theme::button(
                                    th,
                                    "swarms-ask-commander",
                                    th.tr("Ask Commander to start one"),
                                    Tone::Quiet,
                                )
                                .on_press(|s: &mut State| {
                                    s.ask_commander_for_swarm();
                                }),
                            )
                        }))
                        .child(body),
                ),
        )
}

fn has_repo(s: &State) -> bool {
    s.store
        .shell
        .projects
        .iter()
        .any(|p| !p.sidebar.scratch && !p.sidebar.archived)
}

/// The heading, and the two ways to start something when there is a repo to start it in.
fn head(s: &State, th: &Theme) -> El {
    let repos = has_repo(s);
    let swarms = !s.orchestrators.is_empty();
    let mut actions = row().gap(space::X2).center_y();
    if swarms {
        actions = actions.child(
            theme::button(th, "swarms-start-batch", th.tr("Start a batch"), Tone::Secondary)
                .on_press(|s: &mut State| s.start_batch(None)),
        );
    }
    // With none yet, the empty state below holds the one way to start.
    if repos && swarms {
        actions = actions.child(
            theme::button(th, "swarms-new", th.tr("New swarm"), Tone::Primary)
                .on_press(State::new_swarm_anywhere),
        );
    }
    row()
        .key("swarms-head")
        .w_full()
        .gap(space::X4)
        .center_y()
        .child(
            text::display(th, th.tr("Swarms"))
                .color(th.ink)
                .grow(1.0)
                .shrink(),
        )
        .child(actions)
}

/// No swarm yet: what a swarm and a batch are, then the next step. With no repo, adding one is the
/// next step, so this never ends in a dead end.
fn empty(s: &State, th: &Theme) -> El {
    let repos = has_repo(s);
    let next = if repos {
        theme::button(th, "swarms-empty-new", th.tr("New swarm"), Tone::Primary)
            .on_press(State::new_swarm_anywhere)
    } else {
        theme::button(th, "swarms-add-repo", th.tr("Add a repo"), Tone::Primary)
            .on_press(State::new_swarm_anywhere)
    };
    col()
        .key("swarms-empty")
        .w_full()
        .gap(space::X3)
        .child(text::para(th, th.tr(SWARM), text::READ).color(th.ink))
        .child(text::para(th, th.tr(BATCH), text::READ).color(th.ink2))
        .children((!repos).then(|| {
            text::para(th, th.tr("A swarm works in a repo. Add one to start."), text::UI)
                .key("swarms-no-repo")
                .color(th.ink3)
        }))
        .child(row().pt(space::X2).child(next))
}

/// Every swarm, each with its running batches under it.
fn list(s: &State, th: &Theme) -> El {
    let mut list = col().key("swarms-list").w_full().gap(space::X4);
    for swarm in &s.orchestrators {
        list = list.child(motion::unfold_late(entry(s, th, swarm)));
    }
    // What a swarm and a batch are stays a line away, quieter, under the list.
    list.child(
        text::para(th, format!("{} {}", th.tr(SWARM), th.tr(BATCH)), text::UI)
            .key("swarms-about")
            .color(th.ink3),
    )
}

fn entry(s: &State, th: &Theme, swarm: &Orchestrator) -> El {
    let status = if swarm.waits() {
        Status::Waiting
    } else if swarm.running {
        Status::Running
    } else {
        Status::Idle
    };
    // Under its name: what it is for, then its repo and how busy it is.
    let mut meta = vec![repo_of(s, swarm)];
    meta.push(match swarm.agents {
        1 => th.tr("1 agent").to_owned(),
        n => localized!(th, "{n} agents", "{n} agentes"),
    });
    if swarm.paused {
        meta.push(th.tr("paused").to_owned());
    } else if swarm.waiting > 0 {
        meta.push(localized!(
            th,
            "{} waiting on you",
            "{} pendientes",
            swarm.waiting
        ));
    }
    meta.retain(|m| !m.is_empty());
    let opens = swarm.clone();
    let row = motion::hover(
        row()
            .key(format!("swarms-row-{}", swarm.id))
            .role("button")
            .label(swarm.name.clone())
            .focusable(true)
            .hit()
            .w_full()
            .px(space::X3)
            .py(space::X2)
            .gap(space::X3)
            .radius(theme::radius::CONTROL)
            .child(parts::mark(th, status))
            .child(
                col()
                    .grow(1.0)
                    .shrink()
                    .gap(space::X1)
                    .child(text::clipped(th, swarm.name.clone(), text::UI_STRONG).color(th.ink))
                    .children((!swarm.goal.is_empty()).then(|| {
                        text::clipped(th, swarm.goal.clone(), text::UI)
                            .key(format!("swarms-goal-{}", swarm.id))
                            .color(th.ink2)
                    }))
                    .child(
                        text::clipped(th, meta.join(", "), text::UI)
                            .key(format!("swarms-meta-{}", swarm.id))
                            .color(th.ink3),
                    ),
            ),
        th.hover,
    )
    .on_press(move |s: &mut State| s.open_swarm_from_list(&opens));
    let now = s.sidebar.now();
    col()
        .key(format!("swarms-entry-{}", swarm.id))
        .w_full()
        .gap(space::X2)
        .child(row)
        .children(running(s, swarm).into_iter().map(|batch| {
            // A newer batch can arrive above this one. Keep the progress cells with their batch.
            motion::unfold_late(
                el().key(format!("swarms-batch-{}", batch.id))
                    .w_full()
                    .pl(space::X5)
                    .child(crate::captains::swarm::card(th, batch, now)),
            )
        }))
}
