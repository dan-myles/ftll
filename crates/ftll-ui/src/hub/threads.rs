//! A swarm's Threads tab (H11): every thread of its project but its orchestrator's, in five groups,
//! most urgent first: waiting on you, working, idle, with a reminder set, and settled. A thread is
//! in exactly one, settled first: a settled thread waiting on you is settled until new activity
//! wakes it. Archived threads are left out. Pressing a row opens the thread.
//!
//! The groups are read from the shell's threads and placements the app already holds, so the tab
//! asks the commander for nothing.

use ftll_protocol::sidebar::Shelf;
use ftll_protocol::{ProjectId, Thread, ThreadStatus};
use rune::{El, ScrollSpec, col, row};

use super::overview::{ago, quiet};
use crate::app::State;
use crate::theme::{Status, Theme, icon, motion, parts, size, space, text};

/// Rows a group lists before the rest are counted.
const LISTED: usize = 40;

/// What the tab holds between frames.
#[derive(Debug, Default)]
pub struct ThreadsUi {
    pub shown: bool,
    /// Groups opened past their first rows, and Settled once opened.
    pub open: std::collections::HashSet<Group>,
}

/// The five groups, in the order the tab draws them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    Waiting,
    Working,
    Idle,
    Reminder,
    Settled,
}

impl Group {
    pub const ALL: [Group; 5] = [
        Group::Waiting,
        Group::Working,
        Group::Idle,
        Group::Reminder,
        Group::Settled,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Group::Waiting => "Waiting on you",
            Group::Working => "Working",
            Group::Idle => "Idle",
            Group::Reminder => "Reminder set",
            Group::Settled => "Settled",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Group::Waiting => "waiting",
            Group::Working => "working",
            Group::Idle => "idle",
            Group::Reminder => "reminder",
            Group::Settled => "settled",
        }
    }

    fn glyph(self) -> &'static rune::Icon {
        match self {
            Group::Waiting => &icon::INBOX,
            Group::Working => &icon::BOT,
            Group::Idle => &icon::MESSAGES_SQUARE,
            Group::Reminder => &icon::CLOCK,
            Group::Settled => &icon::CHECK,
        }
    }

    /// Settled starts folded: it is what is done.
    fn folded(self) -> bool {
        self == Group::Settled
    }

    /// The group `thread` is in, or `None` when it is archived.
    pub fn of(thread: &Thread) -> Option<Group> {
        Some(match (thread.sidebar.shelf, thread.status) {
            (Shelf::Archived, _) => return None,
            (Shelf::Settled, _) => Group::Settled,
            (_, ThreadStatus::NeedsApproval | ThreadStatus::NeedsInput) => Group::Waiting,
            (_, ThreadStatus::Running) => Group::Working,
            (Shelf::Snoozed { .. }, _) => Group::Reminder,
            _ => Group::Idle,
        })
    }
}

impl State {
    /// Whether the open swarm page shows its Threads tab instead of the chat.
    pub(crate) fn threads_hide_chat(&self) -> bool {
        self.hub.threads.shown && self.hub.open.is_some() && self.hub.captains.open.is_none()
    }

    /// Shows the open swarm's Threads tab, or leaves it.
    pub fn show_threads(&mut self, on: bool) {
        self.hub.threads.shown = on;
        if on {
            // Batches (H10): the tab replaces a batch's view as the other tabs do.
            self.close_batch();
            self.hub.memory.open = false;
            self.hub.board.shown = false;
            self.close_artifacts();
        }
    }

    /// `project`'s threads in their groups, newest activity first in each; its orchestrator's
    /// threads are left out.
    pub fn swarm_threads(&self, project: &ProjectId) -> [Vec<&Thread>; 5] {
        let hub = self.hub_of(project);
        let mut groups: [Vec<&Thread>; 5] = Default::default();
        for thread in self.store.shell.threads.iter().filter(|t| &t.project == project) {
            if hub.is_some_and(|hub| hub.is_pm(&thread.id)) {
                continue;
            }
            if let Some(group) = Group::of(thread) {
                groups[group as usize].push(thread);
            }
        }
        for group in &mut groups {
            group.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| a.id.cmp(&b.id)));
        }
        groups
    }
}

/// The row's mark: only what asks to be seen. Idle and reminder rows carry none, unless they
/// failed; the group heading says the rest.
fn mark(group: Group, thread: &Thread) -> Option<Status> {
    match group {
        Group::Waiting => Some(Status::Waiting),
        Group::Working => Some(Status::Running),
        Group::Settled => Some(Status::Done),
        Group::Idle | Group::Reminder => (thread.status == ThreadStatus::Failed).then_some(Status::Failed),
    }
}

/// What a row says under its title: who started it, where it runs and, with a reminder, when.
fn meta(s: &State, project: &ProjectId, thread: &Thread, group: Group) -> String {
    let mut parts = Vec::new();
    let launched = s
        .hub_of(project)
        .is_some_and(|hub| hub.workers.iter().any(|w| w.thread == thread.id));
    parts.push(if launched { "agent" } else { "yours" }.to_owned());
    if group == Group::Waiting {
        parts.push(
            if thread.status == ThreadStatus::NeedsApproval {
                "wants approval"
            } else {
                "has a question"
            }
            .to_owned(),
        );
    }
    if let (Group::Reminder, Shelf::Snoozed { until }) = (group, thread.sidebar.shelf) {
        parts.push(match until {
            Some(at) if at > s.sidebar.now() => format!("back in {}", ago(at, s.sidebar.now())),
            Some(_) => "back soon".to_owned(),
            None => "until woken".to_owned(),
        });
    }
    if let Some(machine) = &thread.machine {
        parts.push(machine.to_string());
    }
    parts.join(" · ")
}

/// The Threads tab of `project`'s swarm.
pub fn view(s: &State, th: &Theme, project: &ProjectId) -> El {
    let groups = s.swarm_threads(project);
    let now = s.sidebar.now();
    let mut rows: Vec<El> = Vec::new();
    for group in Group::ALL {
        let threads = &groups[group as usize];
        if threads.is_empty() {
            continue;
        }
        let open = s.hub.threads.open.contains(&group);
        let heading = parts::pane_heading(
            th,
            &format!("hub-threads-{}", group.key()),
            group.glyph(),
            group.name(),
            Some(threads.len()),
        );
        if group.folded() {
            // A folded group says so: a chevron after its count, as the sidebar's Settled has.
            let heading = heading.child(rune::el().grow(1.0)).child(
                rune::el()
                    .size(icon::SIZE, icon::SIZE)
                    .mr(space::X2)
                    .center()
                    .child(crate::sidebar::projects::chevron(th, open)),
            );
            rows.push(
                motion::hover(
                    heading
                        .role("button")
                        .label(format!(
                            "{}, {} threads, {}",
                            group.name(),
                            threads.len(),
                            if open { "hide them" } else { "show them" }
                        ))
                        .focusable(true)
                        .hit()
                        .expanded(open),
                    th.hover,
                )
                .on_press(move |s: &mut State| toggle(s, group)),
            );
            if !open {
                continue;
            }
        } else {
            rows.push(heading);
        }
        let shown = if open || group.folded() {
            threads.len()
        } else {
            LISTED
        };
        for thread in threads.iter().take(shown) {
            let id = thread.id.clone();
            let title = if thread.title.trim().is_empty() {
                "New thread"
            } else {
                thread.title.as_str()
            };
            let words = meta(s, project, thread, group);
            let row = parts::two_line_row(
                th,
                &format!("hub-thread-{}", thread.id),
                title,
                mark(group, thread),
                text::clipped(th, words.clone(), text::FIGURE).color(if group == Group::Waiting {
                    th.ink2
                } else {
                    th.ink3
                }),
                Some(ago(now, thread.updated_at)),
            );
            // A row of a list in the chat column, aligned with its own kind, as the Board's are.
            let row = row.trace_name(ftll_design::audit::render::BOARD_ROW_TRACE);
            rows.push(
                motion::hover(
                    motion::enter(row)
                        .role("button")
                        .label(format!("{title}, {}, {words}", group.name()))
                        .focusable(true)
                        .hit(),
                    th.hover,
                )
                .on_press(move |s: &mut State| s.select(id.clone())),
            );
        }
        if threads.len() > shown {
            let more = threads.len() - shown;
            rows.push(
                motion::hover(
                    row()
                        .key(format!("hub-threads-more-{}", group.key()))
                        .role("button")
                        .label(format!("Show {more} more"))
                        .focusable(true)
                        .hit()
                        .w_full()
                        .min_h(size::ROW)
                        .px(space::X2)
                        .center_y()
                        .child(text::line(th, format!("{more} more"), text::UI).color(th.ink3)),
                    th.hover,
                )
                .on_press(move |s: &mut State| toggle(s, group)),
            );
        }
    }
    if rows.is_empty() {
        rows.push(quiet(
            th,
            "No threads yet. The orchestrator's agents and your own threads in this project show here.",
        ));
    }
    col()
        .key("hub-threads")
        .role("region")
        .label("Threads")
        .grow(1.0)
        .shrink()
        .w_full()
        .h(0.0)
        .child(
            col()
                .key("hub-threads-list")
                .w_full()
                .grow(1.0)
                .shrink()
                .h(0.0)
                .px(space::X4)
                .pb(space::X5)
                .scroll(ScrollSpec { stick_bottom: false })
                .child(col().w_full().max_w(720.0).children(rows)),
        )
}

fn toggle(s: &mut State, group: Group) {
    let open = &mut s.hub.threads.open;
    if !open.remove(&group) {
        open.insert(group);
    }
}
