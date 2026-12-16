//! A swarm's overview, left of its orchestrator's chat: its name and state, what stopped it (with
//! Resume), its goal, the agents it launched, what waits to wake it, its latest wakes and its
//! session. Panel sections and rows from `ftll-design`; amber only for what waits on you.

use crate::i18n::Translate;
use ftll_protocol::hub::WakeState;
use ftll_protocol::{ProjectId, ThreadStatus};
use rune::{El, ScrollSpec, col, row};

use crate::app::State;
use crate::theme::parts::Tone;
use crate::theme::{self, Status, Theme, glass, icon, motion, parts, size, space, text};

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

fn plural(th: &Theme, n: usize, one: &'static str, many: &'static str) -> String {
    format!("{n} {}", th.tr(if n == 1 { one } else { many }))
}

/// An empty swarm tab leads back to the conversation that can fill it.
pub(super) fn empty_tab(th: &Theme, title: &str, hint: &str, key: &'static str, chat: fn(&mut State)) -> El {
    col()
        .w_full()
        .child(
            text::line(th, title.to_owned(), text::TITLE)
                .color(th.ink)
                .pb(space::X2),
        )
        .child(text::para(th, hint.to_owned(), text::READ).color(th.ink2))
        .child(
            row()
                .pt(space::X4)
                .child(theme::button(th, key, th.tr("Open the chat"), Tone::Primary).on_press(chat)),
        )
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

/// A section's heading beside the sidebar: [`parts::pane_heading`], for the swarm page and its
/// automations.
pub(crate) fn heading(
    th: &Theme,
    key: &str,
    glyph: &'static rune::Icon,
    name: &str,
    count: Option<usize>,
) -> El {
    parts::pane_heading(th, key, glyph, name, count)
}

/// The overview of `project`'s swarm: its goal and where it stands at the top, then its agents,
/// its wakes and its session, on the sidebar's rhythm. The name and state are in the top bar.
pub fn view(s: &State, th: &Theme, project: &ProjectId) -> El {
    let Some(hub) = s.hub_of(project) else {
        return col()
            .key("hub-overview")
            .px(space::X4)
            .pt(space::X5)
            .child(text::para(th, th.tr("Starting this swarm."), text::UI).color(th.ink3));
    };
    // Board: its agents asking and what on its Board waits on you, as its row counts them.
    let waiting = super::waiting(hub);
    // The goal leads, in the transcript's voice; under it, one line of where things stand.
    let goal = hub
        .settings
        .goal
        .as_deref()
        .map(str::trim)
        .filter(|g| !g.is_empty());
    let mut standing = Vec::new();
    if hub.enabled || !hub.workers.is_empty() {
        standing.push(plural(th, hub.workers.len(), "agent", "agents"));
    }
    if waiting > 0 {
        standing.push(localized!(
            th,
            "{waiting} waiting on you",
            "Pendientes: {waiting}"
        ));
    }
    let head = col()
        .key("hub-head")
        .w_full()
        .px(space::X4)
        .pt(space::X5)
        .pb(space::X4)
        .gap(space::X2)
        .border_sides(glass::BOTTOM, th.line)
        .child(text::line(th, th.tr("Goal"), text::SECTION).color(th.ink2))
        .child(match goal {
            Some(goal) => text::para(th, goal, text::READ_STRONG)
                .key("hub-goal")
                .color(th.ink),
            None => text::para(
                th,
                th.tr("No goal yet. Tell the orchestrator what this project is working toward."),
                text::READ,
            )
            .key("hub-goal")
            .color(th.ink3),
        })
        .children((!standing.is_empty()).then(|| {
            text::figure(th, standing.join(" · "))
                .key("hub-state")
                .color(th.ink2)
        }));
    let mut sections: Vec<El> = Vec::new();
    // Hub finish (H11): what the swarm asks of you leads the page.
    sections.extend(outbox(s, th, project));
    if let Some(alert) = &hub.alert {
        // The bar says it's paused or stopped; this says why, and how to go on.
        let stops = alert.kind.stops();
        let project = project.clone();
        let (key, words, tone) = if stops {
            ("hub-resume", th.tr("Resume"), Tone::Primary)
        } else {
            ("hub-dismiss", th.tr("Dismiss"), Tone::Quiet)
        };
        sections.push(
            // Stopped until you resume it, the swarm waits on you: the approval's bracketed
            // card. A note that only informs is a plain card.
            if stops {
                crate::approvals::waiting_request(th, "hub-alert".into()).mt(space::X2)
            } else {
                glass::card(
                    th,
                    col()
                        .key("hub-alert")
                        .w_full()
                        .mt(space::X2)
                        .padding(space::X3)
                        .gap(space::X2),
                )
            }
            .child(text::para(th, alert.message.clone(), text::UI).color(th.ink))
            .child(
                row().child(
                    theme::button(th, key, words, tone)
                        .on_press(move |s: &mut State| s.resume_swarm(project.clone())),
                ),
            ),
        );
    }
    // Batches (H10): its batches as A1's cards, and the way to start one.
    if hub.enabled {
        sections.extend(crate::captains::swarm::section(
            s,
            th,
            project,
            &ftll_protocol::swarm::Owner::Project,
        ));
    }
    // Hub finish (H11): the day's numbers.
    sections.extend(today(th, hub));
    // Agents: a thread's row each, the state mark at the right, the machine under the title.
    sections.push(parts::pane_heading(
        th,
        "hub-agents",
        &icon::BOT,
        th.tr("Agents"),
        Some(hub.workers.len()),
    ));
    // Hub finish (H11): the active ones first, waiting on you ahead of working.
    let mut workers: Vec<&ftll_protocol::hub::Worker> = hub.workers.iter().collect();
    workers.sort_by_key(|w| match w.status {
        ThreadStatus::NeedsApproval | ThreadStatus::NeedsInput => 0,
        ThreadStatus::Running => 1,
        _ => 2,
    });
    for worker in workers.into_iter().take(LISTED) {
        let (status, word) = status_of(worker.status);
        let word = th.tr(word);
        let thread = worker.thread.clone();
        let meta = text::caption(
            th,
            match &worker.machine {
                Some(m) => format!("{word} · {m}"),
                None => word.to_owned(),
            },
        )
        .color(if status == Status::Waiting {
            th.ink2
        } else {
            th.ink3
        });
        // Motion (A1): an agent the orchestrator launches rises in.
        sections.push(
            motion::hover(
                motion::enter(parts::two_line_row(
                    th,
                    &format!("hub-agent-{}", worker.thread),
                    &worker.title,
                    Some(status),
                    meta,
                    None,
                ))
                .role("button")
                .label(format!("{}, {word}", worker.title))
                .hit(),
                th.hover,
            )
            .on_press(move |s: &mut State| s.select(thread.clone())),
        );
    }
    if hub.workers.is_empty() {
        sections.push(quiet(
            th,
            th.tr("None yet. The orchestrator launches them as it works."),
        ));
    } else if hub.workers.len() > LISTED {
        sections.push(quiet(
            th,
            localized!(th, "{} more", "{} más", hub.workers.len() - LISTED),
        ));
    }
    // Wakes: what waits to wake it first, then the latest, newest first.
    sections.push(parts::pane_heading(
        th,
        "hub-wakes",
        &icon::CLOCK,
        th.tr("Wakes"),
        None,
    ));
    let now = s.sidebar.now();
    if let Some(first) = hub.pending.first() {
        let what = match hub.pending.len() {
            1 => first.summary.clone(),
            n => plural(th, n, "event", "events"),
        };
        sections.push(parts::two_line_row(
            th,
            "hub-pending",
            &what,
            None,
            text::caption(th, th.tr("wakes it next")).color(th.ink3),
            Some(th.tr("queued").into()),
        ));
    }
    for wake in hub.wakes.iter().take(LISTED) {
        let key = format!("hub-wake-{}", wake.id);
        let open = s.hub.expanded.contains(&key);
        let many = wake.summaries.len() > 1 || wake.events as usize > wake.summaries.len();
        let title = match (many, wake.summaries.first()) {
            (false, Some(one)) => one.clone(),
            _ => plural(th, wake.events as usize, "event", "events"),
        };
        let state = match wake.state {
            WakeState::Sending | WakeState::Sent => Status::Running,
            WakeState::Done => Status::Done,
            WakeState::Failed => Status::Failed,
        };
        // Under it: what became of the wake, or, for several events, the first of them.
        let mut meta = Vec::new();
        if wake.rotation {
            meta.push(th.tr("fresh session").to_owned());
        }
        match (many, wake.summaries.first()) {
            (true, Some(first)) if !open => meta.push(match wake.events as usize - 1 {
                0 => first.clone(),
                n => localized!(th, "{first} and {n} more", "{first} y {n} más"),
            }),
            _ => meta.push(
                match wake.state {
                    WakeState::Sending => th.tr("waking it"),
                    WakeState::Sent => th.tr("with the orchestrator"),
                    WakeState::Done => "handled",
                    WakeState::Failed => th.tr("didn't reach it"),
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
            text::caption(th, meta).color(th.ink3),
            Some(ago(now, wake.at)),
        );
        if many {
            let toggle = key.clone();
            sections.push(
                motion::hover(
                    line.role("button")
                        .label(localized!(
                            th,
                            "{} events, {}",
                            "{} eventos, {}",
                            wake.events,
                            if open {
                                th.tr("hide them")
                            } else {
                                th.tr("show them")
                            }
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
        sections.push(quiet(
            th,
            th.tr("Nothing yet. A finished agent wakes the orchestrator."),
        ));
    }
    // Automations: what wakes it on a schedule or a webhook, and the ways in.
    sections.extend(super::automation::view::section(s, th, project));
    // Hub finish (H11): what each role spent.
    sections.extend(spend(th, hub));
    // Session: where its orchestrator runs, and how far into its session.
    sections.push(parts::pane_heading(
        th,
        "hub-session",
        &icon::SERVER,
        th.tr("Session"),
        None,
    ));
    let turn = if hub.enabled {
        localized!(
            th,
            "Turn {} of {}",
            "Turno {} de {}",
            hub.turns,
            hub.settings.rotate_turns()
        )
    } else {
        th.tr("Not started").to_owned()
    };
    let place = [
        hub.machine.as_ref().map(|m| localized!(th, "on {m}", "en {m}")),
        hub.model.clone(),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    sections.push(parts::two_line_row(
        th,
        "hub-session-row",
        &turn,
        None,
        text::caption(th, place).color(th.ink3),
        None,
    ));
    // Hub finish (H11): its model, picked as the chat's composer picks it.
    if hub.enabled && hub.pm.is_some() && s.selected == hub.pm {
        // The thread's own model, as its machine reports it: what the next turn runs on.
        let model = hub
            .pm
            .as_ref()
            .and_then(|pm| s.store.shell.thread(pm))
            .and_then(|t| t.model.clone())
            .or_else(|| hub.model.clone())
            .unwrap_or_else(|| th.tr("The machine's default").to_owned());
        sections.push(
            motion::hover(
                parts::two_line_row(
                    th,
                    "hub-model",
                    &model,
                    None,
                    text::caption(th, th.tr("Orchestrator model · change")).color(th.ink3),
                    None,
                )
                .role("button")
                .label(localized!(
                    th,
                    "Orchestrator model, {model}. Change it",
                    "Modelo del orquestador, {model}. Cambiar"
                ))
                .focusable(true)
                .hit(),
                th.hover,
            )
            .on_press(|s: &mut State| s.open_model_picker()),
        );
    }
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
                theme::button(th, "hub-wake", th.tr("Wake now"), Tone::Secondary)
                    .on_press(move |s: &mut State| s.wake_swarm(wake.clone())),
            )
            .child(
                theme::button(th, "hub-stop", th.tr("Stop swarm"), Tone::Quiet)
                    .on_press(move |s: &mut State| s.stop_swarm(stop.clone())),
            )
    });
    col()
        .key("hub-overview")
        .role("complementary")
        .label(th.tr("Swarm overview"))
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

// Hub finish (H11)

/// The Outbox, on top: what the swarm asks of you, each opening in the Inbox.
fn outbox(s: &State, th: &Theme, project: &ProjectId) -> Vec<El> {
    let Some(queue) = &s.store.queue else {
        return Vec::new();
    };
    let asks: Vec<_> = queue
        .entries
        .iter()
        .filter(|e| e.swarm && e.project.as_ref() == Some(project))
        .collect();
    if asks.is_empty() {
        return Vec::new();
    }
    let now = s.sidebar.now();
    let mut out = vec![parts::pane_heading(
        th,
        "hub-outbox",
        &icon::INBOX,
        th.tr("Outbox"),
        Some(asks.len()),
    )];
    for entry in asks.into_iter().take(LISTED) {
        let key = entry.key.clone();
        let meta = match (entry.urgent, entry.options.len()) {
            (true, 0) => "urgent".to_owned(),
            (true, n) => localized!(th, "urgent · {n} answers", "urgente · {n} respuestas"),
            (false, 0) => th.tr("for you").to_owned(),
            (false, n) => localized!(th, "{n} answers", "{n} respuestas"),
        };
        out.push(
            motion::hover(
                parts::two_line_row(
                    th,
                    &format!("hub-outbox-{}", entry.key),
                    &entry.title,
                    Some(Status::Waiting),
                    text::caption(th, meta.clone()).color(th.ink2),
                    Some(ago(now, entry.at)),
                )
                .role("button")
                .label(localized!(
                    th,
                    "{}, {meta}. Open it in the Inbox",
                    "{}, {meta}. Abrir en la bandeja",
                    entry.title
                ))
                .focusable(true)
                .hit(),
                th.hover,
            )
            .on_press(move |s: &mut State| s.open_entry(key.clone())),
        );
    }
    out
}

/// The day's numbers: wakes, agents' runs and the Board, in two rows.
fn today(th: &Theme, hub: &ftll_protocol::hub::Hub) -> Vec<El> {
    let m = &hub.metrics;
    if !hub.enabled && m.wakes_day == 0 && m.finished_day == 0 {
        return Vec::new();
    }
    let mut runs = vec![
        plural(th, m.wakes_day as usize, "wake", "wakes"),
        localized!(th, "{} finished", "{} finalizadas", m.finished_day),
    ];
    if m.failed_day > 0 {
        runs.push(localized!(th, "{} failed", "{} fallidas", m.failed_day));
    }
    vec![
        parts::pane_heading(th, "hub-today", &icon::CLOCK, th.tr("Today"), None),
        parts::two_line_row(
            th,
            "hub-today-runs",
            &runs.join(" · "),
            None,
            text::caption(th, th.tr("in the last 24 hours")).color(th.ink3),
            None,
        ),
        parts::two_line_row(
            th,
            "hub-today-board",
            &localized!(
                th,
                "{} open · {} done",
                "{} abiertas · {} completadas",
                super::board::view::fmt_count(m.tasks_open),
                super::board::view::fmt_count(m.tasks_done)
            ),
            None,
            text::caption(th, th.tr("tasks on its Board")).color(th.ink3),
            None,
        ),
    ]
}

/// Token counts share one decimal of precision, with whole units shown as 12k or 1M.
pub(crate) fn tokens(n: u64) -> String {
    if n < 1_000 {
        return n.to_string();
    }
    let (step, suffix) = if n < 999_950 { (100, "k") } else { (100_000, "M") };
    let tenths = n.saturating_add(step / 2) / step;
    if tenths.is_multiple_of(10) {
        format!("{}{suffix}", tenths / 10)
    } else {
        format!("{}.{}{suffix}", tenths / 10, tenths % 10)
    }
}

/// What each role spent since the swarm started: its orchestrator, its agents, their delegates
/// and its dreams.
fn spend(th: &Theme, hub: &ftll_protocol::hub::Hub) -> Vec<El> {
    use ftll_protocol::hub::UsageRole;
    if hub.metrics.usage.is_empty() {
        return Vec::new();
    }
    let mut out = vec![parts::pane_heading(
        th,
        "hub-spend",
        &icon::BOT,
        th.tr("Spend"),
        None,
    )];
    for usage in &hub.metrics.usage {
        let Some(role) = usage.role else { continue };
        let name = match role {
            UsageRole::Orchestrator => th.tr("Orchestrator"),
            UsageRole::Worker => th.tr("Agents"),
            UsageRole::Delegate => th.tr("Their delegates"),
            UsageRole::Dream => th.tr("Dreams"),
        };
        let meta = localized!(
            th,
            "{} · {} in · {} out",
            "{} · {} de entrada · {} de salida",
            plural(th, usage.runs as usize, "run", "runs"),
            tokens(usage.input),
            tokens(usage.output)
        );
        let cost = (usage.cost > 0.0).then(|| format!("${:.2}", usage.cost));
        out.push(parts::two_line_row(
            th,
            &format!("hub-spend-{}", role.name()),
            name,
            None,
            text::caption(th, meta).color(th.ink3),
            cost,
        ));
    }
    out
}
