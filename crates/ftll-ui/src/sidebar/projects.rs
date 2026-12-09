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

/// A project's header where it only names a section (the Inbox's): the folder, the name in ink
/// a step stronger than the rows, and how many rows it heads.
pub fn section_header(th: &Theme, key: &str, name: &str, count: usize) -> El {
    row()
        .key(key.to_owned())
        .role("heading")
        .label(format!("{name}, {count}"))
        .w_full()
        .h(HEADER)
        .pl(space::X2)
        .pr(space::X2)
        .gap(space::X2)
        .center_y()
        .child(
            rune::el()
                .size(icon::SIZE, icon::SIZE)
                .center()
                .child(icon::icon(&icon::FOLDER, th.ink)),
        )
        .child(
            text::clipped(th, name.to_owned(), text::READ_STRONG)
                .color(th.ink)
                .grow(1.0)
                .shrink(),
        )
        .child(text::line(th, count.to_string(), text::FIGURE).color(th.ink3))
}

/// A project's header (or the scratch folders'): T3 Code's `h-8`.
pub const HEADER: f32 = 32.0;

/// A group's header. By project it is a row of its own, a step stronger than its threads: the
/// folder in the icon column, the name in ink, how many wait (amber) and how many there are
/// (quiet); under the pointer the counts give way to the project's menu and a + for a new
/// thread. A press folds the group away; a secondary press opens the menu. By time it is a
/// small muted label.
fn header(s: &State, th: &Theme, group: &Group) -> El {
    let title = group.title();
    let Some(id) = group.id() else {
        let key = match &group.of {
            Of::When(w) => format!("group-{}", w.title().to_lowercase()),
            _ => "group".into(),
        };
        return row()
            .key(key)
            .w_full()
            .h(size::ROW)
            .pl(space::X2)
            .center_y()
            .child(
                text::clipped(th, title, text::FIGURE)
                    .color(th.ink3)
                    .grow(1.0)
                    .shrink(),
            );
    };
    let collapsed = s.sidebar.collapsed.contains(&id);
    let waiting = group
        .pinned
        .iter()
        .chain(&group.threads)
        .filter(|t| threads::Glance::of(t).is_some_and(threads::Glance::waits))
        .count();
    let counts = row()
        .gap(space::X2)
        .center_y()
        .group_opacity(1.0, 0.0)
        .children(
            (waiting > 0).then(|| text::line(th, format!("{waiting} waits"), text::FIGURE).color(th.signal)),
        )
        .child(text::line(th, group.len().to_string(), text::FIGURE).color(th.ink3));
    let label = match waiting {
        0 => format!("{title}, {} threads", group.len()),
        n => format!("{title}, {} threads, {n} waiting", group.len()),
    };
    let toggle = id.clone();
    let h = motion::hover(
        row()
            .key(format!("project-header-{id}"))
            .role("button")
            .label(label)
            .expanded(!collapsed)
            .focusable(true)
            .hit()
            .hover_group()
            .w_full()
            .h(HEADER)
            .pl(space::X2)
            .pr(space::X2)
            .gap(space::X2)
            .center_y()
            .radius(radius::CONTROL),
        th.hover,
    )
    .on_press(move |s: &mut State| s.toggle_collapsed(toggle.clone()))
    .child(
        rune::el()
            .size(icon::SIZE, icon::SIZE)
            .center()
            .child(icon::icon(&icon::FOLDER, th.ink)),
    )
    .child(
        text::clipped(th, title, text::READ_STRONG)
            .color(th.ink)
            .grow(1.0)
            .shrink(),
    )
    .child(counts);
    let actions = row()
        .key(format!("project-actions-{id}"))
        .pin(None, Some(0.0), Some(space::X1), Some(0.0))
        .gap(space::X1)
        .center_y()
        .group_opacity(0.0, 1.0);
    let plus = || icon::small(&icon::PLUS, th.ink2);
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
                            more(th.ink2),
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

/// A quiet fold at the very end of the list, across every project: Snoozed or Settled, with its
/// count.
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
            .h(size::THREAD)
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
        .mt(space::X3)
        .child(header(s, th, group))
        .children(rows)
}
