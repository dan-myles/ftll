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

/// A thread's row with meta: two lines, the title and its meta. Without, it is `size::ROW`.
pub const ROW_HEIGHT: f32 = size::ROW_TWO;
/// How far a drag travels per row: rows sit edge to edge, most of them one line.
pub const ROW_PITCH: f32 = size::ROW;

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

    /// The pixel mark: the silhouette carries the state, colour repeats it.
    fn mark(self, th: &Theme) -> El {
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

/// A row's second line, when it has something to say: the project (in a section that mixes
/// projects) and the worktree the thread works in. Only what the daemon reports; how long ago
/// sits on the title's line.
fn meta(s: &State, th: &Theme, thread: &Thread, with_project: bool) -> Option<El> {
    let project = with_project
        .then(|| {
            s.store
                .shell
                .projects
                .iter()
                .find(|p| p.id == thread.project && !p.sidebar.scratch)
        })
        .flatten();
    // The worktree shows on the title's line (an icon), so every row in a project is one line.
    let worktree = thread.workspace.as_ref().filter(|w| w.worktree && with_project);
    let project = Some(project?);
    let mut line = row()
        .key("meta")
        .h(16.0)
        .gap(space::X2)
        .center_y()
        .shrink()
        .min_w(0.0);
    if let Some(project) = project {
        line = line.child(
            text::clipped(th, project.name.clone(), text::FIGURE)
                .color(th.ink3)
                .shrink(),
        );
    }
    if let Some(workspace) = worktree {
        line = line.child(
            row()
                .gap(space::X1)
                .center_y()
                .shrink()
                .min_w(0.0)
                .child(icon::small(&icon::GIT_FORK, th.ink3))
                .child(
                    text::clipped(th, worktree_name(&workspace.path).to_owned(), text::FIGURE)
                        .color(th.ink3)
                        .shrink(),
                ),
        );
    }
    Some(line)
}

/// How tall `thread`'s row is: one line, or two where a section mixes projects.
pub fn row_height(_thread: &Thread, with_project: bool) -> f32 {
    if with_project { ROW_HEIGHT } else { size::ROW }
}

/// The row for `thread`, at `index` in `section` (the ids a drag reorders among; empty for rows
/// that don't reorder).
pub fn row_for(s: &State, th: &Theme, thread: &Thread, section: &Rc<[ThreadId]>, index: usize) -> El {
    row_in(s, th, thread, section, index, false)
}

/// [`row_for`], naming the thread's project on its meta line where a section mixes projects.
pub fn row_in(
    s: &State,
    th: &Theme,
    thread: &Thread,
    section: &Rc<[ThreadId]>,
    index: usize,
    with_project: bool,
) -> El {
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
        // In the Pinned section the heading already says so.
        Shelf::Pinned if with_project => None,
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
        .h(row_height(thread, with_project))
        .pl(INDENT)
        .pr(space::X2)
        .gap(space::X2)
        .items_start()
        .pt(space::X1)
        .radius(radius::CONTROL);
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
        el().size(icon::SIZE, 20.0)
            .center()
            .children(glance.map(|glance| glance.mark(th))),
    )
    .child(
        col()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .child(
                row()
                    .w_full()
                    .h(20.0)
                    .gap(space::X2)
                    .center_y()
                    .child(title)
                    .children(shelf_mark)
                    // A thread in its own worktree says so with the fork icon; the name is in
                    // its label and the bar.
                    .children(thread.workspace.as_ref().filter(|w| w.worktree).map(|w| {
                        icon::small(&icon::GIT_FORK, th.ink3)
                            .label(format!("Worktree {}", worktree_name(&w.path)))
                    }))
                    // How long ago, quietly at the right; the menu takes its place under the
                    // pointer.
                    .children((!renaming).then(|| {
                        rune::el()
                            .child(
                                text::line(th, ago(s.sidebar.now(), thread.updated_at), text::FIGURE)
                                    .color(th.ink3)
                                    .group_opacity(1.0, 0.0),
                            )
                            .child(menu_button.pin(None, Some(-1.0), Some(-space::X1), None))
                    })),
            )
            .children(meta(s, th, thread, with_project)),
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
