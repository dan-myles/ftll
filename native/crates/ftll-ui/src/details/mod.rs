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
    Command, ForkOrigin, RequestId, RunStatus, ThreadId, TodoStatus, TokenUsage, TurnItemBody,
};
use rune::{El, col, row};

use crate::app::State;
use crate::theme::{Status, Theme, icon, parts, size, space, text};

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

fn k(n: u64) -> String {
    if n >= 1000 {
        format!("{:.1}k", n as f64 / 1000.0)
    } else {
        n.to_string()
    }
}

fn fact(th: &Theme, words: impl Into<String>) -> El {
    text::clipped(th, words.into(), text::UI).color(th.ink)
}

fn tail(th: &Theme, words: impl Into<String>) -> Option<El> {
    Some(text::line(th, words.into(), text::FIGURE).color(th.ink3))
}

/// The Details tab's body.
pub fn body(s: &State, th: &Theme) -> El {
    let Some(view) = s.thread() else {
        return col().key("details");
    };
    let t = &view.thread;
    let mut sections = Vec::new();

    // Where it runs.
    let fleet = s.store.fleet.as_ref();
    let machine = fleet.and_then(|f| {
        f.machines
            .iter()
            .find(|m| Some(&m.machine.id) == t.machine.as_ref())
    });
    let machine_name = machine.map_or_else(
        || th.tr("This machine").to_owned(),
        |m| m.machine.display_name().to_owned(),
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
    sections.push(parts::panel_section(
        th,
        "details-runs-on",
        th.tr("Runs on"),
        true,
        vec![
            parts::panel_row(th, &icon::SERVER, fact(th, machine_name), tail(th, server)),
            parts::panel_row(th, &icon::BOT, fact(th, model), None),
        ],
    ));

    // Its work.
    let git = s.store.git.get(&t.id);
    let branch = git
        .and_then(|g| g.branch.clone())
        .or_else(|| t.pr.as_ref().map(|pr| pr.head.clone()).filter(|h| !h.is_empty()));
    let mut work = vec![parts::panel_row(
        th,
        &icon::GIT_BRANCH,
        fact(th, branch.unwrap_or_else(|| th.tr("No branch").into())),
        git.filter(|g| g.ahead + g.behind > 0)
            .and_then(|g| tail(th, format!("↑{} ↓{}", g.ahead, g.behind))),
    )];
    if let Some(pr) = &t.pr {
        let state = th.tr(match pr.state {
            ftll_protocol::git::PrState::Open => "open",
            ftll_protocol::git::PrState::Closed => "closed",
            ftll_protocol::git::PrState::Merged => "merged",
            ftll_protocol::git::PrState::Draft => "draft",
        });
        work.push(parts::panel_row(
            th,
            &icon::GIT_PULL_REQUEST,
            fact(th, format!("#{} {}", pr.number, pr.title)),
            tail(th, state),
        ));
    }
    sections.push(parts::panel_section(
        th,
        "details-work",
        th.tr("Work"),
        false,
        work,
    ));

    // What it cost, and how full the agent's context is.
    let usages: Vec<&TokenUsage> = view
        .items
        .iter()
        .filter_map(|i| match &i.body {
            TurnItemBody::Usage { usage } => Some(usage),
            _ => None,
        })
        .collect();
    // The context, as the composer folds it (zero after a fresh session), against the model's
    // window when it is known.
    let fresh = view.session_from.is_some();
    let context = view.usage.filter(|u| u.context_tokens > 0);
    let (input, output, cost) = usages.iter().fold((0, 0, 0.0), |(i, o, c), u| {
        (i + u.input + u.cache_read, o + u.output + u.reasoning, c + u.cost)
    });
    let mut total = localized!(
        th,
        "{} in · {} out",
        "{} de entrada · {} de salida",
        k(input),
        k(output)
    );
    if cost > 0.0 {
        total.push_str(&format!(" · ${cost:.2}"));
    }
    let turns = view.runs.len();
    sections.push(parts::panel_section(
        th,
        "details-usage",
        th.tr("Usage"),
        false,
        vec![
            parts::panel_row(
                th,
                &icon::MESSAGES_SQUARE,
                fact(
                    th,
                    match context {
                        Some(ftll_protocol::composer::Usage {
                            context_tokens,
                            context_window: Some(window),
                        }) if window > 0 => localized!(
                            th,
                            "{} of {} tokens in context ({}%)",
                            "{} de {} tokens en contexto ({}%)",
                            k(context_tokens),
                            k(window),
                            context_tokens * 100 / window
                        ),
                        Some(usage) => localized!(
                            th,
                            "{} tokens in context",
                            "{} tokens en contexto",
                            k(usage.context_tokens)
                        ),
                        None => th.tr("Nothing in context yet").to_owned(),
                    },
                ),
                fresh
                    .then(|| tail(th, th.tr("since the session was cleared")))
                    .flatten(),
            ),
            parts::panel_row(
                th,
                &icon::CLOCK,
                fact(th, total),
                tail(
                    th,
                    format!("{turns} {}", if turns == 1 { "turn" } else { "turns" }),
                ),
            ),
        ],
    ));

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
                    .child(parts::mark(th, status))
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
        tasks,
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
        related,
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
        .w_full()
        .grow(1.0)
        .scroll(Default::default())
        .children(sections)
}

/// The transcript's first line in a fork: where it came from, as a link.
pub fn fork_link(s: &State, th: &Theme) -> Option<El> {
    let origin = *s.thread()?.thread.forked_from.clone()?;
    if origin.side_chat {
        // Its parent link is always in the bar, even away from the start.
        return None;
    }
    let label = localized!(th, "Forked from {}", "Bifurcación de {}", origin.title);
    Some(
        row()
            .key("fork-origin")
            .w_full()
            .max_w(size::MEASURE)
            .pb(space::X4)
            .gap(space::X2)
            .center_y()
            .child(icon::icon(&icon::GIT_FORK, th.ink3))
            .child(text::line(th, th.tr("Forked from"), text::UI).color(th.ink3))
            .child(
                crate::theme::motion::hover(
                    row()
                        .key("fork-origin-link")
                        .role("link")
                        .label(label)
                        .focusable(true)
                        .hit()
                        .px(space::X1)
                        .radius(crate::theme::radius::CHIP),
                    th.hover,
                )
                .child(text::clipped(th, origin.title.clone(), text::UI_STRONG).color(th.ink))
                .on_press(move |s: &mut State| s.open_fork_origin(&origin)),
            ),
    )
}
