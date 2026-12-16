//! The thread's details, a tab of the right panel, and the thread actions it shares with the
//! transcript and the keys: a fresh session in the same thread (the composer's `/clear`), and a
//! fork's link back to where it came from.
//!
//! - [`body`]: the Details tab. Machine and agent server, model, branch and pull request, usage
//!   and context, the agent's tasks, and related threads (where it was forked from, its forks, its
//!   subagents). Everything comes from state the app already holds; nothing here asks the machine.
//! - [`keys`]: the actions, in the one registry.

use crate::i18n::Translate;
pub mod keys;
pub mod scenes;
#[cfg(test)]
mod tests;

use ftll_client::Update;
use ftll_protocol::{
    Command, ForkOrigin, RequestId, RunStatus, ThreadId, ThreadStatus, TodoStatus, TurnItemBody,
};
use rune::{El, col, row};

use crate::app::State;
use crate::hub::overview::tokens;
use crate::theme::{Status, Theme, glass, icon, motion, parts, size, space, text};

/// Requests this window made whose answers it waits on.
#[derive(Debug, Default)]
pub struct Details {
    /// A fresh session asked for, until its answer.
    pub starting: Option<(RequestId, ThreadId)>,
}

impl State {
    // Project bootstrap (N1). The agent's link identifies its project. The user can
    // change the goal or cancel before the first request, which can start paid work.
    fn can_bootstrap(&self) -> bool {
        self.store.fleet.is_some()
            && self
                .current_thread()
                .is_some_and(|t| self.hub_of(&t.project).is_none_or(|h| h.settings.goal.is_none()))
    }

    fn draft_bootstrap(&mut self, tx: &mut rune::Tx) {
        let Some(thread) = self.selected.clone() else {
            return;
        };
        if !self.can_bootstrap() {
            return;
        }
        if self.has_unsent_draft() {
            self.notice = Some(
                self.tr("Send or put aside your draft before setting up the swarm.")
                    .into(),
            );
            return;
        }
        self.composer.set_draft(format!(
            "Set up this project's swarm. Use our conversation to write a goal and a short list of unfinished Board tasks. If the goal is unclear, ask me first. Call ftll_project_hub with action bootstrap_project, goal, tasks and dedupe \"setup-{thread}\". Leave out project so the tool uses this thread's project."
        ));
        tx.focus("composer-input", false);
    }

    /// A fresh agent session in the open thread, as the composer's `/clear` starts: the turns so
    /// far stay.
    pub fn new_session(&mut self) {
        let Some(thread) = self.selected.clone() else {
            return;
        };
        if self.details.starting.as_ref().is_some_and(|(_, t)| *t == thread) {
            return;
        }
        if let Some(request) = self.send(Command::ThreadClear {
            thread: thread.clone(),
        }) {
            self.details.starting = Some((request, thread));
        }
    }

    /// Opens the thread this one was forked from, at the response it was forked at.
    pub fn open_fork_origin(&mut self, origin: &ForkOrigin) {
        if self.store.shell.thread(&origin.thread).is_none() {
            self.notice = Some(localized!(
                self,
                "\"{}\" is gone.",
                "«{}» ya no está disponible.",
                origin.title
            ));
            return;
        }
        self.search_ui.reveal = origin.item.clone().map(|item| crate::search::Reveal {
            thread: origin.thread.clone(),
            item,
            word: String::new(),
        });
        self.open_thread(origin.thread.clone());
    }

    /// Answers to this window's requests end their waiting.
    pub(crate) fn details_update(&mut self, update: &Update) {
        let request = match update {
            Update::Replied { request, .. } | Update::Failed { request, .. } => request,
            _ => return,
        };
        if self.details.starting.as_ref().is_some_and(|(r, _)| r == request) {
            self.details.starting = None;
        }
    }
}

fn fact(th: &Theme, words: impl Into<String>) -> El {
    text::clipped(th, words.into(), text::UI).color(th.ink)
}

fn tail(th: &Theme, words: impl Into<String>) -> Option<El> {
    Some(text::line(th, words.into(), text::FIGURE).color(th.ink3))
}

fn reading(th: &Theme, key: &str, label: &str, value: impl Into<String>, ink: rune::Color) -> El {
    let value = value.into();
    let reading = rune::memo::digest(&value).0;
    row()
        .key(key.to_owned())
        .w_full()
        .min_h(46.)
        .center_y()
        .gap(space::X3)
        .border_sides(glass::TOP, th.line)
        .child(text::line(th, label, text::ACTIVITY).color(th.ink3))
        .child(rune::el().grow(1.))
        .child(motion::words(
            th,
            text::clipped(th, value, ftll_design::theme::brand::CODE)
                .key(format!("value-{reading}"))
                .shrink()
                .selectable(true)
                .color(ink),
        ))
}

/// The Details tab's body.
pub fn body(s: &State, th: &Theme) -> El {
    let Some(view) = s.thread() else {
        return col().key("details");
    };
    let t = &view.thread;
    let mut sections = Vec::new();

    // Where it runs.
    let machine = t.machine.as_ref().and_then(|id| crate::machines::machine(s, id));
    let machine_name = t.machine.as_ref().map_or_else(
        || th.tr("This machine").to_owned(),
        |id| crate::machines::name_of(s, id),
    );
    let server = match machine.and_then(|m| m.backend.as_ref()) {
        Some(b) if b.healthy => {
            let name = if b.id == "opencode" {
                "OpenCode".to_owned()
            } else {
                b.id.clone()
            };
            match &b.version {
                Some(version) => format!("{name} {version}"),
                None => name,
            }
        }
        Some(b) => localized!(th, "{} not answering", "{} no responde", b.id),
        None => t.backend.clone(),
    };
    let model = t
        .model
        .clone()
        .unwrap_or_else(|| th.tr("The server's default model").into());
    let (state, ink) = match t.status {
        ThreadStatus::Idle => (th.tr("Idle"), th.ink),
        ThreadStatus::Running => (th.tr("Running"), th.live),
        ThreadStatus::NeedsInput => (th.tr("Waiting for you"), th.signal),
        ThreadStatus::NeedsApproval => (th.tr("Needs approval"), th.signal),
        ThreadStatus::Failed => (th.tr("Failed"), th.fail),
        ThreadStatus::Interrupted => (th.tr("Interrupted"), th.ink3),
    };
    let value = |key: &str, label: &str, value: String| reading(th, key, label, value, th.ink);
    let mut summary = col()
        .key("details-runs-on")
        .w_full()
        .child(
            text::para(th, t.title.clone(), ftll_design::theme::brand::PAGE_TITLE)
                .wrap_anywhere()
                .color(th.ink)
                .pb(18.),
        )
        .child(reading(th, "details-status", th.tr("Status"), state, ink));
    if let Some(project) = s.store.shell.projects.iter().find(|p| p.id == t.project) {
        summary = summary.child(value("details-project", th.tr("Project"), project.name.clone()));
    }
    summary = summary
        .child(value("details-machine", th.tr("Machine"), machine_name))
        .child(value("details-agent", th.tr("Agent"), server))
        .child(value("details-model", th.tr("Model"), model));
    let git = s.store.git.get(&t.id);
    let mut branch = git
        .and_then(|g| g.branch.clone())
        .or_else(|| t.pr.as_ref().map(|pr| pr.head.clone()).filter(|h| !h.is_empty()))
        .unwrap_or_else(|| th.tr("No branch").into());
    if let Some(g) = git.filter(|g| g.ahead + g.behind > 0) {
        branch.push_str(&format!("  ↑{} ↓{}", g.ahead, g.behind));
    }
    summary = summary.child(value("details-work", th.tr("Branch"), branch));
    if let Some(g) = git.filter(|g| !g.workspace.is_empty()) {
        let label = if g.worktree {
            th.tr("Worktree")
        } else {
            th.tr("Folder")
        };
        summary = summary.child(value("details-worktree", label, g.workspace.clone()));
    }
    if let Some(pr) = &t.pr {
        let state = th.tr(match pr.state {
            ftll_protocol::git::PrState::Open => "open",
            ftll_protocol::git::PrState::Closed => "closed",
            ftll_protocol::git::PrState::Merged => "merged",
            ftll_protocol::git::PrState::Draft => "draft",
        });
        summary = summary.child(motion::above_controls(
            th,
            value(
                "details-pr",
                th.tr("Pull request"),
                format!("#{} {} · {state}", pr.number, pr.title),
            ),
        ));
    }
    summary = summary.child(value(
        "details-started",
        &localized!(th, "Started", "Inicio"),
        started(s, th, t.created_at),
    ));
    let mut context = match view.usage.filter(|u| u.context_tokens > 0) {
        Some(usage) => crate::composer::usage_label(th, usage.context_tokens, usage.context_window),
        None => th.tr("Nothing in context yet").to_owned(),
    };
    if view.session_from.is_some() {
        context.push_str(" · ");
        context.push_str(th.tr("since the session was cleared"));
    }
    summary = summary.child(value(
        "details-context",
        &localized!(th, "Context", "Contexto"),
        context,
    ));
    let (input, output, cost) = view
        .items
        .iter()
        .filter_map(|i| match &i.body {
            TurnItemBody::Usage { usage } => Some(usage),
            _ => None,
        })
        .fold((0, 0, 0.0), |(i, o, c), u| {
            (i + u.input + u.cache_read, o + u.output + u.reasoning, c + u.cost)
        });
    if cost > 0.0 {
        summary = summary.child(value(
            "details-cost",
            &localized!(th, "Estimated cost", "Coste estimado"),
            format!("${cost:.2}"),
        ));
    }
    let turns = view.runs.len();
    let turns = match turns {
        1 => localized!(th, "1 turn", "1 turno"),
        _ => localized!(th, "{turns} turns", "{turns} turnos"),
    };
    summary = summary.child(value(
        "details-usage",
        th.tr("Usage"),
        localized!(
            th,
            "{} in · {} out · {turns}",
            "{} de entrada · {} de salida · {turns}",
            tokens(input),
            tokens(output)
        ),
    ));
    sections.push(summary);

    // The agent's tasks, as its latest todo list left them.
    let todos = view.items.iter().rev().find_map(|i| match &i.body {
        TurnItemBody::TodoList { todos } => Some(todos),
        _ => None,
    });
    let tasks: Vec<El> = match todos {
        Some(todos) => todos
            .iter()
            .enumerate()
            .map(|(n, todo)| {
                let status = match todo.status {
                    TodoStatus::Completed => Status::Done,
                    TodoStatus::InProgress => Status::Running,
                    TodoStatus::Cancelled => Status::Failed,
                    TodoStatus::Pending => Status::Idle,
                };
                row()
                    .key(format!("details-task-{n}"))
                    .w_full()
                    .min_h(size::ROW)
                    .px(space::X2)
                    .gap(space::X2)
                    .center_y()
                    .child(motion::swap(
                        "task-mark",
                        format_args!("{status:?}"),
                        parts::mark(th, status),
                    ))
                    .child(
                        text::clipped(th, todo.content.clone(), text::UI)
                            .color(if status == Status::Done { th.ink3 } else { th.ink })
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0),
                    )
            })
            .collect(),
        None => vec![parts::panel_row(
            th,
            &icon::LIST_TREE,
            fact(th, th.tr("No tasks yet")).color(th.ink2),
            None,
        )],
    };
    sections.push(parts::panel_section(
        th,
        "details-tasks",
        th.tr("Tasks"),
        false,
        tasks.into_iter().map(motion::unfold_late).collect(),
    ));

    // Threads it came from and made.
    let mut related = Vec::new();
    if let Some(origin) = &t.forked_from {
        let origin_ = (**origin).clone();
        related.push(
            parts::panel_row(
                th,
                &icon::GIT_FORK,
                fact(
                    th,
                    localized!(th, "Forked from {}", "Bifurcación de {}", origin.title),
                ),
                None,
            )
            .key("details-origin")
            .role("link")
            .label(localized!(
                th,
                "Forked from {}",
                "Bifurcación de {}",
                origin.title
            ))
            .hit()
            .on_press(move |s: &mut State| s.open_fork_origin(&origin_)),
        );
    }
    for fork in s
        .store
        .shell
        .threads
        .iter()
        .filter(|f| f.forked_from.as_ref().is_some_and(|o| o.thread == t.id))
    {
        let id = fork.id.clone();
        related.push(
            parts::panel_row(
                th,
                &icon::CORNER_DOWN_RIGHT,
                fact(th, fork.title.clone()),
                tail(th, th.tr("fork")),
            )
            .key(format!("details-fork-{}", fork.id))
            .role("link")
            .label(fork.title.clone())
            .hit()
            .on_press(move |s: &mut State| s.open_thread(id.clone())),
        );
    }
    for item in view.items.iter().filter(|i| i.parent.is_none()) {
        if let TurnItemBody::Subagent {
            agent, description, ..
        } = &item.body
        {
            let done = match item.status {
                ftll_protocol::ItemStatus::Running => "working",
                ftll_protocol::ItemStatus::Completed => "done",
                ftll_protocol::ItemStatus::Failed => "failed",
            };
            related.push(
                parts::panel_row(
                    th,
                    &icon::BOT,
                    fact(th, description.clone()),
                    tail(th, format!("{agent} · {done}")),
                )
                .key(format!("details-subagent-{}", item.id)),
            );
        }
    }
    if related.is_empty() {
        related.push(parts::panel_row(
            th,
            &icon::GIT_FORK,
            fact(th, th.tr("No forks or subagents")).color(th.ink2),
            None,
        ));
    }
    sections.push(parts::panel_section(
        th,
        "details-related",
        th.tr("Related"),
        false,
        related.into_iter().map(motion::unfold_late).collect(),
    ));

    if s.can_bootstrap() {
        sections.push(
            col().key("details-bootstrap").w_full().px(space::X4).py(space::X3).gap(space::X2)
                .child(crate::theme::button(th, "draft-bootstrap", th.tr("Set up project swarm…"), parts::Tone::Secondary)
                    .on_press_tx(State::draft_bootstrap))
                .child(text::para(th, th.tr("Review the request in the composer. Sending it lets the agent start work on the project."), text::UI).color(th.ink3))
        );
    }

    // A fresh session, which the composer's `/clear` also starts.
    let running = view.runs.iter().any(|r| r.status == RunStatus::Running);
    let starting = s.details.starting.as_ref().is_some_and(|(_, id)| *id == t.id);
    let fresh_session = crate::theme::button(
        th,
        "details-new-session",
        if starting {
            th.tr("Starting a new session…")
        } else {
            th.tr("New session")
        },
        crate::theme::parts::Tone::Secondary,
    );
    let fresh_session = if running || starting {
        fresh_session.opacity(0.5)
    } else {
        fresh_session.on_press(|s: &mut State| s.new_session())
    };
    sections.push(
        col()
            .key("details-actions")
            .w_full()
            .px(space::X4)
            .py(space::X3)
            .gap(space::X2)
            .child(fresh_session)
            .child(
                text::para(
                    th,
                    th.tr("Starts the agent over in this thread, as /clear does. The turns so far stay in view."),
                    text::UI,
                )
                .color(th.ink3),
            ),
    );

    col()
        .key("details")
        .padding(space::X6)
        .gap(18.)
        .w_full()
        .grow(1.0)
        .scroll(Default::default())
        .children(sections)
}

/// The transcript's first line in a fork: where it came from, as a link.
pub fn fork_link(s: &State, th: &Theme) -> Option<El> {
    let thread = &s.thread()?.thread;
    let origin = *thread.forked_from.clone()?;
    if origin.side_chat {
        // Its parent link is always in the bar, even away from the start.
        return None;
    }
    let label = localized!(th, "Forked from {}", "Bifurcación de {}", origin.title);
    let action = localized!(th, "Open parent", "Abrir original");
    Some(
        row()
            .key("fork-origin")
            .w_full()
            .max_w(size::MEASURE)
            .min_h(70.)
            .border_sides(glass::TOP, th.line)
            .gap(13.)
            .center_y()
            .mb(space::X6)
            .child(icon::icon(&icon::GIT_FORK, th.ink3))
            .child(
                col()
                    .grow(1.)
                    .shrink()
                    .gap(3.)
                    .child(text::clipped(th, label.clone(), text::TURN_TITLE).color(th.ink))
                    .child(
                        text::clipped(th, started(s, th, thread.created_at), text::TURN_DETAIL)
                            .color(th.ink3),
                    ),
            )
            .child(
                parts::Button::new(action)
                    .tone(parts::Tone::Secondary)
                    .build(th)
                    .key("fork-origin-link")
                    .role("link")
                    .label(label)
                    .on_press(move |s: &mut State| s.open_fork_origin(&origin)),
            ),
    )
}

fn started(s: &State, th: &Theme, at: ftll_protocol::Millis) -> String {
    crate::organize::when::describe(th.language, at, s.sidebar.now(), &jiff::tz::TimeZone::system())
}
