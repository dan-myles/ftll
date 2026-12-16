//! A swarm's Threads tab (H11): every thread of its project but its orchestrator's, in six groups,
//! most urgent first: waiting on you, working, idle, with a reminder set, and settled. A thread is
//! in exactly one, settled first: a settled thread waiting on you is settled until new activity
//! wakes it. Archived threads start folded. Pressing a row opens the thread.
//!
//! The groups are read from the shell's threads and placements the app already holds, so the tab
//! asks the commander for nothing.

use crate::i18n::Translate;
use std::borrow::Cow;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use ftll_protocol::sidebar::Shelf;
use ftll_protocol::{ProjectId, Thread, ThreadStatus};
use rune::{El, GrowthSpec, ScrollSpec, col, row};

use super::overview::{ago, quiet};
use crate::app::State;
use crate::theme::{Status, Theme, glass, icon, motion, parts, size, space, text};
use ftll_design::theme::brand::{self, palette};

/// Rows a group lists before the rest are counted.
const LISTED: usize = 40;

/// What the tab holds between frames.
#[derive(Debug, Default)]
pub struct ThreadsUi {
    pub shown: bool,
    /// Groups opened past their first rows, and Settled once opened.
    pub open: std::collections::HashSet<Group>,
}

/// The groups, in the order the tab draws them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    Waiting,
    Working,
    Idle,
    Reminder,
    Settled,
    Archived,
}

impl Group {
    pub const ALL: [Group; 6] = [
        Group::Waiting,
        Group::Working,
        Group::Idle,
        Group::Reminder,
        Group::Settled,
        Group::Archived,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Group::Waiting => "Waiting on you",
            Group::Working => "Working",
            Group::Idle => "Idle",
            Group::Reminder => "Reminder set",
            Group::Settled => "Settled",
            Group::Archived => "Archived",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Group::Waiting => "waiting",
            Group::Working => "working",
            Group::Idle => "idle",
            Group::Reminder => "reminder",
            Group::Settled => "settled",
            Group::Archived => "archived",
        }
    }

    fn glyph(self) -> &'static rune::Icon {
        match self {
            Group::Waiting => &icon::INBOX,
            Group::Working => &icon::BOT,
            Group::Idle => &icon::MESSAGES_SQUARE,
            Group::Reminder => &icon::CLOCK,
            Group::Settled => &icon::CHECK,
            Group::Archived => &icon::FILES,
        }
    }

    /// Settled starts folded: it is what is done.
    fn folded(self) -> bool {
        matches!(self, Group::Settled | Group::Archived)
    }

    /// The group shown for this thread.
    pub fn of(thread: &Thread) -> Group {
        match (thread.sidebar.shelf, thread.status) {
            (Shelf::Archived, _) => Group::Archived,
            (Shelf::Settled, _) => Group::Settled,
            (_, ThreadStatus::NeedsApproval | ThreadStatus::NeedsInput) => Group::Waiting,
            (_, ThreadStatus::Running) => Group::Working,
            (Shelf::Snoozed { .. }, _) => Group::Reminder,
            _ => Group::Idle,
        }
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

    /// `project`'s threads in their groups, newest activity first in each, as their places in the
    /// shell's threads; its orchestrator's threads are left out.
    pub fn swarm_threads(&self, project: &ProjectId) -> [Vec<usize>; 6] {
        let hub = self.hub_of(project);
        let threads = &self.store.shell.threads;
        let mut groups: [Vec<usize>; 6] = Default::default();
        for (at, thread) in threads.iter().enumerate() {
            if &thread.project != project || hub.is_some_and(|hub| hub.is_pm(&thread.id)) {
                continue;
            }
            groups[Group::of(thread) as usize].push(at);
        }
        for group in &mut groups {
            group.sort_by(|&a, &b| {
                let (a, b) = (&threads[a], &threads[b]);
                b.updated_at.cmp(&a.updated_at).then_with(|| a.id.cmp(&b.id))
            });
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
        Group::Settled | Group::Archived => Some(Status::Done),
        Group::Idle | Group::Reminder => (thread.status == ThreadStatus::Failed).then_some(Status::Failed),
    }
}

/// What a row says under its title: who started it, where it runs and, with a reminder, when.
fn meta(s: &State, thread: &Thread, group: Group) -> String {
    let mut parts = Vec::new();
    // Every thread an agent started, not only the hub's newest workers (S5).
    parts.push(
        if s.store.shell.by_agent(&thread.id) {
            s.tr("agent")
        } else {
            s.tr("yours")
        }
        .to_owned(),
    );
    if group == Group::Waiting {
        parts.push(
            if thread.status == ThreadStatus::NeedsApproval {
                s.tr("wants approval")
            } else {
                s.tr("has a question")
            }
            .to_owned(),
        );
    }
    if let (Group::Reminder, Shelf::Snoozed { until }) = (group, thread.sidebar.shelf) {
        parts.push(match until {
            Some(at) if at > s.sidebar.now() => {
                localized!(s, "back in {}", "vuelve en {}", ago(at, s.sidebar.now()))
            }
            Some(_) => s.tr("back soon").to_owned(),
            None => s.tr("until woken").to_owned(),
        });
    }
    if let Some(machine) = &thread.machine {
        parts.push(machine.to_string());
    }
    parts.join(" · ")
}

/// One row of the tab's list.
#[derive(Debug, Clone, Copy)]
enum Entry {
    /// A group's heading, with how many threads it holds.
    Heading(Group, usize),
    /// A thread, by its place in the shell's threads.
    Thread(Group, usize),
    /// The rest of a group past its first rows, counted.
    More(Group, usize),
    None,
}

/// The tab's rows in order: each group's heading, then its threads (Settled once opened, the
/// others up to [`LISTED`] until opened), then how many more.
fn entries(s: &State, project: &ProjectId) -> Vec<Entry> {
    let groups = s.swarm_threads(project);
    let mut out = Vec::new();
    for group in Group::ALL {
        let threads = &groups[group as usize];
        if threads.is_empty() {
            continue;
        }
        out.push(Entry::Heading(group, threads.len()));
        let open = s.hub.threads.open.contains(&group);
        if group.folded() && !open {
            continue;
        }
        let shown = if open || group.folded() {
            threads.len()
        } else {
            LISTED.min(threads.len())
        };
        out.extend(threads[..shown].iter().map(|&at| Entry::Thread(group, at)));
        if threads.len() > shown {
            out.push(Entry::More(group, threads.len() - shown));
        }
    }
    if out.is_empty() {
        out.push(Entry::None);
    }
    out
}

fn entry_key(s: &State, entry: Entry) -> String {
    match entry {
        Entry::Heading(group, _) => format!("row-hub-threads-{}", group.key()),
        Entry::Thread(_, at) => format!(
            "row-hub-thread-{}",
            s.store.shell.threads.get(at).map_or("", |t| t.id.as_str())
        ),
        Entry::More(group, _) => format!("row-hub-threads-more-{}", group.key()),
        Entry::None => "row-hub-threads-none".into(),
    }
}

fn entry_view(s: &State, th: &Theme, entry: Entry) -> El {
    match entry {
        Entry::Heading(group, count) => {
            let heading = parts::pane_heading(
                th,
                &format!("hub-threads-{}", group.key()),
                group.glyph(),
                th.tr(group.name()),
                Some(count),
            );
            if !group.folded() {
                return heading;
            }
            // A folded group says so: a chevron after its count, as the sidebar's Settled has.
            let open = s.hub.threads.open.contains(&group);
            let heading = heading.child(rune::el().grow(1.0)).child(
                rune::el()
                    .size(icon::SIZE, icon::SIZE)
                    .mr(space::X2)
                    .center()
                    .child(crate::sidebar::projects::chevron(th, open)),
            );
            motion::hover(
                heading
                    .role("button")
                    .label(localized!(
                        th,
                        "{}, {count} threads, {}",
                        "{}, hilos: {count}, {}",
                        th.tr(group.name()),
                        if open {
                            th.tr("hide them")
                        } else {
                            th.tr("show them")
                        }
                    ))
                    .focusable(true)
                    .hit()
                    .expanded(open),
                th.hover,
            )
            .on_press(move |s: &mut State| toggle(s, group))
        }
        Entry::Thread(group, at) => match s.store.shell.threads.get(at) {
            Some(thread) => thread_row(s, th, group, thread),
            None => col(),
        },
        Entry::More(group, more) => motion::hover(
            row()
                .key(format!("hub-threads-more-{}", group.key()))
                .role("button")
                .label(localized!(th, "Show {more} more", "Mostrar {more} más"))
                .focusable(true)
                .hit()
                .w_full()
                .min_h(size::ROW)
                .px(space::X2)
                .center_y()
                .child(text::line(th, localized!(th, "{more} more", "{more} más"), text::UI).color(th.ink3)),
            th.hover,
        )
        .on_press(move |s: &mut State| toggle(s, group)),
        Entry::None => quiet(
            th,
            th.tr(
                "No threads yet. The orchestrator's agents and your own threads in this project show here.",
            ),
        ),
    }
}

fn thread_row(s: &State, th: &Theme, group: Group, thread: &Thread) -> El {
    let id = thread.id.clone();
    let title = if thread.title.trim().is_empty() {
        th.tr("New thread")
    } else {
        thread.title.as_str()
    };
    let words = meta(s, thread, group);
    let p = palette(th);
    let mut details = vec![words.clone()];
    if group != Group::Reminder {
        details.push(ago(s.sidebar.now(), thread.updated_at));
    }
    let row = row()
        .key(format!("hub-thread-{}", thread.id))
        .w_full()
        .min_h(if s.store.shell.by_agent(&thread.id) {
            size::SWARM_AGENT
        } else {
            size::SWARM_USER
        })
        .gap(13.)
        .center_y()
        .border_sides(glass::TOP, p.border)
        .child(
            col()
                .grow(1.)
                .shrink()
                .min_w(0.)
                .gap(3.)
                .child(text::clipped(th, title, brand::geist(15., 500., 23.)).color(p.foreground))
                .child(
                    text::clipped(th, details.join(" · "), brand::geist(13., 400., 20.))
                        .color(p.muted_foreground),
                ),
        )
        .child(parts::state(
            th,
            mark(group, thread).unwrap_or(Status::Idle),
            th.tr(group.name()),
        ));
    let row = row.trace_name(ftll_design::audit::render::SWARM_THREAD_TRACE);
    motion::hover(
        motion::enter(row)
            .press_fill(th.select)
            .role("button")
            .label(format!("{title}, {}, {words}", th.tr(group.name())))
            .focusable(true)
            .hit(),
        th.hover,
    )
    .on_press(move |s: &mut State| s.select(id.clone()))
}

/// The Threads tab of `project`'s swarm. A long-lived swarm's Settled group holds thousands of
/// threads: the rows are virtual, so a rebuild of the tab costs the rows in view (Q2).
pub fn view(s: &State, th: &Theme, project: &ProjectId) -> El {
    let entries = Rc::new(entries(s, project));
    let count = entries
        .iter()
        .map(|e| match e {
            Entry::Heading(group, n) if *group != Group::Archived => *n,
            _ => 0,
        })
        .sum::<usize>();
    let name = super::project_name(s, project);
    let p = palette(th);
    // The rows' keys change when the groups, their threads or their order do.
    let version = {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for &entry in entries.iter() {
            entry_key(s, entry).hash(&mut h);
        }
        h.finish()
    };
    let theme = *th;
    let (keys, rows) = (Rc::clone(&entries), Rc::clone(&entries));
    let list = col()
        .key("hub-threads-rows")
        .w_full()
        .max_w(940.0)
        .growth(GrowthSpec::default())
        .virtual_rows(
            entries.len(),
            size::SWARM_AGENT,
            move |s: &State, i| Cow::Owned(keys.get(i).map_or_else(String::new, |&e| entry_key(s, e))),
            move |s: &State, i| match rows.get(i) {
                Some(&entry) => col().w_full().child(entry_view(s, &theme, entry)),
                None => col(),
            },
        )
        .virtual_rows_version(version);
    col()
        .key("hub-threads")
        .role("region")
        .label(th.tr("Threads"))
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
                .px(32.)
                .pt(30.)
                .pb(space::X5)
                .gap(21.)
                .items_center()
                .fill(p.background)
                .scroll(ScrollSpec { stick_bottom: false })
                .child(
                    motion::screen(col().key("hub-threads-heading"))
                        .w_full()
                        .max_w(940.)
                        .gap(4.)
                        .child(
                            text::line(th, th.tr("Threads"), brand::geist(32., 450., 40.))
                                .color(p.foreground),
                        )
                        .child(
                            text::line(
                                th,
                                localized!(th, "{name} · {count} threads", "{name} · {count} hilos"),
                                brand::BODY,
                            )
                            .color(p.muted_foreground),
                        ),
                )
                .child(motion::screen(list)),
        )
}

fn toggle(s: &mut State, group: Group) {
    let open = &mut s.hub.threads.open;
    if !open.remove(&group) {
        open.insert(group);
    }
}
