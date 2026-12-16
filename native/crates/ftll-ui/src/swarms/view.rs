//! How the Swarms screen draws: its title row, and the screen itself (every
//! swarm with its running batches, or what a swarm and a batch are and how to start one). Every
//! value comes from the design tokens.

use crate::i18n::Translate;
use rune::{El, ScrollSpec, col, el, row};

use super::{Filter, belongs, repo_of, running};
use crate::app::State;
use crate::sidebar::orchestrators::Orchestrator;
use crate::theme::parts::{self, Tone};
use crate::theme::{self, Status, Theme, glass, icon, motion, space, text};
use ftll_design::theme::brand::{self, palette};
use ftll_protocol::swarm::BatchState;

const TITLE: rune::TextStyle = brand::PAGE_TITLE;
const LABEL: rune::TextStyle = brand::geist(14., 400., 21.);

/// What a swarm is, in one line (K2's words, C1).
pub const SWARM: &str =
    "A swarm is a long-running orchestrator that plans work and hands it to threads across your machines.";
/// What a batch is, in one line.
pub const BATCH: &str = "A batch runs one brief over many items at once, a thread for each.";

pub fn bar_title(_: &State, th: &Theme) -> El {
    row()
        .key("swarms-title")
        .h_full()
        .px(space::X4)
        .center_y()
        .child(text::line(th, th.tr("Swarms"), brand::geist(14., 540., 21.)).color(palette(th).foreground))
}

pub fn view(s: &State, th: &Theme, width: f32) -> El {
    if s.swarms.named {
        return crate::captains::directory::view(s, th);
    }
    let wide = width >= 820. * th.text_scale;
    let body = if s.orchestrators.is_empty() {
        empty(s, th)
    } else {
        list(s, th, wide)
    };
    col()
        .key("swarms")
        .role("main")
        .label(th.tr("Swarms"))
        .grow(1.)
        .shrink()
        .w_full()
        .h(0.)
        .fill(palette(th).background)
        .child(
            col()
                .key("swarms-scroll")
                .w_full()
                .grow(1.)
                .h(0.)
                .scroll(ScrollSpec { stick_bottom: false })
                .child(
                    col()
                        .w_full()
                        .px(if wide { 54. } else { space::X5 })
                        .py(45.)
                        .gap(26.)
                        .child(head(s, th))
                        .child(motion::screen(body))
                        .children(has_repo(s).then(|| {
                            // A different filter can put several rows where these actions were.
                            // Let the actions change places with the results, never through them.
                            motion::page(th, row().key(format!("swarm-actions-{:?}", s.swarms.filter)))
                                .center_y()
                                .gap(space::X3)
                                .flex_wrap()
                                .children((!s.orchestrators.is_empty()).then(|| {
                                    theme::button(
                                        th,
                                        "swarms-start-batch",
                                        th.tr("Start a batch"),
                                        Tone::Secondary,
                                    )
                                    .on_press(|s: &mut State| s.start_batch(None))
                                }))
                                .child(
                                    theme::button(
                                        th,
                                        "swarms-ask-commander",
                                        th.tr("Ask Construct to start one"),
                                        Tone::Quiet,
                                    )
                                    .on_press(|s: &mut State| {
                                        s.ask_commander_for_swarm();
                                    }),
                                )
                        })),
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

fn head(s: &State, th: &Theme) -> El {
    let p = palette(th);
    row()
        .key("swarms-head")
        .w_full()
        .gap(space::X3)
        .center_y()
        .flex_wrap()
        .child(
            col()
                .gap(6.)
                .grow(1.)
                .shrink()
                .min_w(0.)
                .child(text::line(th, th.tr("Swarms"), TITLE).color(p.foreground))
                .child(
                    text::para(
                        th,
                        localized!(
                            th,
                            "Coordinate work across repos and machines.",
                            "Coordina el trabajo entre repositorios y equipos."
                        ),
                        brand::geist(15., 400., 23.),
                    )
                    .color(p.muted_foreground),
                ),
        )
        .children((!s.orchestrators.is_empty()).then(|| {
            theme::button(th, "swarms-by-type", th.tr("Named swarms"), Tone::Secondary)
                .on_press(|s: &mut State| s.swarms.named = true)
        }))
        .children((has_repo(s) && !s.orchestrators.is_empty()).then(|| {
            theme::button(th, "swarms-new", th.tr("New swarm"), Tone::Primary)
                .on_press(State::new_swarm_anywhere)
        }))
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

struct Activity<'a> {
    swarm: &'a Orchestrator,
    filter: Filter,
    waiting: bool,
    at: i64,
}

fn activity<'a>(s: &State, swarm: &'a Orchestrator) -> Activity<'a> {
    let (lead, events, workers, mut at, paused) =
        if let Some(c) = swarm.captain.as_ref().and_then(|id| s.captain(id)) {
            (
                &c.thread,
                &c.wakes,
                &c.crew,
                c.session_started_at.max(c.created_at),
                false,
            )
        } else if let Some(h) = s.store.hubs.hubs.iter().find(|h| h.project.as_str() == swarm.id) {
            (&h.pm, &h.wakes, &h.workers, h.session_started_at, h.paused)
        } else {
            return Activity {
                swarm,
                filter: Filter::All,
                waiting: false,
                at: 0,
            };
        };
    for thread in lead.iter().chain(workers.iter().map(|w| &w.thread)) {
        if let Some(t) = s.store.shell.thread(thread) {
            at = at.max(t.updated_at);
        }
    }
    if let Some(wake) = events.first() {
        at = at.max(wake.at);
    }
    let mut active = swarm.running;
    let mut waiting = swarm.waiting > 0;
    let mut latest = None;
    for batch in s.store.hubs.batches.iter().filter(|b| belongs(swarm, b)) {
        if latest.is_none_or(|(at, _)| batch.created_at > at) {
            latest = Some((batch.created_at, batch.state));
        }
        at = at.max(batch.ended_at.unwrap_or(batch.created_at));
        if batch.state == BatchState::Running {
            active = true;
            waiting |= batch.rollup().waiting > 0;
            for item in &batch.items {
                at = at.max(item.ended_at.or(item.started_at).unwrap_or_default());
            }
        }
    }
    // Long-lived swarms can be idle between turns without having finished a batch.
    let filter = if paused || swarm.paused {
        Filter::Paused
    } else if waiting || active {
        Filter::Active
    } else if matches!(latest, Some((_, BatchState::Done))) {
        Filter::Finished
    } else {
        Filter::All
    };
    Activity {
        swarm,
        filter,
        waiting,
        at,
    }
}

fn list(s: &State, th: &Theme, wide: bool) -> El {
    let rows: Vec<_> = s.orchestrators.iter().map(|swarm| activity(s, swarm)).collect();
    let p = palette(th);
    let visible = |filter| {
        rows.iter()
            .filter(move |r| filter == Filter::All || filter == r.filter)
    };
    let tabs = row()
        .role("tablist")
        .w_full()
        .gap(space::X6)
        .border_sides(glass::BOTTOM, p.border)
        .flex_wrap()
        .children(
            [
                (Filter::All, localized!(th, "All swarms", "Todos los enjambres")),
                (Filter::Active, localized!(th, "Active", "Activos")),
                (Filter::Paused, localized!(th, "Paused", "En pausa")),
                (Filter::Finished, localized!(th, "Finished", "Finalizados")),
            ]
            .into_iter()
            .map(|(filter, label)| {
                let on = s.swarms.filter == filter;
                let n = visible(filter).count();
                let tab = row()
                    .key(format!("swarms-filter-{filter:?}"))
                    .h(54.)
                    .role("tab")
                    .label(label.clone())
                    .checked(on)
                    .focusable(true)
                    .hit()
                    .center_y()
                    .gap(space::X2);
                let color = if on { p.foreground } else { p.muted_foreground };
                let tab = if on { tab } else { motion::hover(tab, p.accent) };
                tab.press_fill(th.select)
                    .child(
                        text::line(th, label, if on { brand::geist(14., 550., 21.) } else { LABEL })
                            .color(color),
                    )
                    .child(motion::count(
                        th,
                        format!("swarms-count-{filter:?}"),
                        n,
                        LABEL.features("'tnum' 1"),
                        color,
                    ))
                    .children(on.then(|| parts::selected_rule("swarms-filter-rule", color)))
                    .on_press(move |s: &mut State| s.swarms.filter = filter)
            }),
        );
    let caption = |label: &str| text::line(th, label, text::UI).color(p.muted_foreground);
    let columns = row()
        .h(42.)
        .w_full()
        .gap(space::X3)
        .px(space::X2)
        .center_y()
        .child(caption(th.tr("Swarm")).grow(1.).w(0.))
        .child(caption(th.tr("Status")).w(144.))
        .child(caption(th.tr("Agents")).w(94.))
        .child(caption(&localized!(th, "Last activity", "Última actividad")).w(128.))
        .child(el().w(space::X5));
    let mut table = col()
        .w_full()
        .key("swarms-list")
        .children(wide.then_some(columns));
    if visible(s.swarms.filter).next().is_none() {
        table = table.child(
            text::para(
                th,
                localized!(th, "No swarms in this view.", "No hay enjambres en esta vista."),
                brand::BODY,
            )
            .key("swarms-filter-empty")
            .color(p.muted_foreground),
        );
    }
    col()
        .key("swarms-directory")
        .w_full()
        .gap(26.)
        .child(tabs)
        // A filter replaces the result set. Within that set, a new
        // swarm unfolds among its existing neighbours.
        .child(
            table.child(
                motion::page(th, col().key(format!("swarm-results-{:?}", s.swarms.filter)))
                    .w_full()
                    .children(visible(s.swarms.filter).map(|a| motion::unfold_late(entry(s, th, a, wide)))),
            ),
        )
}

fn entry(s: &State, th: &Theme, a: &Activity<'_>, wide: bool) -> El {
    let swarm = a.swarm;
    let p = palette(th);
    let (mark, label) = match a.filter {
        Filter::Paused => (Status::Idle, th.tr("Paused")),
        Filter::Active if a.waiting => (Status::Waiting, th.tr("Needs you")),
        Filter::Active => (Status::Running, th.tr("Running")),
        Filter::Finished => (Status::Done, th.tr("Finished")),
        Filter::All => (Status::Idle, th.tr("Idle")),
    };
    let status = row()
        .gap(9.)
        .center_y()
        .child(motion::swap(
            "swarm-mark",
            format_args!("{mark:?}"),
            parts::mark(th, mark),
        ))
        .child(motion::words(
            th,
            text::line(th, label, LABEL)
                .key(format!("swarm-status-{label}"))
                .color(if mark == Status::Waiting {
                    p.signal
                } else {
                    p.foreground
                }),
        ));
    let now = s.sidebar.now();
    let when = if a.at <= 0 {
        th.tr("No activity yet.").into()
    } else if now - a.at < 60_000 {
        localized!(th, "Just now", "Ahora")
    } else {
        let age = crate::sidebar::threads::ago(th.language, now, a.at);
        localized!(th, "{age} ago", "hace {age}")
    };
    let goal = if swarm.goal.is_empty() {
        repo_of(s, swarm)
    } else {
        swarm.goal.clone()
    };
    let agents = motion::count(
        th,
        format!("swarms-agents-{}", swarm.id),
        swarm.agents,
        LABEL.features("'tnum' 1"),
        p.foreground,
    );
    let last = text::line(th, when, LABEL).color(p.muted_foreground);
    let mut title = col()
        .w(0.)
        .grow(1.)
        .shrink()
        .min_w(0.)
        .gap(space::X1)
        .child(
            text::clipped(th, &swarm.name, brand::geist(17., 520., 26.))
                .w_full()
                .color(p.foreground),
        )
        .child(
            text::clipped(th, goal, LABEL)
                .key(format!("swarms-goal-{}", swarm.id))
                .w_full()
                .color(p.muted_foreground),
        );
    let opens = swarm.clone();
    let base = row()
        .key(format!("swarms-row-{}", swarm.id))
        .press_fill(th.select)
        .role("button")
        .label(swarm.name.clone())
        .hit()
        .focusable(true)
        .w_full()
        .px(space::X2)
        .min_h(96.)
        .gap(space::X3)
        .center_y()
        .border_sides(glass::TOP, p.border);
    let base = if wide {
        base.child(title)
            .child(status.w(144.))
            .child(row().w(94.).child(agents))
            .child(last.w(128.))
    } else {
        title = title.child(
            row()
                .gap(space::X3)
                .center_y()
                .flex_wrap()
                .child(status)
                .child(agents)
                .child(text::line(th, th.tr("Agents"), text::UI).color(p.muted_foreground))
                .child(last),
        );
        base.child(title)
    };
    let open = motion::hover(
        base.child(
            row()
                .w(space::X5)
                .child(icon::small(&icon::CHEVRON_RIGHT, p.muted_foreground)),
        ),
        p.accent,
    )
    .on_press(move |s: &mut State| s.open_swarm_from_list(&opens));
    col()
        .key(format!("swarms-entry-{}", swarm.id))
        .w_full()
        .child(open)
        .children(running(s, swarm).into_iter().map(|batch| {
            let id = batch.id.clone();
            let r = batch.rollup();
            let summary = localized!(
                th,
                "{} · {} of {} done",
                "{} · {} de {} listas",
                batch.title,
                r.done,
                batch.items.len()
            );
            let total = batch.items.len();
            let done = localized!(th, "of {total} done", "de {total} listas");
            motion::unfold_late(row().key(format!("swarm-batch-{id}")))
                .w_full()
                .px(space::X2)
                .pb(space::X2)
                .child(
                    motion::hover(
                        row()
                            .key(format!("batch-card-{id}"))
                            .role("button")
                            .label(summary)
                            .focusable(true)
                            .hit()
                            .center_y()
                            .min_h(32.)
                            .gap(space::X2)
                            .shrink()
                            .min_w(0.)
                            .child(icon::small(&icon::LIST_TREE, p.muted_foreground))
                            .press_fill(th.select)
                            .child(
                                text::clipped(th, &batch.title, text::UI)
                                    .min_w(0.)
                                    .shrink()
                                    .color(p.foreground),
                            )
                            .child(text::line(th, "·", text::UI).color(p.muted_foreground))
                            .child(motion::tally(
                                th,
                                &format!("swarm-done-{id}"),
                                r.done,
                                total,
                                text::UI.features("'tnum' 1"),
                                p.foreground,
                            ))
                            .child(text::line(th, done, text::UI).color(p.foreground)),
                        p.accent,
                    )
                    .on_press(move |s: &mut State| s.open_batch(id.clone())),
                )
        }))
}
