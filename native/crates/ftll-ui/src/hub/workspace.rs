//! The full project overview, a question from this swarm, or the recent activity list.
//! The orchestrator conversation keeps the same thread when switching views.

use super::activity;
use crate::theme::font;
use crate::{
    app::State,
    i18n::Translate,
    sidebar::threads::clock,
    theme::{
        self, Status, Theme, glass, motion,
        parts::{self, Tone},
        text,
    },
};
use ftll_design::theme::brand::{self, palette};
use ftll_protocol::{
    ThreadStatus,
    hub::{Hub, Worker},
    queue::{Entry, Kind},
    swarm::Owner,
};
use rune::{El, ScrollSpec, col, el, row};

const META: rune::TextStyle = font::UI;
const LABEL: rune::TextStyle = brand::geist(14., 400., 21.);
const NAME: rune::TextStyle = brand::geist(15., 500., 23.);

#[derive(Debug, Default)]
pub(super) enum Page {
    #[default]
    Chat,
    Overview,
    Activity {
        tools_only: bool,
    },
    Question {
        entry: Box<Entry>,
        selected: Option<usize>,
    },
}

impl State {
    pub(crate) fn show_project_overview(&mut self) {
        self.close_batch();
        self.close_artifacts();
        self.show_board(false);
        self.show_threads(false);
        self.open_chat();
        self.hub.workspace = Page::Overview;
    }

    pub(crate) fn viewing_project_overview(&self) -> bool {
        self.hub.open.as_ref().is_some_and(|project| {
            self.hub.captains.open.is_none()
                && !self.hub.threads.shown
                && !self.hub.board.shown
                && !self.hub.memory.open
                && !self.hub.artifacts.shown
                && self.batch_shown(project, &Owner::Project).is_none()
                && !matches!(self.hub.workspace, Page::Chat)
        })
    }

    pub(super) fn inspect_question(&mut self, key: &str) {
        let Some(entry) = crate::queue::entry(self, key) else {
            return;
        };
        if entry.kind != Kind::Notice
            || entry.options.is_empty()
            || entry.in_thread
            || entry.secret_name.is_some()
        {
            self.open_entry(key.to_owned());
            return;
        }
        let selected = entry
            .recommended
            .map(|n| n as usize)
            .filter(|i| *i < entry.options.len());
        self.hub.workspace = Page::Question {
            entry: Box::new(entry.clone()),
            selected,
        };
    }

    fn submit_swarm_answer(&mut self) {
        let Page::Question {
            entry,
            selected: Some(i),
        } = &self.hub.workspace
        else {
            return;
        };
        if crate::queue::entry(self, &entry.key) != Some(&**entry) || entry.project != self.hub.open {
            return;
        }
        let key = entry.key.clone();
        self.answer_option(&key, *i);
    }
}

fn heading(s: &State, th: &Theme, hub: &Hub) -> El {
    let p = palette(th);
    let repo = super::project_name(s, &hub.project);
    let goal = hub
        .settings
        .goal
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .unwrap_or(&repo);
    let mut facts = vec![
        repo.clone(),
        match hub.workers.len() {
            1 => localized!(th, "1 agent", "1 agente"),
            n => localized!(th, "{n} agents", "{n} agentes"),
        },
    ];
    if hub.session_started_at > 0 {
        let at = clock(hub.session_started_at);
        facts.push(localized!(th, "Started {at}", "Inicio a las {at}"));
    }
    let project = hub.project.clone();
    let target = project.clone();
    let paused = hub.paused;
    let revision = hub.pause_revision;
    let (key, label) = if paused {
        ("workspace-resume", th.tr("Resume"))
    } else {
        ("workspace-pause", th.tr("Pause"))
    };
    if paused {
        facts.push(th.tr("Paused").to_owned());
    }
    row()
        .key("workspace-heading")
        .w_full()
        .gap(10.)
        .center_y()
        .flex_wrap()
        .child(
            col()
                .grow(1.)
                .shrink()
                .min_w(0.)
                .gap(4.)
                .child(text::para(th, goal, brand::geist(29., 480., 43.)).color(p.foreground))
                .child(motion::words(
                    th,
                    text::para(th, facts.join(" · "), LABEL)
                        .key(format!("workspace-facts-{paused}"))
                        .color(p.muted_foreground),
                )),
        )
        .child(
            motion::words(th, theme::button(th, key, label, Tone::Secondary))
                .on_press(move |s: &mut State| s.pause_swarm(target.clone(), !paused, revision)),
        )
        .child(
            theme::button(th, "swarm-batch-start", th.tr("Start a batch"), Tone::Primary)
                .on_press(move |s: &mut State| s.start_batch(Some((project.clone(), Owner::Project)))),
        )
}

fn notice(th: &Theme, entry: &Entry, answering: bool) -> El {
    let p = palette(th);
    let key = entry.key.clone();
    let inbox = key.clone();
    let summary = entry
        .decision_card
        .as_ref()
        .map_or(entry.detail.as_str(), |card| card.context.as_str())
        .replace('`', "");
    let mut buttons = row()
        .key("workspace-actions")
        .center_y()
        .gap(10.)
        .flex_wrap()
        .frame_motion(rune::Anim::INSTANT);
    if !answering && !entry.options.is_empty() && entry.kind == Kind::Notice {
        buttons = buttons.child(
            motion::screen(theme::button(
                th,
                "workspace-answer",
                th.tr("Answer"),
                Tone::Secondary,
            ))
            .on_press(move |s: &mut State| s.inspect_question(&key)),
        );
    }
    buttons = buttons.child(
        theme::button(th, "workspace-inbox", th.tr("Open Inbox"), Tone::Secondary)
            .frame_motion(rune::Anim::INSTANT)
            .on_press(move |s: &mut State| s.open_entry(inbox.clone())),
    );
    row()
        .key("workspace-outbox")
        .w_full()
        .center_y()
        .gap(14.)
        .flex_wrap()
        .py(18.)
        .border_sides([1., 0., 1., 0.], p.border)
        .child(
            col()
                .grow(1.)
                .shrink()
                .min_w(0.)
                .gap(3.)
                .child(text::para(th, &entry.title, brand::geist(15., 510., 23.)).color(p.foreground))
                .children(
                    (!summary.is_empty()).then(|| text::para(th, summary, LABEL).color(p.muted_foreground)),
                ),
        )
        .child(buttons)
}

fn question(s: &State, th: &Theme, entry: &Entry, selected: Option<usize>) -> El {
    let p = palette(th);
    let mut body = col().key("workspace-question").w_full().gap(5.);
    if let Some(card) = entry.decision_card.as_deref() {
        body = body.child(text::para(th, &card.why_human, LABEL).color(p.foreground).pb(12.));
    }
    for (i, label) in entry.options.iter().enumerate() {
        let checked = selected == Some(i);
        let mut words = col()
            .gap(3.)
            .grow(1.)
            .min_w(0.)
            .shrink()
            .child(text::para(th, label, NAME).color(p.foreground));
        if let Some(option) = entry.decision_card.as_ref().and_then(|d| d.options.get(i)) {
            words = words.child(text::para(th, &option.consequence, META).color(p.muted_foreground));
        }
        let key = entry.key.clone();
        let option = row()
            .key(format!("workspace-choice-{i}"))
            .role("radio")
            .label(label.clone())
            .checked(checked)
            .focusable(true)
            .hit()
            .w_full()
            .center_y()
            .gap(12.)
            .py(14.)
            .px(15.)
            .radius(brand::RADIUS_CARD)
            .fill(if checked { p.card } else { p.background })
            .border(1., if checked { p.muted_foreground } else { p.border })
            .child(
                el().size(16., 16.)
                    .radius(crate::theme::radius::pill(16.))
                    .border(1., p.muted_foreground)
                    .center()
                    .children(checked.then(|| {
                        motion::screen(el().key("workspace-selected"))
                            .size(8., 8.)
                            .radius(crate::theme::radius::pill(8.))
                            .fill(p.foreground)
                    })),
            )
            .child(words);
        body = body.child(motion::hover(option.press_fill(th.select), p.accent).on_press(
            move |s: &mut State| {
                if let Page::Question { entry, selected } = &mut s.hub.workspace
                    && entry.key == key
                {
                    *selected = Some(i);
                }
            },
        ));
    }
    if let Some((key, message)) = &s.queue.error
        && key == &entry.key
    {
        body = body.child(text::para(th, message, LABEL).color(p.destructive));
    }
    let waiting = s.queue.sent.iter().any(|(key, _)| key == &entry.key);
    body.child(
        row()
            .w_full()
            .gap(9.)
            .center_y()
            .justify_end()
            .pt(18.)
            .border_sides(glass::TOP, p.border)
            .child(
                theme::button(th, "workspace-later", th.tr("Later"), Tone::Quiet)
                    .on_press(State::show_project_overview),
            )
            .child(
                theme::button(th, "workspace-send", th.tr("Send answer"), Tone::Primary)
                    .disabled(waiting || selected.is_none())
                    .on_press(State::submit_swarm_answer),
            ),
    )
}

pub(super) fn agent(s: &State, th: &Theme, worker: &Worker) -> El {
    agent_row(s, th, worker, "hub-agent")
}

pub(crate) fn agent_row(s: &State, th: &Theme, worker: &Worker, prefix: &str) -> El {
    let p = palette(th);
    let mut detail = Vec::new();
    let thread = worker.thread.clone();
    let record = s.store.shell.thread(&thread);
    if let Some(t) = record {
        detail.push(
            t.model
                .as_deref()
                .and_then(|m| m.rsplit('/').next())
                .unwrap_or(&t.backend)
                .to_owned(),
        );
    }
    if let Some(host) = &worker.machine {
        detail.push(host.to_string());
    }
    if let Some(t) = record.filter(|t| t.created_at > 0) {
        let at = clock(t.created_at);
        detail.push(localized!(th, "Started {at}", "Inicio a las {at}"));
    }
    let (mark, word) = match worker.status {
        ThreadStatus::Running => (Status::Running, "Running"),
        ThreadStatus::NeedsInput | ThreadStatus::NeedsApproval => (Status::Waiting, "Answer"),
        ThreadStatus::Idle
            if s.store
                .threads
                .get(&thread)
                .and_then(|v| v.runs.last())
                .is_some_and(|run| run.status == ftll_protocol::RunStatus::Completed) =>
        {
            (Status::Done, "Finished")
        }
        ThreadStatus::Idle => (Status::Idle, "Idle"),
        ThreadStatus::Failed => (Status::Failed, "Failed"),
        ThreadStatus::Interrupted => (Status::Idle, "Stopped"),
    };
    let line = row()
        .key(format!("{prefix}-{thread}"))
        .w_full()
        .min_h(theme::size::SWARM_AGENT)
        .gap(13.)
        .center_y()
        .role("button")
        .hit()
        .focusable(true)
        .label(format!("{}, {}", worker.title, th.tr(word)))
        .border_sides(glass::TOP, p.border)
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .shrink()
                .gap(3.)
                .child(text::clipped(th, &worker.title, NAME).color(p.foreground))
                .child(text::clipped(th, detail.join(" · "), META).color(p.muted_foreground)),
        )
        .child(motion::words(
            th,
            row()
                .key(format!("agent-state-{word}"))
                .child(parts::state(th, mark, th.tr(word))),
        ));
    motion::hover(motion::enter(line.press_fill(th.select)), p.accent)
        .on_press(move |s: &mut State| s.select(thread.clone()))
}

pub(super) fn view(s: &State, th: &Theme, hub: &Hub) -> El {
    let p = palette(th);
    let mut page = col()
        .key(if matches!(s.hub.workspace, Page::Activity { .. }) {
            "workspace-activity"
        } else {
            "workspace-body"
        })
        .w_full()
        .max_w(1004.)
        .px(32.)
        .pt(30.)
        .pb(40.)
        .gap(21.);
    if let Page::Activity { tools_only } = s.hub.workspace {
        let filter = if tools_only {
            localized!(th, "Clear filter", "Quitar filtro")
        } else {
            th.tr("Filter").to_owned()
        };
        page = page
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(12.)
                    .child(
                        col()
                            .grow(1.)
                            .shrink()
                            .min_w(0.)
                            .gap(4.)
                            .child(
                                text::line(th, th.tr("All activity"), brand::PAGE_TITLE).color(p.foreground),
                            )
                            .child(
                                text::para(
                                    th,
                                    if tools_only {
                                        localized!(
                                            th,
                                            "Tools in loaded threads",
                                            "Herramientas de hilos cargados"
                                        )
                                    } else {
                                        localized!(
                                            th,
                                            "Including background turns",
                                            "Incluye turnos en segundo plano"
                                        )
                                    },
                                    brand::BODY,
                                )
                                .color(p.muted_foreground),
                            ),
                    )
                    .child(
                        theme::button(th, "workspace-filter", &filter, Tone::Secondary)
                            .help(if tools_only {
                                th.tr("All activity").to_owned()
                            } else {
                                localized!(
                                    th,
                                    "Show only tools, commands and file changes",
                                    "Mostrar solo herramientas, comandos y cambios de archivo"
                                )
                            })
                            .on_press(move |s: &mut State| {
                                s.hub.workspace = Page::Activity {
                                    tools_only: !tools_only,
                                }
                            }),
                    )
                    .child(
                        theme::button(th, "workspace-back", th.tr("Overview"), Tone::Secondary)
                            .on_press(State::show_project_overview),
                    ),
            )
            .children((!tools_only).then(|| motion::unfold_late(activity::chart(s, th, hub, true))))
            .child(activity::events(s, th, hub, true));
    } else {
        page = page.child(heading(s, th, hub));
        if let Some(alert) = &hub.alert {
            let project = hub.project.clone();
            page = page.child(
                row()
                    .w_full()
                    .center_y()
                    .gap(12.)
                    .child(
                        text::para(th, &alert.message, LABEL)
                            .color(p.foreground)
                            .grow(1.)
                            .shrink()
                            .min_w(0.),
                    )
                    .children(alert.kind.stops().then(|| {
                        theme::button(th, "workspace-reset", th.tr("Reset"), Tone::Secondary)
                            .on_press(move |s: &mut State| s.reset_swarm(project.clone()))
                    })),
            );
        }
        let ask = s.store.queue.as_ref().and_then(|q| {
            q.entries
                .iter()
                .find(|e| e.swarm && e.project.as_ref() == Some(&hub.project))
        });
        let current = match &s.hub.workspace {
            Page::Question { entry, selected } if ask == Some(entry.as_ref()) => Some(*selected),
            _ => None,
        };
        if let Some(entry) = ask {
            page = page.child(motion::unfold_late(notice(th, entry, current.is_some())));
            if let Some(selected) = current {
                page = page.child(motion::page(th, question(s, th, entry, selected)));
            }
        }
        if current.is_none() {
            if !hub.workers.is_empty() {
                page = page
                    .child(motion::screen(activity::chart(s, th, hub, false)))
                    .child(
                        motion::screen(col().key("workspace-agents"))
                            .w_full()
                            .gap(13.)
                            .child(text::line(th, th.tr("Agents"), brand::SECTION).color(p.foreground))
                            .child(
                                col()
                                    .w_full()
                                    .children(hub.workers.iter().take(8).map(|w| agent(s, th, w))),
                            ),
                    );
            }
            page = page.child(motion::screen(activity::events(s, th, hub, false)));
            for batch in s.batches_of(&hub.project, &Owner::Project).take(4) {
                page = page.child(crate::captains::swarm::card(th, batch, s.sidebar.now()));
            }
        }
    }
    col()
        .key("workspace-overview")
        .w_full()
        .grow(1.)
        .shrink()
        .h(0.)
        .fill(p.background)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(row().w_full().justify_center().child(motion::page(th, page)))
}
