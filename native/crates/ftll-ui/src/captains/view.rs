//! A named swarm's page, on the swarm page's frame: its overview at the left (what it's for,
//! where things stand, its agents, its wakes, where it runs, its actions), and at the right its
//! chat with Board and Drive as tabs over it. Parts from `ftll-design`; amber only for what waits
//! on you.

use crate::i18n::Translate;
use ftll_protocol::captain::{Captain, RunsOn};
use ftll_protocol::hub::WakeState;
use ftll_protocol::{MachineId, ThreadStatus};
use rune::{El, ScrollSpec, col, row};

use super::Tab;
use crate::app::State;
use crate::hub::overview::{ago, quiet};
use crate::theme::parts::{PanelTab, Tone};
use crate::theme::{self, Status, Theme, glass, icon, motion, parts, size, space, text};

/// Agents and wakes listed before the rest are counted.
const LISTED: usize = 8;

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

fn status_of(status: ThreadStatus) -> (Status, &'static str) {
    match status {
        ThreadStatus::Running => (Status::Running, "working"),
        ThreadStatus::NeedsApproval | ThreadStatus::NeedsInput => (Status::Waiting, "waiting on you"),
        ThreadStatus::Failed => (Status::Failed, "failed"),
        ThreadStatus::Interrupted => (Status::Done, "stopped"),
        ThreadStatus::Idle => (Status::Done, "done"),
    }
}

/// Where its agents run, in words.
pub fn runs_on(runs_on: &RunsOn) -> String {
    match runs_on {
        RunsOn::Any => "anywhere".into(),
        RunsOn::Machines { machines } => machines
            .iter()
            .map(MachineId::as_str)
            .collect::<Vec<_>>()
            .join(", "),
    }
}

/// The top bar's title row while its page shows: its name and its state.
pub fn bar_title(s: &State, th: &Theme) -> El {
    let Some(captain) = s.open_captain_page() else {
        return rune::el();
    };
    let (status, word) = super::display(captain);
    let word = th.tr(word);
    let owner = ftll_protocol::swarm::Owner::Named {
        captain: captain.id.clone(),
    };
    let target = (captain.project.clone(), owner.clone());
    row()
        .key("hub-title")
        .h_full()
        .px(space::X5)
        .gap(space::X3)
        .center_y()
        .child(
            text::clipped(th, captain.name.clone(), text::UI_STRONG)
                .color(th.ink)
                .shrink(),
        )
        .child(
            row()
                .key("hub-title-state")
                .gap(space::X2)
                .center_y()
                .child(parts::mark(th, status))
                .child(text::line(th, word, text::UI).color(th.ink2)),
        )
        .children(s.batch_shown(&captain.project, &owner).map(|_| {
            row().grow(1.).justify_end().child(
                theme::button(th, "swarm-batch-start", th.tr("Start a batch"), Tone::Primary)
                    .on_press(move |s: &mut State| s.start_batch(Some(target.clone()))),
            )
        }))
}

/// The page: the overview, then the chat (or Board, or the Drive) filling the rest.
pub fn view(s: &State, th: &Theme, window: (f32, f32)) -> El {
    let Some(captain) = s.open_captain_page() else {
        return crate::thread::view(s, th, window);
    };
    let project = captain.project.clone();
    let tab = s.hub.captains.tab;
    let owner = ftll_protocol::swarm::Owner::Named {
        captain: captain.id.clone(),
    };
    // Batches (H10): an open batch takes the column over any tab.
    let shown = s.batch_shown(&project, &owner);
    let body = match tab {
        _ if shown.is_some() => crate::captains::swarm::view(s, th, shown.expect("checked")),
        Tab::Board => crate::hub::board::view::view(s, th, &project),
        Tab::Drive => super::drive::view(s, th),
        Tab::Chat if s.selected.is_some() => crate::thread::view(s, th, window),
        Tab::Chat => col().key("hub-chat-waiting").grow(1.0).w_full().center().child(
            text::para(
                th,
                th.tr("Its chat opens once a machine with this project is online."),
                text::UI,
            )
            .color(th.ink3),
        ),
    };
    row()
        .key("hub")
        .role("main")
        .label(th.tr("Swarm"))
        .grow(1.0)
        .shrink()
        .w_full()
        .h(0.0)
        .child(
            motion::screen(match shown {
                Some(batch) => super::swarm::overview(s, th, captain, batch),
                None => overview(s, th, captain),
            })
            .w(if shown.is_some() {
                292.
            } else {
                crate::hub::overview_width(window.0)
            })
            .h_full()
            .border_sides(glass::RIGHT, th.line),
        )
        .child(
            col()
                .key("hub-chat")
                .grow(1.0)
                .shrink()
                .w(0.0)
                .h_full()
                .child(tabs(s, th))
                // Keep the incoming tab readable throughout the switch.
                .child(motion::page(th, body)),
        )
}

fn tabs(s: &State, th: &Theme) -> El {
    let mut specs = vec![
        PanelTab {
            key: "named-chat",
            name: "Chat",
            icon: &icon::MESSAGES_SQUARE,
        },
        PanelTab {
            key: "named-issues",
            name: th.tr("Board"),
            icon: &icon::LIST_TREE,
        },
        PanelTab {
            key: "named-drive",
            name: th.tr("Drive"),
            icon: &icon::FILE_TEXT,
        },
    ];
    // Batches (H10): the batch's view is no tab's.
    let batch = s.open_captain_page().is_some_and(|c| {
        let owner = ftll_protocol::swarm::Owner::Named {
            captain: c.id.clone(),
        };
        s.batch_shown(&c.project, &owner).is_some()
    });
    // Motion (A1): an open batch is a crumb at the strip's end the lit pill moves to.
    if batch {
        specs.push(PanelTab {
            key: "named-batch",
            name: th.tr("Batch"),
            icon: &icon::LIST_TREE,
        });
    }
    let on = match s.hub.captains.tab {
        _ if batch => 3,
        Tab::Chat => 0,
        Tab::Board => 1,
        Tab::Drive => 2,
    };
    let strip = parts::panel_tabs(th, &specs, on, s.git.open, |tab, n| {
        if n == 1 {
            return tab.on_press(State::open_swarm_board);
        }
        if n == 3 {
            // Motion (A1): the open batch's crumb; it is where you are.
            return tab;
        }
        tab.on_press(move |s: &mut State| {
            s.close_batch();
            s.captain_tab(if n == 0 { Tab::Chat } else { Tab::Drive })
        })
    })
    .key("named-tabs");
    row()
        .key("hub-tabs-head")
        .w_full()
        .h(size::BAR)
        .px(space::X2)
        .center_y()
        .border_sides(glass::BOTTOM, th.line)
        .child(strip)
}

fn overview(s: &State, th: &Theme, captain: &Captain) -> El {
    let waiting = super::waiting(captain);
    let goal = captain
        .settings
        .goal
        .as_deref()
        .map(str::trim)
        .filter(|g| !g.is_empty());
    let mut standing = vec![plural(captain.crew.len(), th.tr("agent"), th.tr("agents"))];
    if captain.issues > 0 {
        standing.push(plural(
            captain.issues as usize,
            th.tr("open task"),
            th.tr("open tasks"),
        ));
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
        .pb(space::X2)
        .gap(space::X2)
        .child(text::line(th, th.tr("Goal"), text::FIGURE).color(th.ink3))
        .child(match goal {
            Some(goal) => text::para(th, goal, text::READ).key("hub-goal").color(th.ink),
            None => text::para(
                th,
                th.tr("No goal yet. Tell it in its chat what it's for."),
                text::READ,
            )
            .key("hub-goal")
            .color(th.ink3),
        })
        .child(
            text::line(th, standing.join(" · "), text::FIGURE)
                .key("hub-state")
                .color(th.ink2),
        );
    let mut sections: Vec<El> = Vec::new();
    if let Some(alert) = &captain.alert {
        let id = captain.id.clone();
        let (key, words, tone) = if alert.kind.stops() {
            ("hub-resume", th.tr("Resume"), Tone::Primary)
        } else {
            ("hub-dismiss", th.tr("Dismiss"), Tone::Quiet)
        };
        sections.push(
            // Stopped until you resume it, the swarm waits on you: the approval's bracketed
            // card. A note that only informs is a plain card.
            if alert.kind.stops() {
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
                        .on_press(move |s: &mut State| s.resume_captain(id.clone())),
                ),
            ),
        );
    }
    sections.push(super::repositories::view(s, th, captain));
    // Batches (H10): its batches as cards, and the way to start one.
    sections.extend(crate::captains::swarm::section(
        s,
        th,
        &captain.project,
        &ftll_protocol::swarm::Owner::Named {
            captain: captain.id.clone(),
        },
    ));
    // Its agents: a thread's row each, the machine under the title.
    sections.push(parts::pane_heading(
        th,
        "named-agents",
        &icon::BOT,
        th.tr("Agents"),
        Some(captain.crew.len()),
    ));
    for worker in captain.crew.iter().take(LISTED) {
        let (status, word) = status_of(worker.status);
        let word = th.tr(word);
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
        // Motion (A1): an agent it launches rises in.
        sections.push(
            motion::hover(
                motion::enter(parts::two_line_row(
                    th,
                    &format!("named-agent-{}", worker.thread),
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
    if captain.crew.is_empty() {
        sections.push(quiet(th, th.tr("None yet. It launches them as it works.")));
    } else if captain.crew.len() > LISTED {
        sections.push(quiet(
            th,
            localized!(th, "{} more", "{} más", captain.crew.len() - LISTED),
        ));
    }
    // Wakes: what waits to wake it, then the latest.
    sections.push(parts::pane_heading(
        th,
        "named-wakes",
        &icon::CLOCK,
        th.tr("Wakes"),
        None,
    ));
    let now = s.sidebar.now();
    if let Some(first) = captain.pending.first() {
        let what = match captain.pending.len() {
            1 => first.summary.clone(),
            n => plural(n, th.tr("event"), th.tr("events")),
        };
        sections.push(parts::two_line_row(
            th,
            "named-pending",
            &what,
            None,
            text::clipped(th, th.tr("wakes it next"), text::FIGURE).color(th.ink3),
            Some(th.tr("queued").into()),
        ));
    }
    for wake in captain.wakes.iter().take(LISTED) {
        let title = match (wake.events, wake.summaries.first()) {
            (1, Some(one)) => one.clone(),
            (n, _) => plural(n as usize, th.tr("event"), th.tr("events")),
        };
        let state = match wake.state {
            WakeState::Sending | WakeState::Sent => Status::Running,
            WakeState::Done => Status::Done,
            WakeState::Failed => Status::Failed,
        };
        let meta = match wake.state {
            WakeState::Sending => th.tr("waking it"),
            WakeState::Sent => th.tr("with the orchestrator"),
            WakeState::Done => "handled",
            WakeState::Failed => th.tr("didn't reach it"),
        };
        sections.push(parts::two_line_row(
            th,
            &format!("named-wake-{}", wake.id),
            &title,
            Some(state),
            text::clipped(th, meta, text::FIGURE).color(th.ink3),
            Some(ago(now, wake.at)),
        ));
    }
    if captain.pending.is_empty() && captain.wakes.is_empty() {
        sections.push(quiet(
            th,
            th.tr("Nothing yet. An agent finishing or asking wakes it."),
        ));
    }
    // Where it runs.
    sections.push(parts::pane_heading(
        th,
        "named-session",
        &icon::SERVER,
        th.tr("Runs on"),
        None,
    ));
    let place = [
        captain
            .machine
            .as_ref()
            .map(|m| localized!(th, "on {m}", "en {m}")),
        captain.model.clone(),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    sections.push(parts::two_line_row(
        th,
        "named-session-row",
        &localized!(
            th,
            "Turn {} of {}",
            "Turno {} de {}",
            captain.turns,
            captain.settings.rotate_turns()
        ),
        None,
        text::clipped(
            th,
            if place.is_empty() {
                "starting".into()
            } else {
                place
            },
            text::FIGURE,
        )
        .color(th.ink3),
        None,
    ));
    sections.push(parts::two_line_row(
        th,
        "named-runs-on",
        th.tr("Its agents"),
        None,
        text::clipped(
            th,
            localized!(th, "on {}", "en {}", runs_on(&captain.runs_on)),
            text::FIGURE,
        )
        .color(th.ink3),
        None,
    ));
    let (wake, archive, demote, delete) = (
        captain.id.clone(),
        captain.id.clone(),
        captain.id.clone(),
        captain.id.clone(),
    );
    let confirm = s.hub.captains.confirm_delete;
    let actions = col()
        .key("hub-actions")
        .w_full()
        .px(space::X4)
        .py(space::X3)
        .gap(space::X2)
        .border_sides(glass::TOP, th.line)
        .child(
            row()
                .gap(space::X2)
                .child(
                    theme::button(th, "named-wake", th.tr("Wake now"), Tone::Secondary)
                        .on_press(move |s: &mut State| s.wake_captain(wake.clone())),
                )
                .child(
                    theme::button(th, "named-archive", th.tr("Archive"), Tone::Quiet)
                        .on_press(move |s: &mut State| s.archive_captain(archive.clone())),
                ),
        )
        .child(
            row()
                .gap(space::X2)
                .child(
                    theme::button(th, "named-demote", th.tr("Make it a thread"), Tone::Quiet)
                        .on_press(move |s: &mut State| s.demote_captain(demote.clone())),
                )
                .child(
                    theme::button(
                        th,
                        "named-delete",
                        if confirm {
                            th.tr("Delete it and its chat")
                        } else {
                            th.tr("Delete…")
                        },
                        if confirm { Tone::Primary } else { Tone::Quiet },
                    )
                    .on_press(move |s: &mut State| s.delete_captain(delete.clone())),
                ),
        );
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
        .child(actions)
}
