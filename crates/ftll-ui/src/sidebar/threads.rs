//! One thread's row: status at a glance, the title or its rename field, a hover menu button, and
//! drag to reorder within its section.

use std::rc::Rc;

use ftll_protocol::{Shelf, Thread, ThreadId, ThreadStatus};
use rune::{Drag, El, Phase, PointerPress, Tx, el, icon, row, text_input};
use rune_kit::glyphs;

use super::projects::{icon_button, more};
use super::{MenuState, Target};
use crate::app::State;
use crate::theme::{Status, Theme, glass, motion, parts, radius, size, space, text, tint};
use crate::widgets::MenuAt;

/// How far a drag travels per row: rows sit edge to edge.
pub const ROW_PITCH: f32 = size::ROW;

/// A thread row's inset under its project: its mark sits under the project's name.
pub const INDENT: f32 = space::X5 + 2.0;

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
            // Something new to read: one ink square, where a running block would be.
            Glance::Unread => el()
                .size(size::MARK, size::MARK)
                .center()
                .child(el().size(2.0 * size::PIXEL, 2.0 * size::PIXEL).fill(th.ink)),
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

/// The row for `thread`, at `index` in `section` (the ids a drag reorders among; empty for rows
/// that don't reorder).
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
    let strong = selected || thread.sidebar.unread || glance.is_some_and(Glance::waits);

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
        _ => text::clipped(
            th,
            thread.title.clone(),
            if strong { text::UI_STRONG } else { text::UI },
        )
        .color(if strong { th.ink } else { th.ink2 })
        .grow(1.0)
        .shrink(),
    };
    let shelf_mark = match thread.sidebar.shelf {
        Shelf::Pinned => Some(icon(&glyphs::STAR_FILLED, 10.0).color(th.ink3)),
        Shelf::Snoozed { .. } => Some(icon(&glyphs::CLOCK, 11.0).color(th.ink3)),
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
    let row = row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .hit()
        .hover_group()
        .w_full()
        .h(size::ROW)
        .pl(INDENT)
        .pr(space::X1)
        .gap(space::X2 + 2.0)
        .center_y()
        .radius(radius::CONTROL);
    let mut row = if selected || dragging {
        glass::lit(th, row)
    } else {
        motion::hover(row, th.hover)
    }
    .on_press(move |s: &mut State| s.open_thread(press_id.clone()))
    .on_secondary_press(move |s: &mut State, at: PointerPress, _: &mut Tx| {
        s.sidebar.menu = Some(MenuState::new(
            Target::Thread(secondary_id.clone()),
            MenuAt::Point(at.x, at.y),
        ));
    })
    .child(
        el().size(size::MARK, size::MARK)
            .children(glance.map(|glance| glance.mark(th))),
    )
    .child(title)
    .children(shelf_mark)
    .child(menu_button);
    if !section.is_empty() {
        row = row.on_drag(move |s: &mut State, d: &mut Drag, _: &mut Tx| drag(s, &section, index, d));
    }
    row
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
