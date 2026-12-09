//! One thread's row: status at a glance, the title or its rename field, a hover menu button, and
//! drag to reorder within its section.

use std::rc::Rc;

use ftll_protocol::{Shelf, Thread, ThreadId, ThreadStatus};
use rune::{Drag, El, Phase, PointerPress, Tx, col, el, row, text_input};

use super::projects::{icon_button, more};
use super::{MenuState, Target};
use crate::app::State;
use crate::theme::{Status, Theme, glass, icon, motion, parts, radius, size, space, text, tint};
use crate::widgets::MenuAt;

/// A thread's row with a second line: the title over its meta, as T3 Code's multiline rows are.
pub const ROW_HEIGHT: f32 = size::THREAD_TWO;
/// How far a drag travels per row: rows sit edge to edge, most of them one line.
pub const ROW_PITCH: f32 = size::THREAD;
/// The title's line in a row: the mark, the title, its shelf icon and the time share it.
const LINE: f32 = 24.0;
/// The meta line under it.
const META: f32 = 16.0;

/// A thread row's inset: its mark sits in the icon column, its title under the project's name.
pub const INDENT: f32 = space::X2;

/// A drag of one row within its section.
#[derive(Debug, Clone, PartialEq)]
pub struct Dragging {
    pub section: Vec<ThreadId>,
    pub from: usize,
    pub to: usize,
}

/// What the row's dot says, most urgent first. `None` draws nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glance {
    NeedsApproval,
    NeedsInput,
    Failed,
    Running,
    Interrupted,
    Unread,
}

impl Glance {
    pub fn of(thread: &Thread) -> Option<Self> {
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

    /// The state in words on a row's second line, for the states worth words: waiting, failed,
    /// working, stopped. Unread has none: its title is brighter.
    pub fn words(self) -> Option<&'static str> {
        match self {
            Glance::NeedsApproval => Some("Waits for approval"),
            Glance::NeedsInput => Some("Waits for an answer"),
            Glance::Failed => Some("Failed"),
            Glance::Running => Some("Working"),
            Glance::Interrupted => Some("Stopped"),
            Glance::Unread => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Glance::NeedsApproval => "needs approval",
            Glance::NeedsInput => "needs input",
            Glance::Failed => "failed",
            Glance::Running => "running",
            Glance::Interrupted => "interrupted",
            Glance::Unread => "unread",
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
            Glance::NeedsApproval | Glance::NeedsInput => parts::mark(th, Status::Waiting),
            Glance::Failed => parts::mark(th, Status::Failed),
            Glance::Running => parts::mark(th, Status::Running),
            Glance::Interrupted => parts::mark(th, Status::Offline),
            // Something new to read: the title is brighter; no mark, since unread is not a state
            // of the agent.
            Glance::Unread => el().size(size::MARK, size::MARK),
        }
    }
}

fn drag(s: &mut State, section: &[ThreadId], from: usize, d: &Drag) {
    match d.phase {
        Phase::Down => {
            s.sidebar.drag = Some(Dragging {
                section: section.to_vec(),
                from,
                to: from,
            });
        }
        Phase::Move => {
            if let Some(dragging) = &mut s.sidebar.drag {
                let rows = (d.dy / ROW_PITCH).round();
                let last = dragging.section.len().saturating_sub(1);
                #[allow(clippy::cast_possible_truncation, reason = "a handful of rows")]
                let to = (dragging.from as isize + rows as isize).clamp(0, last as isize);
                dragging.to = to.unsigned_abs();
            }
        }
        Phase::Up => {
            if let Some(dragging) = s.sidebar.drag.take()
                && !d.cancelled()
            {
                s.reorder(&dragging.section, dragging.from, dragging.to);
            }
        }
    }
}

/// "now", "4m", "2h", "3d", "5w", "2mo", "1y": how long ago `then` was at `now`, both in ms.
pub fn ago(now: i64, then: i64) -> String {
    let minutes = (now - then).max(0) / 60_000;
    match minutes {
        0 => "now".into(),
        1..60 => format!("{minutes}m"),
        60..1_440 => format!("{}h", minutes / 60),
        1_440..10_080 => format!("{}d", minutes / 1_440),
        10_080..43_200 => format!("{}w", minutes / 10_080),
        43_200..525_600 => format!("{}mo", minutes / 43_200),
        _ => format!("{}y", minutes / 525_600),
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
    match &s.store.connection {
        ftll_client::Connection::Connected { machine: home } if home == machine => None,
        _ => Some(machine.to_string()),
    }
}

/// What a row's second line says, left to right, before the time at its right: the state in
/// words (what the mark shows, for a thread that needs a look or is working), the machine when it
/// isn't home, and the worktree. Only what the daemon reports; never the project, which the
/// section header says.
fn meta_items(s: &State, th: &Theme, thread: &Thread) -> Vec<El> {
    let item = |glyph: &'static rune::Icon, words: String, label: String| {
        row()
            .gap(space::X1)
            .center_y()
            .shrink()
            .min_w(0.0)
            .label(label)
            .child(icon::small(glyph, th.ink3))
            .child(text::clipped(th, words, text::FIGURE).color(th.ink3).shrink())
    };
    let mut items = Vec::new();
    if let Some(glance) = Glance::of(thread)
        && let Some(words) = glance.words()
    {
        // Neutral: the mark already carries the state's colour.
        items.push(text::line(th, words, text::FIGURE).color(th.ink3));
    }
    if let Some(machine) = away_machine(s, thread) {
        items.push(item(&icon::SERVER, machine.clone(), format!("On {machine}")));
    }
    if let Some(workspace) = thread.workspace.as_ref().filter(|w| w.worktree) {
        let name = worktree_name(&workspace.path).to_owned();
        items.push(item(&icon::GIT_FORK, name.clone(), format!("Worktree {name}")));
    }
    items
}

/// Whether `thread`'s row has a second line: whether its meta has anything to say beyond the
/// time. A line holding only the time would look broken; such a row is one line.
fn has_meta(s: &State, thread: &Thread) -> bool {
    Glance::of(thread).is_some_and(|g| g.words().is_some())
        || away_machine(s, thread).is_some()
        || thread.workspace.as_ref().is_some_and(|w| w.worktree)
}

/// How tall `thread`'s row is: two lines (52) when its meta says something, else one (36).
pub fn row_height(s: &State, thread: &Thread) -> f32 {
    if has_meta(s, thread) {
        ROW_HEIGHT
    } else {
        size::THREAD
    }
}

/// The row for `thread`, at `index` in `section` (the ids a drag reorders among; empty for rows
/// that don't reorder).
/// A row never names its project: the section header it sits under does.
pub fn row_for(s: &State, th: &Theme, thread: &Thread, section: &Rc<[ThreadId]>, index: usize) -> El {
    let selected = s.selected.as_ref() == Some(&thread.id);
    let glance = Glance::of(thread);
    let id = thread.id.clone();
    let key = format!("thread-{}", thread.id);
    let menu_key = format!("thread-menu-{}", thread.id);
    let label = match glance {
        Some(glance) => format!("{}, {}", thread.title, glance.label()),
        None => thread.title.clone(),
    };
    let dragging = s
        .sidebar
        .drag
        .as_ref()
        .is_some_and(|d| d.section.get(d.from) == Some(&thread.id));

    let strong = selected
        || thread.sidebar.unread
        || glance.is_some_and(Glance::waits)
        || glance == Some(Glance::Failed);
    let title = match &s.sidebar.renaming {
        Some(renaming) if *renaming == thread.id => {
            glass::well(th, text_input(&s.sidebar.rename, th.text(text::UI)), radius::CHIP)
                .key("rename")
                .label("Thread title")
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
                })
        }
        // One weight down the list: what needs a look is brighter, not bolder.
        _ => text::clipped(th, thread.title.clone(), text::UI)
            .color(if strong { th.ink } else { th.ink2 })
            .grow(1.0)
            .shrink(),
    };
    let shelf_mark = match thread.sidebar.shelf {
        Shelf::Pinned => Some(icon::small(&icon::PIN, th.ink3)),
        Shelf::Snoozed { .. } => Some(icon::small(&icon::CLOCK, th.ink3)),
        Shelf::Settled => Some(parts::mark(th, Status::Done)),
        Shelf::Active | Shelf::Archived => None,
    };
    let menu_id = id.clone();
    let menu_button = icon_button(th, menu_key, "Thread actions", more(th.ink3))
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
    let two = has_meta(s, thread);
    // How long ago, quietly at the right of the last line (the second where there is one, so the
    // title has the width); the menu takes its place under the pointer.
    let time = (!renaming).then(|| {
        rune::el()
            .child(
                text::line(th, ago(s.sidebar.now(), thread.updated_at), text::FIGURE)
                    .color(th.ink3)
                    .group_opacity(1.0, 0.0),
            )
            .child(menu_button.pin(None, Some(if two { -3.0 } else { -1.0 }), Some(-space::X1), None))
    });
    let (time_up, time_down) = if two { (None, time) } else { (time, None) };
    let base = row()
        .key(key)
        // While renaming the row is a field, not a row the alignment audit measures.
        .trace_name(if renaming {
            "sidebar-row-editing"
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
        .pl(INDENT)
        .pr(space::X2)
        .gap(space::X2)
        .radius(radius::CONTROL)
        // Two lines hang from the top (6, the title's 24, the meta's 16, 6); one sits in the
        // middle of 36.
        .items_start()
        .pt(if two {
            (ROW_HEIGHT - LINE - META) / 2.0
        } else {
            (size::THREAD - LINE) / 2.0
        });
    let mut line = if dragging {
        glass::lit(th, base)
    } else if selected {
        match s.appearance.selection {
            crate::appearance::Selection::Fill => glass::lit(th, base),
            crate::appearance::Selection::Outline => base.border(1.0, th.line_strong),
            crate::appearance::Selection::Lift => crate::theme::elevation_lift(th, base.fill(th.raised)),
        }
    } else {
        motion::hover(base, th.hover)
    }
    .on_press(move |s: &mut State| s.open_thread(press_id.clone()))
    .on_secondary_press(move |s: &mut State, at: PointerPress, _: &mut Tx| {
        s.sidebar.menu = Some(MenuState::new(
            Target::Thread(secondary_id.clone()),
            MenuAt::Point(at.x, at.y),
        ));
    })
    // The mark sits on the title's line, in the icon column.
    .child(
        el().size(icon::SIZE, LINE)
            .center()
            .children(glance.map(|glance| glance.mark(th))),
    )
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
                    .children(shelf_mark)
                    .children(time_up),
            )
            .children(two.then(|| {
                row()
                    .key("meta")
                    .w_full()
                    .h(META)
                    .gap(space::X3)
                    .center_y()
                    .min_w(0.0)
                    .children(meta_items(s, th, thread))
                    .child(el().grow(1.0))
                    .children(time_down)
            })),
    );
    if !section.is_empty() {
        line = line.on_drag(move |s: &mut State, d: &mut Drag, _: &mut Tx| drag(s, &section, index, d));
    }
    line
}

/// The line a dragged row would land on, drawn before the row at `index`.
pub fn drop_line(s: &State, th: &Theme, section: &[ThreadId], index: usize) -> Option<El> {
    let dragging = s.sidebar.drag.as_ref()?;
    if dragging.section != section || dragging.to == dragging.from {
        return None;
    }
    // Moving down lands after the target row; up, before it.
    let before = if dragging.to > dragging.from {
        dragging.to + 1
    } else {
        dragging.to
    };
    (before == index).then(|| {
        row()
            .key("drop-line")
            .w_full()
            .pl(INDENT)
            .child(el().grow(1.0).h(size::PIXEL).fill(th.ink))
    })
}
