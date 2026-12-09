//! A group of threads under its small header (a project, the scratch folders, or a time), and the
//! quiet snoozed and settled folds at the end of the list.

use std::rc::Rc;

use ftll_protocol::ThreadId;
use rune::{El, PointerPress, Tx, col, row};

use super::layout::{Fold, Group, Of};
use super::threads::{self, drop_line};
use super::{MenuState, Target};
use crate::app::State;
use crate::theme::{Theme, icon, motion, radius, size, space, text};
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

/// Three dots: a menu of more actions.
pub fn more(c: rune::Color) -> El {
    icon::small(&icon::ELLIPSIS, c)
}

/// A chevron that points down when what it heads is open.
pub fn chevron(th: &Theme, open: bool) -> El {
    icon::small(
        if open {
            &icon::CHEVRON_DOWN
        } else {
            &icon::CHEVRON_RIGHT
        },
        th.ink3,
    )
}

/// A group's small header: its name, muted, in sentence case; no icon, no box. By project it
/// folds the group away on a press and opens the project's menu on a secondary press, with the
/// menu and a + for a new thread under the pointer.
fn header(s: &State, th: &Theme, group: &Group) -> El {
    let title = group.title();
    let id = group.id();
    let collapsed = id.as_ref().is_some_and(|id| s.sidebar.collapsed.contains(id));
    let key = match (&group.of, &id) {
        (_, Some(id)) => format!("project-header-{id}"),
        (Of::When(w), None) => format!("group-{}", w.title().to_lowercase()),
        _ => "group".into(),
    };
    let mut h = row()
        .key(key)
        .w_full()
        .h(size::ROW)
        .pl(space::X2)
        .pr(space::X1)
        .gap(space::X2)
        .center_y()
        .radius(radius::CONTROL)
        .child(
            text::clipped(th, title.clone(), text::FIGURE)
                .color(th.ink3)
                .grow(1.0)
                .shrink(),
        );
    if collapsed {
        h = h.child(
            text::line(th, group.len().to_string(), text::FIGURE)
                .color(th.ink3)
                .px(space::X1),
        );
    }
    let Some(id) = id else { return h };
    let toggle = id.clone();
    let h = motion::hover(
        h.role("button")
            .label(format!("{title}, {} threads", group.len()))
            .expanded(!collapsed)
            .focusable(true)
            .hit()
            .hover_group(),
        th.hover,
    )
    .on_press(move |s: &mut State| s.toggle_collapsed(toggle.clone()));
    let actions = row()
        .key(format!("project-actions-{id}"))
        .pin(None, Some(0.0), Some(space::X1), Some(0.0))
        .gap(space::X1)
        .center_y()
        .group_opacity(0.0, 1.0);
    let plus = || icon::small(&icon::PLUS, th.ink3);
    match group.of {
        Of::Project(project) => {
            let (menu, secondary, new) = (project.id.clone(), project.id.clone(), project.id.clone());
            h.on_secondary_press(move |s: &mut State, at: PointerPress, _: &mut Tx| {
                s.sidebar.menu = Some(MenuState::new(
                    Target::Project(secondary.clone()),
                    MenuAt::Point(at.x, at.y),
                ));
            })
            .child(
                actions
                    .child(
                        icon_button(
                            th,
                            format!("project-menu-{}", project.id),
                            "Project actions",
                            more(th.ink3),
                        )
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
                    ),
            )
        }
        _ => h.child(
            actions.child(
                icon_button(th, "new-scratch".into(), "New scratch thread", plus())
                    .on_press(|s: &mut State| s.new_scratch_thread()),
            ),
        ),
    }
}

fn section(s: &State, th: &Theme, rows: &mut Vec<El>, threads: &[&ftll_protocol::Thread], drags: bool) {
    let ids: Rc<[ThreadId]> = if drags {
        threads.iter().map(|t| t.id.clone()).collect()
    } else {
        Rc::from([])
    };
    for (index, thread) in threads.iter().enumerate() {
        rows.extend(drop_line(s, th, &ids, index));
        rows.push(threads::row_for(s, th, thread, &ids, index));
    }
    rows.extend(drop_line(s, th, &ids, ids.len()));
}

/// A quiet fold at the end of the threads: Snoozed or Settled, with its count.
pub fn fold(s: &State, th: &Theme, threads: &[&ftll_protocol::Thread], fold: Fold) -> Option<El> {
    if threads.is_empty() {
        return None;
    }
    let open = s.sidebar.open_folds.contains(&fold);
    let name = match fold {
        Fold::Snoozed => "Snoozed",
        Fold::Settled => "Settled",
    };
    let slug = name.to_lowercase();
    let head = motion::hover(
        row()
            .key(format!("fold-{slug}"))
            .trace_name(ftll_design::audit::render::ROW_TRACE)
            .role("button")
            .label(format!("{name}, {}", threads.len()))
            .expanded(open)
            .focusable(true)
            .hit()
            .w_full()
            .h(size::ROW)
            .pl(threads::INDENT)
            .pr(space::X2)
            .gap(space::X2)
            .center_y()
            .radius(radius::CONTROL),
        th.hover,
    )
    .on_press(move |s: &mut State| s.toggle_fold(fold))
    .child(
        rune::el()
            .size(icon::SIZE, icon::SIZE)
            .center()
            .child(chevron(th, open)),
    )
    .child(text::line(th, name, text::UI).color(th.ink3).grow(1.0))
    .child(text::line(th, threads.len().to_string(), text::FIGURE).color(th.ink3));
    let none: Rc<[ThreadId]> = Rc::from([]);
    Some(
        col()
            .key(format!("fold-{slug}-group"))
            .w_full()
            .child(head)
            .children(
                open.then(|| {
                    threads
                        .iter()
                        .map(|t| threads::row_for(s, th, t, &none, 0))
                        .collect::<Vec<_>>()
                })
                .into_iter()
                .flatten(),
            ),
    )
}

/// One group: its header, then its pinned and other threads (dragged within each by project).
pub fn group(s: &State, th: &Theme, group: &Group) -> El {
    let drags = matches!(group.of, Of::Project(_) | Of::Scratch);
    let mut rows = Vec::new();
    if !group.id().is_some_and(|id| s.sidebar.collapsed.contains(&id)) {
        section(s, th, &mut rows, &group.pinned, drags);
        section(s, th, &mut rows, &group.threads, drags);
    }
    let key = group.id().map_or_else(
        || format!("group-{}", group.title().to_lowercase()),
        |id| format!("project-{id}"),
    );
    col()
        .key(key)
        .w_full()
        .mt(space::X2)
        .child(header(s, th, group))
        .children(rows)
}
