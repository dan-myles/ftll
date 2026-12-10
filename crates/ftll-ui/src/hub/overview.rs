//! A swarm's overview, left of its orchestrator's chat: its name and state, what stopped it (with
//! Resume), its goal, the agents it launched, what waits to wake it, its latest wakes and its
//! session. Panel sections and rows from `ftll-design`; amber only for what waits on you.

use ftll_protocol::hub::WakeState;
use ftll_protocol::{ProjectId, ThreadStatus};
use rune::{El, ScrollSpec, col, el, row};

use crate::app::State;
use crate::theme::parts::Tone;
use crate::theme::{self, Status, Theme, icon, parts, size, space, text};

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

/// A quiet line of a section: words in `ink3`.
fn quiet(th: &Theme, words: impl Into<String>) -> El {
    row()
        .w_full()
        .min_h(size::ROW)
        .px(space::X2)
        .center_y()
        .child(text::para(th, words, text::UI).color(th.ink3).grow(1.0).shrink())
}

/// The overview of `project`'s swarm.
pub fn view(s: &State, th: &Theme, project: &ProjectId) -> El {
    let name = s
        .store
        .shell
        .projects
        .iter()
        .find(|p| &p.id == project)
        .map_or_else(|| project.to_string(), |p| p.name.clone());
    let Some(hub) = s.hub_of(project) else {
        return col()
            .key("hub-overview")
            .px(space::X4)
            .pt(space::X6)
            .gap(space::X2)
            .child(text::line(th, name, text::TITLE).color(th.ink))
            .child(text::para(th, "Starting this swarm.", text::UI).color(th.ink3));
    };
    let (status, word) = super::display(hub);
    let head = col()
        .key("hub-head")
        .w_full()
        .px(space::X4)
        .pt(space::X6)
        .pb(space::X3)
        .gap(space::X1)
        .child(text::clipped(th, name, text::TITLE).color(th.ink))
        .child(
            row()
                .key("hub-state")
                .label(format!("Swarm state: {word}"))
                .gap(space::X2)
                .center_y()
                .child(parts::mark(th, status))
                .child(text::line(th, word, text::UI).color(th.ink2)),
        );
    let mut sections: Vec<El> = Vec::new();
    if let Some(alert) = &hub.alert {
        // The head already says it's paused or stopped; this says why, and how to go on.
        let stops = alert.kind.stops();
        let project = project.clone();
        let (key, words, tone) = if stops {
            ("hub-resume", "Resume", Tone::Primary)
        } else {
            ("hub-dismiss", "Dismiss", Tone::Quiet)
        };
        sections.push(
            col()
                .key("hub-alert")
                .w_full()
                .px(space::X4)
                .pb(space::X3)
                .gap(space::X2)
                .child(text::para(th, alert.message.clone(), text::UI).color(th.ink2))
                .child(
                    row().child(
                        theme::button(th, key, words, tone)
                            .on_press(move |s: &mut State| s.resume_swarm(project.clone())),
                    ),
                ),
        );
    }
    let goal = match hub
        .settings
        .goal
        .as_deref()
        .map(str::trim)
        .filter(|g| !g.is_empty())
    {
        Some(goal) => row()
            .w_full()
            .px(space::X2)
            .py(space::X1)
            .child(text::para(th, goal, text::READ).color(th.ink).grow(1.0).shrink()),
        None => quiet(
            th,
            "No goal yet. Tell the orchestrator what this project is working toward.",
        ),
    };
    sections.push(parts::panel_section(th, "hub-goal", "Goal", true, vec![goal]));
    let mut agents: Vec<El> = hub
        .workers
        .iter()
        .take(LISTED)
        .map(|worker| {
            let (status, word) = status_of(worker.status);
            let thread = worker.thread.clone();
            let tail = worker
                .machine
                .as_ref()
                .map(|m| text::line(th, m.to_string(), text::FIGURE).color(th.ink3));
            row()
                .key(format!("hub-agent-{}", worker.thread))
                .role("button")
                .label(format!("{}, {word}", worker.title))
                .hit()
                .w_full()
                .min_h(size::ROW)
                .px(space::X2)
                .gap(space::X2)
                .center_y()
                .child(
                    el().size(icon::SIZE, icon::SIZE)
                        .center()
                        .child(parts::mark(th, status)),
                )
                .child(
                    text::clipped(th, worker.title.clone(), text::UI)
                        .color(th.ink)
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                )
                .children(tail)
                .on_press(move |s: &mut State| s.select(thread.clone()))
        })
        .collect();
    if hub.workers.is_empty() {
        agents.push(quiet(th, "None yet. The orchestrator launches them as it works."));
    } else if hub.workers.len() > LISTED {
        agents.push(quiet(th, format!("{} more", hub.workers.len() - LISTED)));
    }
    sections.push(parts::panel_section(
        th,
        "hub-agents",
        &format!("Agents, {}", hub.workers.len()),
        false,
        agents,
    ));
    let now = s.sidebar.now();
    let mut wakes: Vec<El> = Vec::new();
    // What waits to wake it, first.
    if let Some(first) = hub.pending.first() {
        let what = match hub.pending.len() {
            1 => first.summary.clone(),
            n => plural(n, "event", "events"),
        };
        wakes.push(
            parts::panel_row(
                th,
                &icon::CLOCK,
                text::clipped(th, what, text::UI).color(th.ink),
                Some(text::line(th, "waiting", text::FIGURE).color(th.ink3)),
            )
            .key("hub-pending"),
        );
    }
    for wake in hub.wakes.iter().take(LISTED) {
        let key = format!("hub-wake-{}", wake.id);
        let open = s.hub.expanded.contains(&key);
        let many = wake.summaries.len() > 1 || wake.events as usize > wake.summaries.len();
        let mut what = match (many, wake.summaries.first()) {
            (false, Some(one)) => one.clone(),
            _ => plural(wake.events as usize, "event", "events"),
        };
        if wake.rotation {
            what = format!("Fresh session, {what}");
        }
        // A many-event wake leads with its disclosure; a single one with its state.
        let state = match wake.state {
            WakeState::Sending | WakeState::Sent => Status::Running,
            WakeState::Done => Status::Done,
            WakeState::Failed => Status::Failed,
        };
        let lead = if many {
            icon::small(
                if open {
                    &icon::CHEVRON_DOWN
                } else {
                    &icon::CHEVRON_RIGHT
                },
                th.ink2,
            )
        } else {
            parts::mark(th, state)
        };
        let tail = format!(
            "{}{}",
            if wake.state == WakeState::Failed {
                "failed · "
            } else {
                ""
            },
            ago(now, wake.at)
        );
        let line = row()
            .key(key.clone())
            .w_full()
            .min_h(size::ROW)
            .px(space::X2)
            .gap(space::X2)
            .center_y()
            .child(el().size(icon::SIZE, icon::SIZE).center().child(lead))
            .child(
                text::clipped(th, what, text::UI)
                    .color(th.ink)
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0),
            )
            .child(text::line(th, tail, text::FIGURE).color(th.ink3));
        if many {
            let toggle = key.clone();
            wakes.push(
                line.role("button")
                    .label(format!("{} events, show them", wake.events))
                    .hit()
                    .expanded(open)
                    .on_press(move |s: &mut State| {
                        if !s.hub.expanded.remove(&toggle) {
                            s.hub.expanded.insert(toggle.clone());
                        }
                    }),
            );
            if open {
                for summary in &wake.summaries {
                    wakes.push(
                        row()
                            .w_full()
                            .min_h(size::ROW)
                            .pl(space::X2 + icon::SIZE + space::X2)
                            .pr(space::X2)
                            .center_y()
                            .child(
                                text::clipped(th, summary.clone(), text::UI)
                                    .color(th.ink2)
                                    .shrink(),
                            ),
                    );
                }
            }
        } else {
            wakes.push(line);
        }
    }
    if wakes.is_empty() {
        wakes.push(quiet(th, "Nothing yet. A finished agent wakes the orchestrator."));
    }
    sections.push(parts::panel_section(th, "hub-wakes", "Wakes", false, wakes));
    let session = format!(
        "Turn {} of {}{}{}",
        hub.turns,
        hub.settings.rotate_turns(),
        hub.machine
            .as_ref()
            .map(|m| format!(", on {m}"))
            .unwrap_or_default(),
        hub.model.as_ref().map(|m| format!(", {m}")).unwrap_or_default()
    );
    sections.push(parts::panel_section(
        th,
        "hub-session",
        "Session",
        false,
        vec![quiet(th, session)],
    ));
    let actions = {
        let (wake, stop, start) = (project.clone(), project.clone(), project.clone());
        let mut actions = row()
            .key("hub-actions")
            .w_full()
            .px(space::X4)
            .py(space::X3)
            .gap(space::X2);
        if hub.enabled {
            actions = actions
                .child(
                    theme::button(th, "hub-wake", "Wake now", Tone::Secondary)
                        .on_press(move |s: &mut State| s.wake_swarm(wake.clone())),
                )
                .child(
                    theme::button(th, "hub-stop", "Stop swarm", Tone::Quiet)
                        .on_press(move |s: &mut State| s.stop_swarm(stop.clone())),
                );
        } else {
            actions = actions.child(
                theme::button(th, "hub-start", "Start swarm", Tone::Primary)
                    .on_press(move |s: &mut State| s.start_swarm(start.clone())),
            );
        }
        actions
    };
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
                .scroll(ScrollSpec { stick_bottom: false })
                .children(sections),
        )
        .child(actions)
}
