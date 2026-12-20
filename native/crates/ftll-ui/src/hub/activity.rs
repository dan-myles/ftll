//! Recent runs and messages from the swarm. A wake is a point in time. Only a run
//! with a known start draws a span, and only a running one extends to now.

use crate::theme::font;
use ftll_design::theme::brand::{self, palette};
use ftll_protocol::{
    ItemStatus, RunStatus, ThreadId, TurnItemBody,
    hub::{Hub, Worker},
};
use rune::{El, col, el, row};

use crate::{
    app::State,
    i18n::Translate,
    sidebar::threads::clock,
    theme::{Theme, glass, motion, text},
};

const WINDOW: i64 = 15 * 60_000;
const HISTORY: usize = 64;
const SMALL: rune::TextStyle = font::CAPTION;

#[derive(Default)]
struct Legend {
    running: bool,
    finished: bool,
    interrupted: bool,
    failed: bool,
    event: bool,
}

impl Legend {
    fn view(&self, th: &Theme) -> El {
        let p = palette(th);
        let mut key = row().key("activity-key").center_y().gap(16.).flex_wrap();
        for (shown, label, color, width) in [
            (self.running, th.tr("Running"), p.live, 16.),
            (self.finished, th.tr("Finished"), p.chart_3, 16.),
            (self.interrupted, th.tr("Interrupted"), p.muted_foreground, 16.),
            (self.failed, th.tr("Failed"), p.destructive, 16.),
            (self.event, th.tr("Event"), p.muted_foreground, 3.),
        ] {
            if shown {
                key = key.child(
                    row()
                        .center_y()
                        .gap(6.)
                        .child(el().size(width, 8.).radius(brand::RADIUS_KEY).fill(color))
                        .child(text::line(th, label, SMALL).color(p.muted_foreground)),
                );
            }
        }
        key
    }
}

fn lane(s: &State, th: &Theme, hub: &Hub, worker: &Worker, now: i64, legend: &mut Legend) -> El {
    let p = palette(th);
    let from = now - WINDOW;
    let mut segments = Vec::new();
    if let Some(view) = s.store.threads.get(&worker.thread) {
        for run in view.runs.iter().rev().take(HISTORY) {
            let start = run.started_at.max(from);
            let Some(end) = run
                .ended_at
                .or_else(|| (run.status == RunStatus::Running).then_some(now))
            else {
                continue;
            };
            let end = end.min(now);
            if end > start {
                let (present, fill) = match run.status {
                    RunStatus::Running => (&mut legend.running, p.live),
                    RunStatus::Completed => (&mut legend.finished, p.chart_3),
                    RunStatus::Interrupted => (&mut legend.interrupted, p.muted_foreground),
                    RunStatus::Failed => (&mut legend.failed, p.destructive),
                };
                *present = true;
                segments.push((start, end, fill));
            }
        }
    }
    // Unopened threads have no loaded runs. Mark just the recorded event times.
    if segments.is_empty() {
        let points = hub
            .wakes
            .iter()
            .filter(|w| w.sources.contains(&worker.thread))
            .map(|w| w.at)
            .chain(
                hub.pending
                    .iter()
                    .filter(|e| e.thread.as_ref() == Some(&worker.thread))
                    .map(|e| e.at),
            )
            .chain(s.store.shell.thread(&worker.thread).map(|t| t.updated_at));
        for at in points.filter(|at| (from..=now).contains(at)) {
            legend.event = true;
            segments.push(((at - 3000).max(from), (at + 3000).min(now), p.muted_foreground));
        }
    }
    segments.sort_by_key(|span| span.0);
    let mut track = row()
        .w(0.)
        .grow(1.)
        .shrink()
        .min_w(0.)
        .h(24.)
        .center_y()
        .fill(p.well);
    let mut previous = from;
    let gap = |duration: i64| el().w(0.).grow(duration as f32);
    for (start, end, fill) in segments {
        let start = start.max(previous);
        if end <= start {
            continue;
        }
        if start > previous {
            track = track.child(gap(start - previous));
        }
        track = track.child(gap(end - start).h(12.).radius(brand::RADIUS_KEY).fill(fill));
        previous = end;
    }
    if previous < now {
        track = track.child(gap(now - previous));
    }
    let thread = worker.thread.clone();
    motion::hover(
        row()
            .key(format!("activity-lane-{thread}"))
            .press_fill(th.select)
            .w_full()
            .min_h(30.)
            .gap(12.)
            .center_y()
            .hit()
            .role("button")
            .label(worker.title.clone())
            .focusable(true)
            .child(
                text::clipped(th, &worker.title, SMALL)
                    .w(148.)
                    .color(p.muted_foreground),
            )
            .child(track),
        p.accent,
    )
    .on_press(move |s: &mut State| s.select(thread.clone()))
}

pub(super) fn chart(s: &State, th: &Theme, hub: &Hub, full: bool) -> El {
    let now = s.sidebar.now();
    let p = palette(th);
    let title = localized!(th, "Last 15 minutes", "Últimos 15 minutos");
    let period = format!("{} – {}", clock(now - WINDOW), clock(now));
    let mut head = row()
        .w_full()
        .gap(12.)
        .center_y()
        .flex_wrap()
        .child(text::line(th, title, brand::SECTION).color(p.foreground))
        .child(el().grow(1.))
        .child(text::line(th, period, SMALL).color(p.muted_foreground));
    if !full {
        head = head.child(
            crate::theme::button(
                th,
                "hub-activity-all",
                th.tr("All activity"),
                crate::theme::parts::Tone::Quiet,
            )
            .on_press(|s: &mut State| {
                s.hub.workspace = super::workspace::Page::Activity { tools_only: false }
            }),
        );
    }
    let mut legend = Legend::default();
    col()
        .key("hub-activity-chart")
        .w_full()
        .gap(13.)
        .child(head)
        .child(
            col().w_full().gap(5.).children(
                hub.workers
                    .iter()
                    .take(if full { 50 } else { 5 })
                    .map(|worker| lane(s, th, hub, worker, now, &mut legend)),
            ),
        )
        .child(legend.view(th))
}

pub(super) fn events(s: &State, th: &Theme, hub: &Hub, full: bool) -> El {
    let mut recent: Vec<(i64, String, Option<ThreadId>)> = hub
        .pending
        .iter()
        .map(|e| (e.at, e.summary.clone(), e.thread.clone()))
        .collect();
    for wake in &hub.wakes {
        for summary in &wake.summaries {
            recent.push((wake.at, summary.clone(), Some(wake.thread.clone())));
        }
    }
    if let Some(view) = hub.pm.as_ref().and_then(|id| s.store.threads.get(id)) {
        for run in view.runs.iter().rev().take(HISTORY) {
            recent.push((
                run.started_at,
                localized!(
                    th,
                    "Orchestrator started a turn",
                    "El orquestador inició un turno"
                ),
                Some(run.thread.clone()),
            ));
        }
    }
    if full {
        if matches!(
            s.hub.workspace,
            super::workspace::Page::Activity { tools_only: true }
        ) {
            recent.clear();
        }
        // Never scan the transcript or copy arguments and output into the workspace.
        let threads = hub
            .pm
            .iter()
            .chain(hub.workers.iter().take(50).map(|w| &w.thread));
        for view in threads.filter_map(|thread| s.store.threads.get(thread)) {
            for item in view.items.iter().rev().take(HISTORY) {
                let Some(at) = item.started_at else { continue };
                let name = match &item.body {
                    TurnItemBody::Tool { name, .. } => name.chars().take(128).collect::<String>(),
                    TurnItemBody::CommandExecution { .. } => th.tr("Command").to_owned(),
                    TurnItemBody::FileChange { .. } => localized!(th, "File change", "Cambio de archivo"),
                    _ => continue,
                };
                let state = match (&item.body, item.status) {
                    (
                        TurnItemBody::CommandExecution {
                            exit_code: Some(code),
                            ..
                        },
                        _,
                    ) => localized!(th, "Exit code {code}", "Código de salida {code}"),
                    (_, ItemStatus::Running) => th.tr("Running").to_owned(),
                    (_, ItemStatus::Completed) => th.tr("Done").to_owned(),
                    (_, ItemStatus::Failed) => th.tr("Failed").to_owned(),
                };
                recent.push((at, format!("{name} · {state}"), Some(item.thread.clone())));
            }
        }
    }
    recent.sort_by_key(|event| std::cmp::Reverse(event.0));
    let p = palette(th);
    let mut list = col().key("hub-recent").w_full().gap(5.);
    if !full {
        list = list.child(
            text::line(
                th,
                localized!(th, "Recent activity", "Actividad reciente"),
                brand::SECTION,
            )
            .color(p.foreground),
        );
    }
    if recent.is_empty() {
        return list.child(super::overview::quiet(th, th.tr("No activity yet.")));
    }
    // An insertion above an event mustn't replay the whole feed. Two
    // summaries from the same wake can share their clock and their words.
    let mut occurrences = std::collections::HashMap::new();
    for (at, title, thread) in recent.into_iter().take(if full { 100 } else { 3 }) {
        let (id, _) = rune::memo::digest(&(at, &title, &thread));
        let ordinal = occurrences.entry(id).or_insert(0);
        *ordinal += 1;
        let line = motion::unfold_late(row().key(format!("hub-event-{id}-{ordinal}")))
            .w_full()
            .center_y()
            .min_h(40.)
            .gap(12.)
            .border_sides(glass::TOP, p.border)
            .child(
                text::para(th, &title, brand::geist(14., 400., 21.))
                    .color(p.foreground)
                    .grow(1.)
                    .shrink()
                    .min_w(0.),
            )
            .child(text::line(th, clock(at), SMALL).color(p.muted_foreground));
        list = list.child(if let Some(thread) = thread {
            motion::hover(
                line.role("button")
                    .label(title)
                    .focusable(true)
                    .hit()
                    .press_fill(th.select),
                p.accent,
            )
            .on_press(move |s: &mut State| s.select(thread.clone()))
        } else {
            line
        });
    }
    list
}
