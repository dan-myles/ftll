//! One thread's row: status at a glance, the title or its rename field, a hover menu button, and
//! drag to reorder within its section.

use std::rc::Rc;

use ftll_protocol::{Shelf, Thread, ThreadId, ThreadStatus};
use rune::tok::{radius, type_};
use rune::{Drag, El, Phase, PointerPress, Tx, icon, row, text, text_input};
use rune_kit::glyphs;

use super::{MenuState, Target};
use crate::app::State;
use crate::theme::{self, Palette};
use crate::widgets::MenuAt;

/// Row height plus the gap between rows: how far a drag travels per row.
pub const ROW_PITCH: f32 = theme::ROW_HEIGHT + 1.0;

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

    fn mark(self, p: &Palette) -> El {
        match self {
            // Different shapes, not only colours, so the two read apart without colour.
            Glance::NeedsApproval => icon(&glyphs::WARNING, 12.0).color(p.warning),
            Glance::NeedsInput => icon(&glyphs::INFO, 12.0).color(p.attention),
            Glance::Failed => theme::dot(p.danger),
            Glance::Running => theme::dot(p.running),
            Glance::Interrupted => rune::el().size(7.0, 7.0).radius(3.5).border(1.5, p.muted),
            Glance::Unread => theme::dot(p.accent),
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
pub fn row_for(s: &State, p: &Palette, thread: &Thread, section: &Rc<[ThreadId]>, index: usize) -> El {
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

    let title = match &s.sidebar.renaming {
        Some(renaming) if *renaming == thread.id => text_input(&s.sidebar.rename, type_::BODY)
            .key("rename")
            .label("Thread title")
            .color(p.text)
            .single_line()
            .grow(1.0)
            .h(24.0)
            .px(4.0)
            .radius(radius::SM)
            .fill(p.card)
            .on_edit(|s: &mut State| &mut s.sidebar.rename)
            .on_submit(|s: &mut State, _| s.commit_rename())
            .on_input_key(|s: &mut State, key, _| {
                let escape = key.key == rune::Key::Escape;
                if escape {
                    s.cancel_rename();
                }
                escape
            }),
        _ => text(thread.title.clone())
            .font(type_::BODY)
            .color(if selected || thread.sidebar.unread {
                p.text
            } else {
                p.muted
            })
            .grow(1.0)
            .truncate(),
    };
    let shelf_mark = match thread.sidebar.shelf {
        Shelf::Pinned => Some(icon(&glyphs::STAR_FILLED, 10.0).color(p.muted)),
        Shelf::Snoozed { .. } => Some(icon(&glyphs::CLOCK, 11.0).color(p.muted)),
        Shelf::Settled => Some(icon(&glyphs::CIRCLE_CHECK, 11.0).color(p.muted)),
        Shelf::Active | Shelf::Archived => None,
    };
    let menu_id = id.clone();
    let menu_button = row()
        .key(menu_key.clone())
        .role("button")
        .label("Thread actions")
        .size(20.0, 20.0)
        .center()
        .radius(radius::SM)
        .hover_fill(p.control)
        .group_opacity(0.0, 1.0)
        .on_press(move |s: &mut State| {
            s.sidebar.menu = Some(MenuState::new(
                Target::Thread(menu_id.clone()),
                MenuAt::Below(format!("thread-menu-{menu_id}")),
            ));
        })
        .child(text("⋯").font(type_::LABEL).color(p.muted));

    let press_id = id.clone();
    let secondary_id = id.clone();
    let section = Rc::clone(section);
    let mut row = row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .hover_group()
        .w_full()
        .h(theme::ROW_HEIGHT)
        .pl(6.0)
        .pr(4.0)
        .gap(6.0)
        .center_y()
        .radius(radius::SM)
        .fill(if selected || dragging { p.card } else { p.sidebar })
        .hover_fill(p.hover)
        .on_press(move |s: &mut State| s.open_thread(press_id.clone()))
        .on_secondary_press(move |s: &mut State, at: PointerPress, _: &mut Tx| {
            s.sidebar.menu = Some(MenuState::new(
                Target::Thread(secondary_id.clone()),
                MenuAt::Point(at.x, at.y),
            ));
        })
        .child(
            row()
                .size(12.0, 12.0)
                .center()
                .children(glance.map(|glance| glance.mark(p))),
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
pub fn drop_line(s: &State, p: &Palette, section: &[ThreadId], index: usize) -> Option<El> {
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
        rune::el()
            .key("drop-line")
            .w_full()
            .h(2.0)
            .radius(1.0)
            .fill(p.accent)
    })
}
