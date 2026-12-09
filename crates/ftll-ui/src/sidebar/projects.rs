//! A project's group: a header with its name, collapse and actions, its pinned and active
//! threads, and folds for snoozed and settled ones. Scratch folders share one group.

use std::rc::Rc;

use ftll_protocol::{Project, ProjectId, ThreadId};
use rune::{El, LineCap, PointerPress, Shape, Tx, canvas, col, el, icon, row};
use rune_kit::glyphs;

use super::layout::{Fold, Group, SCRATCH};
use super::threads::{self, drop_line};
use super::{MenuState, Target};
use crate::app::State;
use crate::theme::parts::{Glyph, glyph_sized};
use crate::theme::{Theme, motion, radius, size, space, text};
use crate::widgets::MenuAt;

/// A 22 pt square button holding one glyph, washed under the pointer.
pub fn icon_button(th: &Theme, key: String, label: &str, glyph: El) -> El {
    motion::hover(
        row()
            .key(key)
            .role("button")
            .label(label.to_owned())
            .focusable(true)
            .hit()
            .size(size::CHIP, size::CHIP)
            .center()
            .radius(radius::CHIP),
        th.hover,
    )
    .child(glyph)
}

/// Three dots: a menu of more actions. Every thread row has one, so the shape is tessellated
/// once per colour and cloned.
pub fn more(c: rune::Color) -> El {
    thread_local! {
        static DOTS: std::cell::RefCell<Option<(rune::Color, Shape)>> = const { std::cell::RefCell::new(None) };
    }
    let shape = DOTS.with(|cell| {
        let mut cell = cell.borrow_mut();
        match &*cell {
            Some((k, shape)) if *k == c => shape.clone(),
            _ => {
                let shape = Shape::new().view_box(size::GLYPH, size::GLYPH).stroke_svg(
                    "M3 7 L3 7 M7 7 L7 7 M11 7 L11 7",
                    2.5,
                    LineCap::Round,
                    c,
                );
                *cell = Some((c, shape.clone()));
                shape
            }
        }
    });
    canvas(shape).size(size::GLYPH, size::GLYPH).role("icon")
}

/// A chevron that points down when what it heads is open.
pub fn chevron(th: &Theme, open: bool) -> El {
    el().size(size::MARK, size::MARK).center().child(glyph_sized(
        if open { Glyph::Down } else { Glyph::Chevron },
        th.ink3,
        size::MARK,
    ))
}

fn header(s: &State, th: &Theme, project: Option<&Project>, count: usize) -> El {
    let (id, name) = match project {
        Some(project) => (project.id.clone(), project.name.clone()),
        None => (ProjectId::from(SCRATCH), "Scratch".to_owned()),
    };
    let collapsed = s.sidebar.collapsed.contains(&id);
    let toggle = id.clone();
    let mut header = motion::hover(
        row()
            .key(format!("project-header-{id}"))
            .role("button")
            .label(format!("{name}, {count} threads"))
            .focusable(true)
            .hit()
            .hover_group()
            .w_full()
            .h(size::ROW)
            .pl(space::X2 + 2.0)
            .pr(space::X1)
            .gap(space::X2 + 2.0)
            .center_y()
            .radius(radius::CONTROL),
        th.hover,
    )
    .on_press(move |s: &mut State| s.toggle_collapsed(toggle.clone()))
    .child(chevron(th, !collapsed))
    .child(
        text::clipped(th, name.clone(), text::UI_STRONG)
            .color(th.ink)
            .grow(1.0)
            .shrink(),
    );
    if project.is_some_and(|p| p.sidebar.pinned) {
        header = header.child(icon(&glyphs::STAR_FILLED, 10.0).color(th.ink3));
    }
    let plus = || glyph_sized(Glyph::Plus, th.ink3, 12.0);
    match project {
        Some(project) => {
            let menu = project.id.clone();
            let secondary = project.id.clone();
            let new = project.id.clone();
            header
                .on_secondary_press(move |s: &mut State, at: PointerPress, _: &mut Tx| {
                    s.sidebar.menu = Some(MenuState::new(
                        Target::Project(secondary.clone()),
                        MenuAt::Point(at.x, at.y),
                    ));
                })
                .child(
                    icon_button(
                        th,
                        format!("project-menu-{}", project.id),
                        "Project actions",
                        more(th.ink3),
                    )
                    .group_opacity(0.0, 1.0)
                    .on_press(move |s: &mut State| {
                        s.sidebar.menu = Some(MenuState::new(
                            Target::Project(menu.clone()),
                            MenuAt::Below(format!("project-menu-{menu}")),
                        ));
                    }),
                )
                .child(
                    icon_button(th, format!("new-thread-{}", project.id), "New thread", plus())
                        .on_press(move |s: &mut State| s.new_thread(new.clone())),
                )
        }
        None => header.child(
            icon_button(th, "new-scratch".into(), "New scratch thread", plus())
                .on_press(|s: &mut State| s.new_scratch_thread()),
        ),
    }
}

fn section(s: &State, th: &Theme, rows: &mut Vec<El>, threads: &[&ftll_protocol::Thread]) {
    let ids: Rc<[ThreadId]> = threads.iter().map(|t| t.id.clone()).collect();
    for (index, thread) in threads.iter().enumerate() {
        rows.extend(drop_line(s, th, &ids, index));
        rows.push(threads::row_for(s, th, thread, &ids, index));
    }
    rows.extend(drop_line(s, th, &ids, ids.len()));
}

fn fold(s: &State, th: &Theme, rows: &mut Vec<El>, project: &ProjectId, group: &Group, fold: Fold) {
    let threads = group.fold(fold);
    if threads.is_empty() {
        return;
    }
    let open = s.sidebar.open_folds.contains(&(project.clone(), fold));
    let name = match fold {
        Fold::Snoozed => "Snoozed",
        Fold::Settled => "Settled",
    };
    let slug = name.to_lowercase();
    let toggle = project.clone();
    rows.push(
        motion::hover(
            row()
                .key(format!("fold-{project}-{slug}"))
                .role("button")
                .label(format!("{name}, {}", threads.len()))
                .focusable(true)
                .hit()
                .w_full()
                .h(size::ROW)
                .pl(threads::INDENT)
                .pr(space::X2 + 2.0)
                .gap(space::X2 + 2.0)
                .center_y()
                .radius(radius::CONTROL),
            th.hover,
        )
        .on_press(move |s: &mut State| s.toggle_fold(toggle.clone(), fold))
        .child(chevron(th, open))
        .child(text::line(th, name, text::UI).color(th.ink3).grow(1.0))
        .child(text::line(th, threads.len().to_string(), text::FIGURE).color(th.ink3)),
    );
    if open {
        rows.extend(
            threads
                .iter()
                .map(|thread| threads::row_for(s, th, thread, &Rc::from([]), 0)),
        );
    }
}

/// A project's group, or the scratch group when `project` is `None`. Empty scratch draws nothing.
pub fn group(s: &State, th: &Theme, project: Option<&Project>, group: &Group) -> Option<El> {
    let count = group.pinned.len() + group.active.len() + group.snoozed.len() + group.settled.len();
    if project.is_none() && count == 0 {
        return None;
    }
    let id = project.map_or_else(|| ProjectId::from(SCRATCH), |p| p.id.clone());
    let mut rows = Vec::new();
    if !s.sidebar.collapsed.contains(&id) {
        section(s, th, &mut rows, &group.pinned);
        section(s, th, &mut rows, &group.active);
        fold(s, th, &mut rows, &id, group, Fold::Snoozed);
        fold(s, th, &mut rows, &id, group, Fold::Settled);
    }
    Some(
        col()
            .key(format!("project-{id}"))
            .w_full()
            .child(header(s, th, project, count))
            .child(col().w_full().children(rows)),
    )
}
