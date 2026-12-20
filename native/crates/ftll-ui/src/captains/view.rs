//! Chat keeps the swarm overview on the right. An open batch has its own index
//! on the left. Drive and Board use the full workspace width.

use crate::i18n::Translate;
use crate::theme::font;
use ftll_design::theme::brand::{self, palette};
use ftll_protocol::MachineId;
use ftll_protocol::captain::{Captain, RunsOn};
use ftll_protocol::hub::WakeState;
use rune::{El, ScrollSpec, col, row};

use super::Tab;
use crate::app::State;
use crate::hub::overview::{ago, quiet};
use crate::theme::parts::{PanelTab, Tone};
use crate::theme::{self, Status, Theme, glass, icon, motion, parts, size, space, text};

const BATCH_WIDTH: f32 = 292.;

/// Agents and wakes listed before the rest are counted.
const LISTED: usize = 8;

fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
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
    let target = (captain.project.clone(), owner);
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
        .child(
            row().grow(1.).justify_end().child(
                theme::button(th, "swarm-batch-start", th.tr("Start a batch"), Tone::Primary)
                    .on_press(move |s: &mut State| s.start_batch(Some(target.clone()))),
            ),
        )
}

pub(crate) fn beside(s: &State, captain: &Captain, window: f32) -> f32 {
    let owner = ftll_protocol::swarm::Owner::Named {
        captain: captain.id.clone(),
    };
    if s.batch_shown(&captain.project, &owner).is_some() {
        BATCH_WIDTH
    } else if s.hub.captains.tab == Tab::Chat {
        crate::hub::split_width(s, window)
    } else {
        0.
    }
}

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
        .children(shown.map(|batch| {
            motion::screen(super::swarm::overview(s, th, captain, batch))
                .w(BATCH_WIDTH)
                .h_full()
                .border_sides(glass::RIGHT, th.line)
        }))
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
        .children((tab == Tab::Chat && shown.is_none()).then(|| {
            let width = beside(s, captain, window.0);
            motion::screen(overview(s, th, captain))
                .w(width)
                .h_full()
                .border_sides(glass::LEFT, palette(th).border)
                .child(crate::hub::split_grip(th, width, window.0, true))
        }))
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
    let colors = palette(th);
    let head = row()
        .key("hub-head")
        .w_full()
        .h(52.)
        .center_y()
        .px(20.)
        .border_sides(glass::BOTTOM, colors.border)
        .child(text::line(th, th.tr("Overview"), brand::geist(15., 520., 23.)).color(colors.foreground));
    let mut sections = Vec::new();
    let waiting = s.store.queue.iter().flat_map(|q| &q.entries).filter(|entry| {
        entry.thread.as_ref().is_some_and(|thread| {
            captain.is_captain(thread) || captain.crew.iter().any(|w| &w.thread == thread)
        })
    });
    for (index, entry) in waiting.take(LISTED).enumerate() {
        if index == 0 {
            sections.push(text::line(th, th.tr("Outbox"), brand::SECTION).color(colors.foreground));
        }
        let key = entry.key.clone();
        sections.push(
            row()
                .key(format!("named-question-{key}"))
                .w_full()
                .center_y()
                .gap(14.)
                .py(18.)
                .border_sides(glass::BOTTOM, colors.border)
                .child(
                    col()
                        .grow(1.)
                        .shrink()
                        .min_w(0.)
                        .gap(3.)
                        .child(
                            text::para(th, &entry.title, brand::geist(15., 510., 23.))
                                .color(colors.foreground),
                        )
                        .child(
                            text::clipped(th, entry.detail.replace('`', ""), brand::geist(14., 400., 21.))
                                .color(colors.muted_foreground),
                        ),
                )
                .child(
                    theme::button(
                        th,
                        &format!("named-inbox-{key}"),
                        th.tr("Open Inbox"),
                        Tone::Secondary,
                    )
                    .on_press(move |s: &mut State| s.open_entry(key.clone())),
                ),
        );
    }
    let summary = col()
        .w_full()
        .gap(4.)
        .children(goal.map(|goal| {
            text::para(th, goal, brand::geist(15., 400., 23.))
                .key("hub-goal")
                .color(colors.foreground)
        }))
        .child(
            text::para(th, standing.join(" · "), font::UI)
                .key("hub-state")
                .color(colors.muted_foreground),
        );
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
    sections.push(summary);
    sections.push(
        text::line(th, th.tr("Agents"), brand::SECTION)
            .key("named-agents")
            .color(colors.foreground),
    );
    sections.push(
        col().w_full().children(
            captain
                .crew
                .iter()
                .take(LISTED)
                .map(|w| crate::hub::workspace::agent_row(s, th, w, "named-agent")),
        ),
    );
    if captain.crew.is_empty() {
        sections.push(quiet(th, th.tr("None yet. It launches them as it works.")));
    } else if captain.crew.len() > LISTED {
        sections.push(quiet(
            th,
            localized!(th, "{} more", "{} más", captain.crew.len() - LISTED),
        ));
    }
    // Wakes: what waits to wake it, then the latest.
    sections.push(
        text::line(
            th,
            localized!(th, "Recent activity", "Actividad reciente"),
            brand::SECTION,
        )
        .key("named-wakes")
        .color(colors.foreground),
    );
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
    // The title bar starts a new batch. Existing batches open from their cards.
    sections.extend(crate::captains::swarm::section(
        s,
        th,
        &captain.project,
        &ftll_protocol::swarm::Owner::Named {
            captain: captain.id.clone(),
        },
    ));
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
                .padding(24.)
                .gap(18.)
                .scroll(ScrollSpec { stick_bottom: false })
                .children(sections),
        )
        .child(actions)
}
