//! One thread's row: status at a glance, the title or its rename field, a hover menu button, and
//! drag to reorder within its section.

use crate::i18n::Translate;
use crate::theme::font;
use std::rc::Rc;

use ftll_design::theme::{brand, code};
use ftll_protocol::{Shelf, Thread, ThreadId, ThreadStatus};
use rune::{Drag, El, Phase, PointerPress, Tx, col, el, row, text_input};

use super::projects::{icon_button, more};
use super::{MenuState, Target};
use crate::app::State;
use crate::theme::{Status, Theme, glass, icon, motion, parts, radius, size, space, text, tint};
use crate::widgets::MenuAt;

/// Height when a thread has details to show below its title.
pub const ROW_HEIGHT: f32 = size::THREAD_TWO;
/// The title's line in a row: the mark, the title, its shelf icon and the time share it.
const LINE: f32 = text::LIST_TITLE.line_height;
/// The meta line under it.
const META: f32 = text::LIST_META.line_height;
const GAP: f32 = 2.;
/// The narrowest a worktree's name gets on the meta line: its icon and about nine characters.
const WORKTREE_MIN: f32 = 84.0;

/// A thread, swarm and group header share this inset.
pub const INDENT: f32 = size::LIST_INSET;

/// A drag of one row within its section.
#[derive(Debug, Clone, PartialEq)]
pub struct Dragging {
    pub section: Rc<[ThreadId]>,
    pub from: usize,
    pub to: usize,
    /// The first row of the section in the virtual list at pickup.
    start: usize,
}

/// What the row's dot says, most urgent first. `None` draws nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glance {
    NeedsApproval,
    NeedsInput,
    Failed,
    Paused,
    Slot,
    Running,
    Interrupted,
    Unread,
    // Resume at reset (U6)
    /// Stopped on a usage limit, and its machine resumes it at `at`: neither failed nor waiting.
    Resuming {
        at: ftll_protocol::Millis,
    },
}

// Resume at reset (U6)
/// `at` as the local clock reads it: "15:20".
pub fn clock(at: ftll_protocol::Millis) -> String {
    jiff::Timestamp::from_millisecond(at)
        .map(|t| {
            t.to_zoned(jiff::tz::TimeZone::system())
                .strftime("%H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

/// When the thread's machine resumes it: set, and for the run that stopped.
pub fn resumes_at(thread: &Thread) -> Option<ftll_protocol::Millis> {
    let resume = thread.resume_at?;
    let stopped = matches!(thread.status, ThreadStatus::Failed | ThreadStatus::Interrupted);
    (stopped && resume.after == thread.sidebar.finished).then_some(resume.at)
}

impl super::Sidebar {
    pub(crate) fn glance(&self, thread: &Thread) -> Option<Glance> {
        match Glance::of(thread) {
            Some(Glance::Failed) if self.limited.get(&thread.id) == Some(&thread.sidebar.finished) => {
                Some(Glance::Paused)
            }
            other => other,
        }
    }
}

impl Glance {
    pub fn of(thread: &Thread) -> Option<Self> {
        // Resume at reset (U6)
        if thread.sidebar.waiting_for_slot
            && !matches!(
                thread.status,
                ThreadStatus::Running | ThreadStatus::NeedsApproval | ThreadStatus::NeedsInput
            )
        {
            return Some(Glance::Slot);
        }
        if let Some(at) = resumes_at(thread) {
            return Some(Glance::Resuming { at });
        }
        match thread.status {
            ThreadStatus::NeedsApproval => Some(Glance::NeedsApproval),
            ThreadStatus::NeedsInput => Some(Glance::NeedsInput),
            ThreadStatus::Failed => Some(Glance::Failed),
            ThreadStatus::Running => Some(Glance::Running),
            _ if thread.sidebar.unread => Some(Glance::Unread),
            ThreadStatus::Interrupted => Some(Glance::Interrupted),
            ThreadStatus::Idle => None,
        }
    }

    /// The state in words on a row's second line, for the states that need you: waiting and
    /// failed. Working and stopped have only their mark; unread, its brighter title.
    pub fn words(self, language: crate::theme::Language) -> Option<std::borrow::Cow<'static, str>> {
        match self {
            Glance::NeedsApproval => Some(language.tr("Waits for approval").into()),
            Glance::NeedsInput => Some(language.tr("Waits for an answer").into()),
            Glance::Slot => {
                Some(localized!(language, "Waiting for a slot", "En espera de un espacio").into())
            }
            Glance::Failed => Some(language.tr("Failed").into()),
            Glance::Paused => Some(language.tr("Paused at usage limit").into()),
            // Resume at reset (U6)
            Glance::Resuming { at } => {
                Some(localized!(language, "Resumes at {}", "Se reanuda a las {}", clock(at)).into())
            }
            // The mark says these well enough; the line keeps its room for what isn't drawn.
            Glance::Running | Glance::Interrupted => None,
            Glance::Unread => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Glance::NeedsApproval => "needs approval",
            Glance::NeedsInput => "needs input",
            Glance::Failed => "failed",
            Glance::Paused => "paused at usage limit",
            Glance::Slot => "waiting for a slot",
            Glance::Running => "running",
            Glance::Interrupted => "interrupted",
            Glance::Unread => "unread",
            Glance::Resuming { .. } => "resumes at its limit's reset",
        }
    }

    /// Whether the thread needs you: it waits on you, or it failed.
    pub fn needs_you(self) -> bool {
        self.waits() || self == Glance::Failed
    }

    /// Whether the thread waits on the user: its row is amber, and nothing else in the list is.
    pub fn waits(self) -> bool {
        matches!(self, Glance::NeedsApproval | Glance::NeedsInput)
    }

    /// Whether its mark draws anything (unread has no mark; its title is brighter).
    pub fn shows_mark(self) -> bool {
        self != Glance::Unread
    }

    /// The pixel mark: the silhouette carries the state, colour repeats it.
    pub fn mark(self, th: &Theme) -> El {
        match self {
            Glance::NeedsApproval => icon::icon(&icon::SHIELD, brand::palette(th).copper),
            Glance::NeedsInput => parts::mark(th, Status::Waiting),
            Glance::Failed => parts::mark(th, Status::Failed),
            Glance::Running => code::activity(th),
            Glance::Slot | Glance::Paused | Glance::Resuming { .. } => icon::small(&icon::CLOCK, th.ink2),
            Glance::Interrupted => parts::mark(th, Status::Offline),
            // Something new to read: the title is brighter; no mark, since unread is not a state
            // of the agent.
            Glance::Unread => el().size(size::MARK, size::MARK),
        }
    }
}

impl Dragging {
    /// A section can move or change while the pointer is down. A stale drop
    /// must not overwrite the order that just arrived from the commander.
    fn current(&self, list: &super::list::Index) -> bool {
        matches!(list.items.get(self.start),
            Some(super::list::Item::Thread {section, index: 0, ..})
                if Rc::ptr_eq(&self.section, &list.sections[*section])
                    || self.section == list.sections[*section])
    }

    pub fn position(&self) -> (usize, usize, usize) {
        (self.start, self.from, self.to)
    }
}

fn drag(s: &mut State, section: &Rc<[ThreadId]>, from: usize, d: &Drag) {
    match d.phase {
        Phase::Down => {
            s.sidebar.drag = super::list::cached(s).and_then(|list| {
                let start = list.items.iter().position(|row| {
                    matches!(row,
                        super::list::Item::Thread { section: n, index: 0, .. }
                        if Rc::ptr_eq(&list.sections[*n], section) || list.sections[*n] == *section
                    )
                })?;
                Some(Dragging {
                    section: Rc::clone(section),
                    from,
                    to: from,
                    start,
                })
            });
        }
        Phase::Move => {
            if let Some(list) = super::list::cached(s)
                && let Some(dragging) = &mut s.sidebar.drag
                && dragging.current(&list)
            {
                // A short row crosses its neighbour sooner. Travel in the cached
                // heights, touching only the rows between pickup and the pointer.
                let mut at = dragging.from;
                let step = if d.dy < 0.0 { -1 } else { 1 };
                let mut travel = d.dy.abs();
                while let Some(next) = at
                    .checked_add_signed(step)
                    .filter(|i| *i < dragging.section.len())
                {
                    let Some(&height) = list.heights.get(dragging.start + next) else {
                        break;
                    };
                    if travel < height / 2.0 {
                        break;
                    }
                    travel -= height;
                    at = next;
                }
                dragging.to = at;
            }
        }
        Phase::Up => {
            if let Some(dragging) = s.sidebar.drag.take()
                && !d.cancelled()
                && super::list::cached(s).is_some_and(|list| dragging.current(&list))
            {
                s.reorder(&dragging.section, dragging.from, dragging.to);
            }
        }
    }
}

/// "now", "4m", "2h", "3d", "5w", "2mo", "1y": how long ago `then` was at `now`, both in ms.
pub fn ago(language: crate::theme::Language, now: i64, then: i64) -> String {
    let minutes = (now - then).max(0) / 60_000;
    match minutes {
        0 => language.tr("now").into(),
        1..60 => format!("{minutes}m"),
        60..1_440 => format!("{}h", minutes / 60),
        1_440..10_080 => format!("{}d", minutes / 1_440),
        10_080..43_200 => localized!(language, "{}w", "{} sem", minutes / 10_080),
        43_200..525_600 => localized!(language, "{}mo", "{} mes.", minutes / 43_200),
        _ => localized!(language, "{}y", "{} a", minutes / 525_600),
    }
}

/// The last folder of a worktree's path: the name it goes by.
fn worktree_name(path: &str) -> &str {
    path.trim_end_matches('/').rsplit('/').next().unwrap_or(path)
}

/// The machine `thread` runs on, when that says something: a commander reported one other than
/// the machine this window talks to (the home machine). On one machine it is never shown.
fn away_machine(s: &State, thread: &Thread) -> Option<String> {
    let machine = thread.machine.as_ref()?;
    // Fleet UI: the fleet names home and what a person called the machine.
    if let Some(home) = crate::machines::home(s) {
        return (home != machine).then(|| crate::machines::name_of(s, machine));
    }
    match &s.store.connection {
        ftll_client::Connection::Connected { machine: home } if home == machine => None,
        _ => Some(machine.to_string()),
    }
}

/// What a row's second line says, left to right, before the time at its right end: the pull
/// request when there is one, the worktree, the state in words for what needs you, and the
/// machine when it isn't home. Not the project, which the group's header says, except in the
/// Working section, which gathers threads from every project.
fn meta_items(s: &State, th: &Theme, thread: &Thread) -> Vec<El> {
    let item = |glyph: &'static rune::Icon, words: String, label: String| {
        row()
            .gap(space::X1)
            .center_y()
            .shrink()
            .min_w(0.0)
            .label(label)
            .child(icon::small(glyph, th.ink3))
            .child(text::clipped(th, words, text::LIST_META).color(th.ink3).shrink())
    };
    let mut items = Vec::new();
    // Working section (N1): which project, first.
    if let Some(project) = working_project(s, thread) {
        items.push(
            text::clipped(th, project, text::LIST_META)
                .color(th.ink3)
                .shrink()
                .test_id(format!("working-project-{}", thread.id)),
        );
    }
    // Side chats (N1) stay under their parent. Keep the title aligned with the
    // other rows and name the conversation the chat branched from on its second line.
    if let Some(origin) = thread.forked_from.as_deref().filter(|o| o.side_chat) {
        items.push(item(
            &icon::GIT_FORK,
            origin.title.clone(),
            localized!(th, "Side chat from {}", "Chat paralelo de {}", origin.title),
        ));
    }
    if let Some(pr) = pr_of(thread) {
        items.push(parts::pr_badge(th, &pr));
    }
    if let Some(workspace) = thread.workspace.as_ref().filter(|w| w.worktree) {
        let n = workspace.repositories.len();
        let name = if n == 0 {
            worktree_name(&workspace.path).to_owned()
        } else {
            localized!(th, "{n} repositories", "{n} repositorios")
        };
        // It gives way last but never to nothing: "design-hi…" still says which.
        items.push(
            item(
                &icon::GIT_BRANCH,
                name.clone(),
                localized!(th, "Worktree {name}", "Árbol de trabajo {name}"),
            )
            .min_w(WORKTREE_MIN),
        );
    }
    if let Some(glance) = s.sidebar.glance(thread)
        && let Some(words) = glance.words(th.language)
    {
        let ink = match glance {
            Glance::NeedsApproval | Glance::NeedsInput => th.signal,
            Glance::Failed => th.fail,
            _ => th.ink3,
        };
        // Keep the clock and other details still. Only the new status fades
        // in, even when the row itself is moving into place.
        let status = text::clipped(th, words, text::LIST_META)
            .key(if glance == Glance::Slot {
                format!("waiting-slot-{}", thread.id)
            } else {
                format!("status-words.{}", glance.label())
            })
            .color(ink)
            .shrink();
        items.push(match glance {
            Glance::Slot | Glance::Paused | Glance::Resuming { .. } => motion::words(th, status),
            _ => motion::screen(status),
        });
    }
    if let Some(machine) = away_machine(s, thread) {
        items.push(item(
            &icon::SERVER,
            machine.clone(),
            localized!(th, "On {machine}", "En {machine}"),
        ));
    }
    items
}

/// The thread's pull request as the row's badge draws it: its number, state and checks.
fn pr_of(thread: &Thread) -> Option<parts::ThreadPr> {
    use ftll_protocol::git::{PrChecks, PrState};
    let pr = thread.pr.as_ref()?;
    Some(parts::ThreadPr {
        number: pr.number,
        state: match pr.state {
            PrState::Open => parts::PrState::Open,
            PrState::Draft => parts::PrState::Draft,
            PrState::Merged => parts::PrState::Merged,
            PrState::Closed => parts::PrState::Closed,
        },
        checks: match pr.checks {
            PrChecks::Pending => parts::Checks::Pending,
            PrChecks::Passing => parts::Checks::Passing,
            PrChecks::Failing => parts::Checks::Failing,
            PrChecks::None => parts::Checks::None,
        },
    })
}

fn location_row(s: &State, thread: &Thread) -> bool {
    s.sidebar.filtering()
        || (s.sidebar.view == super::View::Threads
            && super::layout::away_from_project(&s.sidebar, thread)
            && thread.pr.is_none()
            && !thread.workspace.as_ref().is_some_and(|w| w.worktree)
            && super::layout::side_parent(thread).is_none()
            && !matches!(
                s.sidebar.glance(thread),
                Some(Glance::Resuming { .. } | Glance::Paused)
            ))
}

fn location(s: &State, th: &Theme, thread: &Thread) -> El {
    let machine = thread.machine.as_ref().map_or_else(
        || th.tr("This machine").to_owned(),
        |id| crate::machines::name_of(s, id),
    );
    let mut detail = row().w_full().center_y().gap(4.);
    let meta = brand::geist(12., 400., 18.);
    if !s.sidebar.filtering()
        && let Some(project) = working_project(s, thread)
    {
        detail = detail
            .child(
                text::clipped(th, project, meta)
                    .color(th.ink2)
                    .shrink()
                    .test_id(format!("working-project-{}", thread.id)),
            )
            .child(text::line(th, "·", meta).color(th.ink2));
    }
    detail.child(text::clipped(th, machine, meta).color(th.ink2).shrink())
}

fn lamp(s: &State, th: &Theme, thread: &Thread) -> El {
    use parts::Lamp;
    let state = match s.sidebar.glance(thread) {
        Some(Glance::NeedsApproval | Glance::NeedsInput) => Lamp::Signal,
        Some(Glance::Failed) => Lamp::Fault,
        _ if thread
            .machine
            .as_ref()
            .is_some_and(|id| crate::machines::is_offline(s, id)) =>
        {
            Lamp::Offline
        }
        Some(Glance::Running) => Lamp::Live,
        Some(Glance::Paused | Glance::Resuming { .. }) => Lamp::Unavailable,
        Some(Glance::Unread) => Lamp::On,
        _ => Lamp::Offline,
    };
    parts::lamp(th, state, 7.)
}

/// Keep the virtual list and the drawn row on the same rhythm.
pub fn row_height(s: &State, thread: &Thread) -> f32 {
    if location_row(s, thread) {
        size::THREAD_LOCATION + 3.
    } else if two_lines(s, thread) {
        ROW_HEIGHT
    } else {
        size::THREAD
    }
}

/// How a row with nothing for its second line is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Bare {
    /// One line: the title, and the time in the trailing slot when there is no state mark.
    #[default]
    Single,
    /// The two-line comparison scene keeps the time below the title.
    TimeLeft,
}

/// Whether the row's second line has something to say besides the time.
// Working section (N1)
/// The project a row in the Working section or a named group names, which no header above it
/// does (thread groups, N1).
fn working_project(s: &State, thread: &Thread) -> Option<String> {
    if !super::layout::away_from_project(&s.sidebar, thread) {
        return None;
    }
    super::project_label(s, &thread.project)
}

fn has_meta(s: &State, thread: &Thread) -> bool {
    super::layout::away_from_project(&s.sidebar, thread)
        || super::layout::side_parent(thread).is_some()
        || thread.pr.is_some()
        || thread.workspace.as_ref().is_some_and(|w| w.worktree)
        || Glance::of(thread).is_some_and(|g| !g.waits() && g.words(s.language()).is_some())
        || away_machine(s, thread).is_some()
}

/// Whether `thread`'s row is two lines.
fn two_lines(s: &State, thread: &Thread) -> bool {
    has_meta(s, thread) || s.sidebar.bare == Bare::TimeLeft
}

pub(super) fn selected_branch<'a>(s: &'a State, thread: &Thread) -> Option<&'a str> {
    if s.sidebar.view != super::View::Threads
        || s.sidebar.filtering()
        || s.selected.as_ref() != Some(&thread.id)
        || location_row(s, thread)
    {
        return None;
    }
    s.git_status()?.branch.as_deref()
}

/// The row for `thread`, at `index` in `section` (the ids a drag reorders among; empty for rows
/// that don't reorder).
/// A row names its project in Working and in named groups.
pub fn row_for(s: &State, th: &Theme, thread: &Thread, section: &Rc<[ThreadId]>, index: usize) -> El {
    let selected = super::filter::selected(s) == Some(&thread.id);
    let located = location_row(s, thread);
    let branch = selected_branch(s, thread);
    let glance = s.sidebar.glance(thread);
    let id = thread.id.clone();
    let key = format!("thread-{}", thread.id);
    let menu_key = format!("thread-menu-{}", thread.id);
    let label = match glance {
        Some(glance) => format!("{}, {}", thread.title, th.tr(glance.label())),
        None => thread.title.clone(),
    };
    let dragging = s
        .sidebar
        .drag
        .as_ref()
        .is_some_and(|d| d.section.get(d.from) == Some(&thread.id));

    let settled = thread.sidebar.shelf == Shelf::Settled;
    let strong = selected
        || settled
        || thread.sidebar.unread
        || glance.is_some_and(Glance::waits)
        || glance == Some(Glance::Failed);
    let title = match &s.sidebar.renaming {
        Some(renaming) if *renaming == thread.id => glass::well(
            th,
            text_input(&s.sidebar.rename, th.text(text::LIST_TITLE)),
            radius::CHIP,
        )
        .key("rename")
        .label(th.tr("Thread title"))
        .color(th.ink)
        .single_line()
        .grow(1.0)
        .h(size::CHIP)
        .px(space::X1 + 2.0)
        .outline(1.5, 0.0, th.ink.alpha(tint::FOCUS))
        .on_edit(|s: &mut State| &mut s.sidebar.rename)
        .on_submit(|s: &mut State, _| s.commit_rename())
        .on_input_key(|s: &mut State, key, _| {
            let escape = key.key == rune::Key::Escape;
            if escape {
                s.cancel_rename();
            }
            escape
        }),
        // Clear a previous name before the new one rises on the same line.
        _ => motion::words(
            th,
            text::clipped(
                th,
                thread.title.clone(),
                if located {
                    brand::geist(
                        14.,
                        if selected || thread.sidebar.unread {
                            540.
                        } else {
                            410.
                        },
                        21.,
                    )
                } else if selected || thread.sidebar.unread {
                    brand::geist(13.5, 500., 20.)
                } else if settled {
                    brand::geist(14., 410., 21.)
                } else {
                    brand::geist(13., 425., 20.)
                },
            )
            .key(format!("title-{}.{}", thread.id, thread.title))
            .color(if located || strong { th.ink } else { th.ink2 })
            .shrink(),
        ),
    };
    let shelf_mark = || match thread.sidebar.shelf {
        Shelf::Pinned => Some(icon::small(&icon::PIN, th.ink3)),
        Shelf::Snoozed { .. } => Some(icon::small(&icon::CLOCK, th.ink3)),
        // A settled thread is listed only in the Settled fold, which says so once (S5).
        Shelf::Active | Shelf::Settled | Shelf::Archived => None,
    };
    let menu_id = id.clone();
    let menu_button = icon_button(th, menu_key, th.tr("Thread actions"), more(th.ink3))
        .group_opacity(0.0, 1.0)
        .on_press(move |s: &mut State| {
            s.sidebar.menu = Some(MenuState::new(
                Target::Thread(menu_id.clone()),
                MenuAt::Below(format!("thread-menu-{menu_id}")),
            ));
        });

    let press_id = id.clone();
    let secondary_id = id.clone();
    let section = Rc::clone(section);
    let renaming = s.sidebar.renaming.as_ref() == Some(&thread.id);
    let two = two_lines(s, thread);
    let base = row()
        .key(key)
        // While renaming the row is a field, not a row the alignment audit measures.
        .trace_name(if renaming {
            "sidebar-row-editing"
        } else if located {
            ftll_design::audit::render::LOCATION_ROW_TRACE
        } else {
            ftll_design::audit::render::ROW_TRACE
        })
        .role("button")
        .label(label)
        .focusable(true)
        .hit()
        .hover_group()
        .w_full()
        .h(row_height(s, thread))
        .pl(15.)
        .pr(space::X2)
        .radius(brand::RADIUS_FIELD)
        // Centre the same text block in both row heights.
        .items_start()
        .pt(if two {
            (ROW_HEIGHT - LINE - GAP - META) / 2.0
        } else {
            (size::THREAD - LINE) / 2.0
        });
    let base = base
        .on_press(move |s: &mut State| {
            if s.sidebar.filtering() {
                s.show_pane(super::Pane::Threads);
                s.show_thread_pane();
            }
            s.open_thread(press_id.clone());
        })
        .on_secondary_press(move |s: &mut State, at: PointerPress, _: &mut Tx| {
            s.sidebar.menu = Some(MenuState::new(
                Target::Thread(secondary_id.clone()),
                MenuAt::Point(at.x, at.y),
            ));
        });
    if located {
        let base = base
            .pt(0.)
            .px(11.)
            .gap(9.)
            .h(size::THREAD_LOCATION)
            .center_y()
            .radius(brand::RADIUS_CARD);
        let line = if selected {
            base
        } else {
            motion::hover(base, th.hover)
        };
        // Keep the lamp and the title in their slots while the selection fades.
        let highlight = selected.then(|| {
            motion::appear(
                el().key("selection")
                    .absolute(0., 0.)
                    .w_full()
                    .h_full()
                    .radius(brand::RADIUS_CARD)
                    .fill(brand::palette(th).input)
                    .paint_order(-1),
            )
        });
        return motion::screen(col().key("located").w_full().pb(3.)).child(
            motion::press_only(line)
                .child(lamp(s, th, thread))
                .child(
                    col()
                        .min_w(0.)
                        .grow(1.)
                        .shrink()
                        .gap(3.)
                        .child(title)
                        .child(location(s, th, thread)),
                )
                .children(shelf_mark())
                .child(menu_button)
                .children(highlight),
        );
    }
    // The right edge is shared by the time on either line.
    let now = s.sidebar.now();
    let days = now.saturating_sub(thread.updated_at) / 86_400_000;
    let when = if settled && (7..10).contains(&days) {
        format!("{days}d")
    } else {
        ago(th.language, now, thread.updated_at)
    };
    let meta = has_meta(s, thread);
    let time = text::line(th, when, font::META_SMALL).color(th.ink3);
    // On one line with no state mark, the time takes the trailing slot.
    let pilot = crate::git::autopilot::status(s, &thread.id)
        .filter(|v| thread.pr.as_ref().is_some_and(|pr| pr.number == v.number));
    let (time_up, time_down) = if two && branch.is_none() {
        (None, Some(time))
    } else if glance.is_some_and(Glance::shows_mark) || pilot.is_some() {
        (None, None)
    } else {
        (Some(time), None)
    };
    // The time and the state share a column. Clear the time before the mark arrives.
    let end = if let Some(time) = time_up {
        time.mr(space::X1)
    } else {
        let mark = glance
            .filter(|g| g.shows_mark())
            .map(|g| g.mark(th))
            .or_else(|| pilot.map(|v| parts::mark(th, crate::git::autopilot::mark(v.state))))
            .or_else(|| if two { shelf_mark() } else { None });
        el().size(icon::SIZE, LINE).center().children(mark)
    };
    // Scheduling or cancelling a retry changes the words under the title.
    // Both states use the same clock.
    let state = match glance {
        Some(Glance::Paused | Glance::Resuming { .. }) => "limit",
        _ => glance.map_or("", Glance::label),
    };
    let trailing = row()
        .key("state")
        .w(space::X8)
        .h(LINE)
        .justify_end()
        .center_y()
        .child(
            motion::screen(end.key(format!("{}.{state}", if two { "mark" } else { "meta" })))
                .group_opacity(1.0, if renaming { 1.0 } else { 0.0 }),
        )
        .children(
            (!renaming).then(|| menu_button.pin(None, Some((LINE - size::CHIP) / 2.), Some(-3.0), None)),
        );
    let base = if dragging || renaming {
        base
    } else {
        motion::press_only(base)
    };
    let base = if branch.is_some() {
        base.h(code::ACTIVE_ROW).pt(7.)
    } else {
        base
    };
    let mut line = if dragging {
        glass::lit(th, base)
    } else if selected {
        match s.appearance.selection {
            crate::appearance::Selection::Fill => base.fill(code::row_fill(th)).child(
                el().pin(Some(0.), Some(10.), None, Some(10.))
                    .w(size::PIXEL)
                    .radius(1.)
                    .fill(brand::palette(th).copper),
            ),
            crate::appearance::Selection::Outline => base.border(1.0, th.line_strong),
            crate::appearance::Selection::Lift => crate::theme::elevation_lift(th, base.fill(th.raised)),
        }
    } else {
        motion::hover(base, th.hover)
    }
    .child(
        col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            // The shelf's icon ends the title's line, before the time where that is.
            .child(
                row()
                    .w_full()
                    .h(LINE)
                    .gap(space::X2)
                    .center_y()
                    .child(title)
                    .children((!renaming).then(|| el().grow(1.0)))
                    .children((!two).then(shelf_mark).flatten())
                    .child(trailing),
            )
            .children(branch.map(|name| {
                row()
                    .w_full()
                    .mt(3.)
                    .gap(6.)
                    .center_y()
                    .child(icon::small(&icon::GIT_BRANCH, brand::palette(th).copper))
                    .child(
                        text::clipped(th, name.to_owned(), font::META_SMALL)
                            .color(code::branch(th))
                            .shrink(),
                    )
            }))
            .children((two && branch.is_none()).then(|| {
                // A status changes in place. In a group the project takes the time's
                // old spot, so retire that line before showing the clock at the other end.
                let named = super::layout::away_from_project(&s.sidebar, thread);
                let line = row()
                    .key("meta")
                    .w_full()
                    .h(META)
                    .gap(space::X3)
                    .center_y()
                    .min_w(0.0)
                    // Whatever doesn't fit is cut at the row's inset, never past it.
                    .clip_rounded(0.0)
                    .children(meta_items(s, th, thread))
                    .children(meta.then(|| el().grow(1.0)))
                    .children(time_down.map(|t| if meta { t.mr(space::X1) } else { t }));
                let key = if named { "with-project" } else { "without-project" };
                motion::screen(col().key(key).w_full().mt(GAP).h(META)).child(line)
            })),
    );
    if !section.is_empty() && super::layout::side_parent(thread).is_none() {
        line = line.on_drag(move |s: &mut State, d: &mut Drag, _: &mut Tx| drag(s, &section, index, d));
    }
    // Rune grows the outer virtual row. Change its contents as a unit when
    // details appear or disappear so the title and the second line never collide.
    let form = if branch.is_some() {
        "branch"
    } else if two {
        "detailed"
    } else {
        "compact"
    };
    motion::screen(col().key(form).w_full().pb(if branch.is_some() {
        code::ROW_PITCH - code::ACTIVE_ROW
    } else {
        0.
    }))
    .child(line)
}

/// The backing follows the virtual row, outside the fading compact or detailed
/// form. Bring it up before the titles meet and soften just the outer edge.
pub(super) fn backing(th: &Theme, id: &ThreadId) -> El {
    let edge = Some(-META);
    // A fast reorder can cross the next title on its very first frame.
    // Expand the edges of an opaque panel instead of fading through it.
    let mut lift = rune::Transition::scale(motion::PRESS_SCALE);
    lift.insertion.opacity = 1.0;
    el().key(format!("crossing-{id}"))
        .pin(Some(0.0), edge, Some(0.0), edge)
        .clip_fade(0.0, META, 0.0, META)
        .child(el().w_full().h_full().radius(radius::CONTROL).fill(th.panel))
        .paint_order(-1)
        .transition(rune::Transition::asymmetric(lift, rune::Transition::opacity()))
        .transition_motion(motion::HAND, motion::EXIT)
}

/// Whether the drag in progress drops before row `index` of `section`.
pub fn drop_line_at(s: &State, section: &Rc<[ThreadId]>, index: usize) -> bool {
    let Some(dragging) = s.sidebar.drag.as_ref() else {
        return false;
    };
    if dragging.to == dragging.from
        || !(Rc::ptr_eq(&dragging.section, section) || &dragging.section == section)
    {
        return false;
    }
    // Moving down lands after the target row; up, before it.
    let before = if dragging.to > dragging.from {
        dragging.to + 1
    } else {
        dragging.to
    };
    before == index
}

pub fn drop_line(s: &State, th: &Theme, section: &Rc<[ThreadId]>, index: usize) -> Option<El> {
    drop_line_at(s, section, index).then(|| {
        row()
            .key("drop-line")
            .w_full()
            .pl(INDENT)
            .child(el().grow(1.0).h(size::PIXEL).fill(th.ink))
    })
}
