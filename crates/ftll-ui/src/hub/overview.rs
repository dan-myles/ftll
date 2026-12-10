//! A swarm's overview, left of its orchestrator's chat: its name and state, what stopped it (with
//! Resume), its goal, the agents it launched, what waits to wake it, its latest wakes and its
//! session. Panel sections and rows from `ftll-design`; amber only for what waits on you.

use ftll_protocol::hub::WakeState;
use ftll_protocol::{ProjectId, ThreadStatus};
use rune::{El, ScrollSpec, col, el, row};

use crate::app::State;
use crate::theme::parts::Tone;
use crate::theme::{self, Status, Theme, glass, icon, motion, parts, radius, size, space, text};

/// Agents and wakes listed before the rest are counted.
const LISTED: usize = 8;

fn status_of(status: ThreadStatus) -> (Status, &'static str) {
    match status {
        ThreadStatus::Running => (Status::Running, "working"),
        ThreadStatus::NeedsApproval | ThreadStatus::NeedsInput => (Status::Waiting, "waiting on you"),
        ThreadStatus::Failed => (Status::Failed, "failed"),
        ThreadStatus::Interrupted => (Status::Done, "stopped"),
        ThreadStatus::Idle => (Status::Done, "done"),
    }
}

/// How long ago `at` was, compactly: "now", "2m", "3h", "2d".
pub fn ago(now: i64, at: i64) -> String {
    let minutes = (now - at).max(0) / 60_000;
    match minutes {
        0 => "now".into(),
        1..60 => format!("{minutes}m"),
        60..1_440 => format!("{}h", minutes / 60),
        _ => format!("{}d", minutes / 1_440),
    }
}

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// A quiet line of a section: words in `ink3`, at the rows' text edge.
pub(crate) fn quiet(th: &Theme, words: impl Into<String>) -> El {
    row()
        .w_full()
        .min_h(size::ROW)
        .px(space::X2)
        .center_y()
        .child(text::para(th, words, text::UI).color(th.ink3).grow(1.0).shrink())
}

/// A section's heading, as the sidebar heads Swarms and Threads: a quiet glyph, the name a step
/// stronger, the count quiet; padding above and the sidebar's gap below.
pub(crate) fn heading(
    th: &Theme,
    key: &str,
    glyph: &'static rune::Icon,
    name: &str,
    count: Option<usize>,
) -> El {
    row()
        .key(key.to_owned())
        .role("heading")
        .w_full()
        .h(32.0)
        .mt(space::X4)
        .mb(size::SECTION_GAP)
        .px(space::X2)
        .gap(space::X2)
        .center_y()
        .child(
            el().size(icon::SMALL, icon::SMALL)
                .center()
                .child(icon::small(glyph, th.ink3)),
        )
        .child(text::line(th, name, text::SECTION).color(th.ink))
        .children(count.map(|n| text::line(th, n.to_string(), text::FIGURE).color(th.ink3)))
}

/// The overview of `project`'s swarm: its goal and where it stands at the top, then its agents,
/// its wakes and its session, on the sidebar's rhythm. The name and state are in the top bar.
pub fn view(s: &State, th: &Theme, project: &ProjectId) -> El {
    let Some(hub) = s.hub_of(project) else {
        return col()
            .key("hub-overview")
            .px(space::X4)
            .pt(space::X5)
            .child(text::para(th, "Starting this swarm.", text::UI).color(th.ink3));
    };
    let waiting = hub
        .workers
        .iter()
        .filter(|w| matches!(w.status, ThreadStatus::NeedsApproval | ThreadStatus::NeedsInput))
        .count();
    // The goal leads, in the transcript's voice; under it, one line of where things stand.
    let goal = hub
        .settings
        .goal
        .as_deref()
        .map(str::trim)
        .filter(|g| !g.is_empty());
    let mut standing = Vec::new();
    if hub.enabled || !hub.workers.is_empty() {
        standing.push(plural(hub.workers.len(), "agent", "agents"));
    }
    if waiting > 0 {
        standing.push(format!("{waiting} waiting on you"));
    }
    let head = col()
        .key("hub-head")
        .w_full()
        .px(space::X4)
        .pt(space::X5)
        .pb(space::X2)
        .gap(space::X2)
        .child(text::line(th, "Goal", text::FIGURE).color(th.ink3))
        .child(match goal {
            Some(goal) => text::para(th, goal, text::READ).key("hub-goal").color(th.ink),
            None => text::para(
                th,
                "No goal yet. Tell the orchestrator what this project is working toward.",
                text::READ,
            )
            .key("hub-goal")
            .color(th.ink3),
        })
        .children((!standing.is_empty()).then(|| {
            text::line(th, standing.join(" · "), text::FIGURE)
                .key("hub-state")
                .color(th.ink2)
        }));
    let mut sections: Vec<El> = Vec::new();
    if let Some(alert) = &hub.alert {
        // The bar says it's paused or stopped; this says why, and how to go on.
        let stops = alert.kind.stops();
        let project = project.clone();
        let (key, words, tone) = if stops {
            ("hub-resume", "Resume", Tone::Primary)
        } else {
            ("hub-dismiss", "Dismiss", Tone::Quiet)
        };
        sections.push(
            glass::waiting(
                th,
                col()
                    .key("hub-alert")
                    .w_full()
                    .mt(space::X2)
                    .padding(space::X3)
                    .gap(space::X2)
                    .radius(radius::CONTROL),
            )
            .child(text::para(th, alert.message.clone(), text::UI).color(th.ink))
            .child(
                row().child(
                    theme::button(th, key, words, tone)
                        .on_press(move |s: &mut State| s.resume_swarm(project.clone())),
                ),
            ),
        );
    }
    // Agents: a thread's row each, the state mark at the right, the machine under the title.
    sections.push(heading(
        th,
        "hub-agents",
        &icon::BOT,
        "Agents",
        Some(hub.workers.len()),
    ));
    for worker in hub.workers.iter().take(LISTED) {
        let (status, word) = status_of(worker.status);
        let thread = worker.thread.clone();
        let meta = text::clipped(
            th,
            match &worker.machine {
                Some(m) => format!("{word} · {m}"),
                None => word.to_owned(),
            },
            text::FIGURE,
        )
        .color(if status == Status::Waiting {
            th.ink2
        } else {
            th.ink3
        });
        sections.push(
            motion::hover(
                parts::two_line_row(
                    th,
                    &format!("hub-agent-{}", worker.thread),
                    &worker.title,
                    Some(status),
                    meta,
                    None,
                )
                .role("button")
                .label(format!("{}, {word}", worker.title))
                .hit(),
                th.hover,
            )
            .on_press(move |s: &mut State| s.select(thread.clone())),
        );
    }
    if hub.workers.is_empty() {
        sections.push(quiet(th, "None yet. The orchestrator launches them as it works."));
    } else if hub.workers.len() > LISTED {
        sections.push(quiet(th, format!("{} more", hub.workers.len() - LISTED)));
    }
    // Wakes: what waits to wake it first, then the latest, newest first.
    sections.push(heading(th, "hub-wakes", &icon::CLOCK, "Wakes", None));
    let now = s.sidebar.now();
    if let Some(first) = hub.pending.first() {
        let what = match hub.pending.len() {
            1 => first.summary.clone(),
            n => plural(n, "event", "events"),
        };
        sections.push(parts::two_line_row(
            th,
            "hub-pending",
            &what,
            None,
            text::clipped(th, "wakes it next", text::FIGURE).color(th.ink3),
            Some("queued".into()),
        ));
    }
    for wake in hub.wakes.iter().take(LISTED) {
        let key = format!("hub-wake-{}", wake.id);
        let open = s.hub.expanded.contains(&key);
        let many = wake.summaries.len() > 1 || wake.events as usize > wake.summaries.len();
        let title = match (many, wake.summaries.first()) {
            (false, Some(one)) => one.clone(),
            _ => plural(wake.events as usize, "event", "events"),
        };
        let state = match wake.state {
            WakeState::Sending | WakeState::Sent => Status::Running,
            WakeState::Done => Status::Done,
            WakeState::Failed => Status::Failed,
        };
        // Under it: what became of the wake, or, for several events, the first of them.
        let mut meta = Vec::new();
        if wake.rotation {
            meta.push("fresh session".to_owned());
        }
        match (many, wake.summaries.first()) {
            (true, Some(first)) if !open => meta.push(match wake.events as usize - 1 {
                0 => first.clone(),
                n => format!("{first} and {n} more"),
            }),
            _ => meta.push(
                match wake.state {
                    WakeState::Sending => "waking it",
                    WakeState::Sent => "with the orchestrator",
                    WakeState::Done => "handled",
                    WakeState::Failed => "didn't reach it",
                }
                .into(),
            ),
        }
        let meta = meta.join(" · ");
        let line = parts::two_line_row(
            th,
            &key,
            &title,
            Some(state),
            text::clipped(th, meta, text::FIGURE).color(th.ink3),
            Some(ago(now, wake.at)),
        );
        if many {
            let toggle = key.clone();
            sections.push(
                motion::hover(
                    line.role("button")
                        .label(format!(
                            "{} events, {}",
                            wake.events,
                            if open { "hide them" } else { "show them" }
                        ))
                        .hit()
                        .expanded(open),
                    th.hover,
                )
                .on_press(move |s: &mut State| {
                    if !s.hub.expanded.remove(&toggle) {
                        s.hub.expanded.insert(toggle.clone());
                    }
                }),
            );
            if open {
                for summary in &wake.summaries {
                    sections.push(
                        row()
                            .w_full()
                            .min_h(size::ROW)
                            .pl(space::X2 + space::X3)
                            .pr(space::X2)
                            .center_y()
                            .border_sides(glass::LEFT, th.line)
                            .ml(space::X2)
                            .child(
                                text::clipped(th, summary.clone(), text::UI)
                                    .color(th.ink2)
                                    .shrink(),
                            ),
                    );
                }
            }
        } else {
            sections.push(line);
        }
    }
    if hub.pending.is_empty() && hub.wakes.is_empty() {
        sections.push(quiet(th, "Nothing yet. A finished agent wakes the orchestrator."));
    }
    // Automations: what wakes it on a schedule or a webhook, and the ways in.
    sections.extend(super::automation::view::section(s, th, project));
    // Session: where its orchestrator runs, and how far into its session.
    sections.push(heading(th, "hub-session", &icon::SERVER, "Session", None));
    let turn = if hub.enabled {
        format!("Turn {} of {}", hub.turns, hub.settings.rotate_turns())
    } else {
        "Not started".to_owned()
    };
    let place = [hub.machine.as_ref().map(|m| format!("on {m}")), hub.model.clone()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    sections.push(parts::two_line_row(
        th,
        "hub-session-row",
        &turn,
        None,
        text::clipped(th, place, text::FIGURE).color(th.ink3),
        None,
    ));
    // Started, it can be woken or stopped here; not yet, the chat's side says how to begin.
    let actions = hub.enabled.then(|| {
        let (wake, stop) = (project.clone(), project.clone());
        row()
            .key("hub-actions")
            .w_full()
            .px(space::X4)
            .py(space::X3)
            .gap(space::X2)
            .border_sides(glass::TOP, th.line)
            .child(
                theme::button(th, "hub-wake", "Wake now", Tone::Secondary)
                    .on_press(move |s: &mut State| s.wake_swarm(wake.clone())),
            )
            .child(
                theme::button(th, "hub-stop", "Stop swarm", Tone::Quiet)
                    .on_press(move |s: &mut State| s.stop_swarm(stop.clone())),
            )
    });
    col()
        .key("hub-overview")
        .role("complementary")
        .label("Swarm overview")
        .h_full()
        .child(head)
        .child(
            col()
                .key("hub-sections")
                .w_full()
                .grow(1.0)
                .shrink()
                .h(0.0)
                .px(space::X2)
                .pb(space::X4)
                .scroll(ScrollSpec { stick_bottom: false })
                .children(sections),
        )
        .children(actions)
}
