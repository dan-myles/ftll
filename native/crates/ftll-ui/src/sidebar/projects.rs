//! A group of threads under its small header (a project, the scratch folders, or a time), and the
//! quiet snoozed and settled folds at the end of the list.

use crate::i18n::Translate;
use crate::theme::font;
use std::borrow::Cow;
use std::rc::Rc;

use ftll_design::theme::brand;
use ftll_protocol::{Thread, ThreadId};
use rune::{El, GrowthSpec, PointerPress, ScrollSpec, Tx, col, row};

use super::layout::{Fold, GroupHead, Head};
use super::{MenuState, Target};
use super::{list, threads};
use crate::app::State;
use crate::theme::{Theme, icon, motion, radius, size, space, text};
use crate::widgets::MenuAt;

/// A 22 pt square button holding one glyph, washed under the pointer.
pub fn icon_button(th: &Theme, key: String, label: &str, glyph: El) -> El {
    motion::press(motion::hover(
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
    ))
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

/// A project's header where it only names a section (the Inbox's): the name, quiet, as the
/// Threads view's headers are.
pub fn section_header(th: &Theme, key: &str, name: &str, _count: usize) -> El {
    row()
        .radius(radius::PIXEL)
        .key(key.to_owned())
        .role("heading")
        .label(name.to_owned())
        .w_full()
        .h(HEADER)
        .pl(threads::INDENT)
        .pr(space::X2)
        .center_y()
        .child(text::clipped(th, name, text::GROUP).color(th.ink3).shrink())
        .child(rune::el().grow(1.0))
}

/// Height of the project heading above each group.
pub const HEADER: f32 = 34.0;

/// A project or group header keeps its count until the pointer reveals its actions.
pub fn header(s: &State, th: &Theme, group: &GroupHead) -> El {
    let title = match &group.of {
        Head::When(w) => th.tr(w.title()).to_owned(),
        Head::Working => th.tr("Working").to_owned(),
        Head::Project {
            name,
            needs_init: true,
            ..
        } => localized!(th, "{name} · Not a git repo", "{name} · No es un repositorio Git"),
        Head::Named(_) | Head::Project { .. } => group.title(),
    };
    // Thread groups (N1): a named group's quiet label, with its menu (rename, ungroup).
    if let Head::Named(name) = &group.of {
        let (menu_name, secondary_name, key) = (name.clone(), name.clone(), group.key());
        let button_key = format!("{key}-menu");
        let anchor = button_key.clone();
        return row()
            .key(key)
            .role("group")
            .label(localized!(
                th,
                "Group {name}, {}",
                "Grupo {name}, {}",
                thread_count(th, group.len)
            ))
            .hit()
            .hover_group()
            .w_full()
            .h(size::ROW)
            .pl(threads::INDENT)
            .pr(space::X2)
            .gap(space::X2)
            .center_y()
            .on_secondary_press(move |s: &mut State, at: PointerPress, _: &mut Tx| {
                s.sidebar.menu = Some(MenuState::new(
                    Target::Group(secondary_name.clone()),
                    MenuAt::Point(at.x, at.y),
                ));
            })
            // A group's one cue beside a project's header: its glyph, as quiet as the name.
            .child(icon::small(&icon::LIST_TREE, th.ink3))
            .child(
                text::clipped(th, title, text::GROUP)
                    .color(th.ink3)
                    .grow(1.0)
                    .shrink(),
            )
            .child(text::line(th, group.len.to_string(), text::LIST_META).color(th.ink3))
            .child(
                icon_button(th, button_key, th.tr("Group actions"), more(th.ink2))
                    .group_opacity(0.0, 1.0)
                    .on_press(move |s: &mut State| {
                        s.sidebar.menu = Some(MenuState::new(
                            Target::Group(menu_name.clone()),
                            MenuAt::Below(anchor.clone()),
                        ));
                    }),
            );
    }
    let Some(id) = group.id() else {
        return row()
            .key(group.key())
            .role("heading")
            .label(format!("{title}, {}", thread_count(th, group.len)))
            .pr(space::X2)
            .w_full()
            .h(size::ROW)
            .pl(threads::INDENT)
            .center_y()
            .child(
                text::clipped(th, title, text::GROUP)
                    .color(th.ink3)
                    .grow(1.0)
                    .shrink(),
            )
            .children(
                matches!(group.of, Head::Working)
                    .then(|| text::line(th, group.len.to_string(), text::LIST_META).color(th.ink3)),
            );
    };
    let mark = match &group.of {
        Head::Project { icon: None, .. } => icon::icon(&icon::FOLDER, th.ink2),
        Head::Project { icon, color, .. } => {
            crate::organize::identity::mark(*icon, crate::organize::identity::color(th, *color))
                .key(format!("project-mark-{id}"))
        }
        _ => icon::small(&icon::GIT_BRANCH, th.ink3),
    };
    let collapsed = s.sidebar.collapsed.contains(&id);
    let waiting = group.waiting;
    let threads = thread_count(th, group.len);
    let label = match waiting {
        0 => format!("{title}, {threads}"),
        1 => localized!(
            th,
            "{title}, {threads}, 1 waiting",
            "{title}, {threads}, 1 pendiente"
        ),
        n => localized!(
            th,
            "{title}, {threads}, {n} waiting",
            "{title}, {threads}, {n} pendientes"
        ),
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
            .pl(2.)
            .pr(space::X2)
            .gap(space::X2)
            .center_y()
            .radius(radius::PIXEL),
        th.hover,
    )
    .on_press(move |s: &mut State| s.toggle_collapsed(toggle.clone()))
    .child(chevron(th, !collapsed))
    .child(mark)
    .child(
        text::clipped(th, title, brand::geist(14., 550., 22.))
            .color(th.ink)
            .shrink(),
    )
    .child(rune::el().grow(1.0))
    .child(rune::el().w(48.));
    let actions = row()
        .key(format!("project-actions-{id}"))
        .pin(None, Some(0.0), Some(space::X1), Some(0.0))
        .gap(space::X1)
        .center_y();
    let plus = || icon::small(&icon::PLUS, th.ink2);
    match &group.of {
        Head::Project {
            id: project,
            needs_init,
            ..
        } => {
            let action = if *needs_init {
                localized!(th, "Make it a repo", "Crear repositorio")
            } else {
                th.tr("New thread").to_owned()
            };
            let (menu, secondary, new) = (project.clone(), project.clone(), project.clone());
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
                            format!("project-menu-{project}"),
                            th.tr("Project actions"),
                            more(th.ink2),
                        )
                        .group_opacity(0., 1.)
                        .on_press(move |s: &mut State| {
                            s.sidebar.menu = Some(MenuState::new(
                                Target::Project(menu.clone()),
                                MenuAt::Below(format!("project-menu-{menu}")),
                            ));
                        }),
                    )
                    .child(
                        icon_button(th, format!("new-thread-{project}"), &action, plus())
                            .on_press(move |s: &mut State| s.new_thread(new.clone())),
                    ),
            )
        }
        // Scratch projects are the Commander's: nothing here starts one (G1).
        _ => h,
    }
}

/// How many rows an open fold shows before it scrolls.
const FOLD_ROWS: usize = 6;

/// A quiet fold at the very end of the list, across every project: Snoozed or Settled, with its
/// `count` of threads. Open, its threads scroll past [`FOLD_ROWS`], and only the rows in view are
/// built, however many it holds.
pub fn fold(s: &State, th: &Theme, count: usize, fold: Fold) -> Option<El> {
    if count == 0 {
        return None;
    }
    let open = s.sidebar.open_folds.contains(&fold);
    let name = match fold {
        Fold::Snoozed => th.tr("Snoozed"),
        Fold::Settled => th.tr("Settled"),
    };
    let slug = match fold {
        Fold::Settled => "settled",
        Fold::Snoozed => "snoozed",
    };
    let head = motion::hover(
        row()
            .key(format!("fold-{slug}"))
            .trace_name(ftll_design::audit::render::TOP_ROW_TRACE)
            .role("button")
            .label(format!("{name}, {count}"))
            .expanded(open)
            .focusable(true)
            .hit()
            .w_full()
            .h(size::THREAD)
            .pl(threads::INDENT)
            .pr(space::X2)
            .gap(space::X2)
            .center_y()
            .radius(radius::PIXEL),
        th.hover,
    )
    .on_press(move |s: &mut State| s.toggle_fold(fold))
    .child(
        rune::el()
            .size(icon::SIZE, icon::SIZE)
            .center()
            .child(chevron(th, open)),
    )
    .child(text::line(th, name, brand::geist(14., 410., 21.)).color(if open { th.ink } else { th.ink3 }))
    .child(rune::el().grow(1.0))
    .child(text::line(th, count.to_string(), font::META_SMALL).color(th.ink3));
    Some(
        col()
            .key(format!("fold-{slug}-group"))
            .w_full()
            .child(head)
            .children(open.then(|| motion::unfold(fold_rows(s, th, fold, slug, count)))),
    )
}

/// Settled titles have a 21 pt line and 10 pt of breathing room above and below.
/// Detailed rows keep their second line. Use the same pitch for scrolling and drawing.
fn fold_height(s: &State, thread: &Thread) -> f32 {
    let height = threads::row_height(s, thread);
    if thread.sidebar.shelf == ftll_protocol::Shelf::Settled {
        height.max(41.)
    } else {
        height
    }
}

/// An open fold's threads: a short scroll over a virtual column of them.
fn fold_rows(s: &State, th: &Theme, fold: Fold, slug: &str, count: usize) -> El {
    let theme = *th;
    let version = list::index(s).version;
    let selected = s.selected.as_ref().map(|id| format!("row-fold-{id}"));
    let height = (0..count.min(FOLD_ROWS))
        .filter_map(|i| folded(s, fold, i))
        .map(|thread| fold_height(s, thread))
        .sum();
    let rows = col()
        .key(format!("fold-{slug}-list"))
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            count,
            size::THREAD_TWO,
            move |s: &State, i| {
                Cow::Owned(folded(s, fold, i).map_or_else(String::new, |t| format!("row-fold-{}", t.id)))
            },
            move |s: &State, i| {
                let none: Rc<[ThreadId]> = Rc::from([]);
                match folded(s, fold, i) {
                    Some(thread) => col()
                        .w_full()
                        .h(fold_height(s, thread))
                        .center_y()
                        .child(threads::row_for(s, &theme, thread, &none, 0)),
                    None => col(),
                }
            },
        )
        .virtual_rows_version(version)
        .virtual_row_heights(move |s: &State, i| folded(s, fold, i).map(|t| fold_height(s, t)))
        .virtual_row_heights_version((version, s.sidebar.bare))
        .reveal_selected(true)
        .virtual_selected_row(selected.as_deref());
    col()
        .key(format!("fold-{slug}-rows"))
        .w_full()
        .max_h(height)
        .scroll(ScrollSpec { stick_bottom: false })
        // Rows fade at the foot, as the list's do, so a fold with more below reads as scrolling.
        .clip_fade(0.0, 0.0, 0.0, space::X6)
        .child(rows)
}

/// The `i`th thread of `fold`, from the list's index.
fn folded(s: &State, fold: Fold, i: usize) -> Option<&Thread> {
    let at = *list::cached(s)?.fold_places(fold).get(i)?;
    s.store.shell.threads.get(at)
}

fn thread_count(th: &Theme, n: usize) -> String {
    if n == 1 {
        th.tr("1 thread").to_owned()
    } else {
        localized!(th, "{n} threads", "{n} hilos")
    }
}
