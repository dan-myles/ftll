//! The sidebar closed: the open threads as tabs across the titlebar, as a browser's or Synara's
//! top tabs. The open thread's tab is lit; a tab's close button shows under the pointer (always on
//! the open one); a press opens it, ⌘W closes the open one, and more tabs than fit scroll.

use crate::i18n::Translate;
use ftll_protocol::Thread;
use rune::{El, col, el, row};

use super::threads::Glance;
use super::{TOGGLE_X, projects, toggle};
use crate::app::State;
use crate::theme::{Theme, glass, icon, motion, parts, radius, size, space, text};
use ftll_design::theme::wallpaper;

/// A tab's width: room for about 22 characters of title.
pub const TAB_WIDTH: f32 = 200.0;

/// The open threads as tabs, scrolling past what fits: what the L frame's top bar holds while
/// the sidebar is closed.
pub fn tab_row(s: &State, th: &Theme) -> El {
    let tabs: Vec<El> = s
        .sidebar
        .tabs
        .iter()
        .filter_map(|id| s.store.shell.thread(id))
        .map(|t| tab(s, th, t))
        .collect();
    col().key("tabs").h_full().scroll_x().child(
        row()
            .key("tab-row")
            .role("tablist")
            .label(th.tr("Open threads"))
            .h_full()
            .pl(space::X2)
            .pr(space::X3)
            .gap(space::X1)
            .center_y()
            .children(tabs),
    )
}

/// The titlebar while the sidebar is closed, in a window `window` points big, or nothing while
/// the sidebar is open. It carries the sidebar's material: the backdrop, or the glass.
pub fn strip(s: &State, th: &Theme, window: (f32, f32)) -> Option<El> {
    if !s.sidebar.closed {
        return None;
    }
    let look = s.appearance.look;
    let emulated = match look.emulate {
        Some(w) => wallpaper::Emulated::Over(w),
        None => wallpaper::Emulated::No,
    };
    // The sidebar's material, folded into the titlebar.
    let th_glass = if super::see_through(look) {
        th.on_glass()
    } else {
        *th
    };
    let th = &th_glass;
    let tabs: Vec<El> = s
        .sidebar
        .tabs
        .iter()
        .filter_map(|id| s.store.shell.thread(id))
        .map(|t| tab(s, th, t))
        .collect();
    let strip = row()
        .key("tab-strip")
        .window_drag()
        .w_full()
        .h(size::BAR)
        .center_y()
        // The traffic lights' room, then the toggle where the open sidebar has it.
        .child(el().w(TOGGLE_X).h_full())
        .child(toggle(th, true))
        .child(
            col()
                .key("tabs")
                .grow(1.0)
                .shrink()
                .w(0.0)
                .h_full()
                .scroll_x()
                .child(
                    row()
                        .key("tab-row")
                        .role("tablist")
                        .label(th.tr("Open threads"))
                        .h_full()
                        .pl(space::X2)
                        .pr(space::X3)
                        .gap(space::X1)
                        .center_y()
                        .children(tabs),
                ),
        );
    let strip = match look.backdrop {
        Some(b) => el()
            .key("tab-strip-place")
            .w_full()
            .h(size::BAR)
            .clip_rounded(0.0)
            .border_sides(glass::BOTTOM, th.line)
            .child(ftll_design::theme::backdrop::view(
                b,
                look.frost,
                th,
                window.0,
                size::BAR,
            ))
            .child(strip),
        None if look.glass == wallpaper::Glass::Solid => {
            strip.fill(th.panel).border_sides(glass::BOTTOM, th.line)
        }
        None => wallpaper::glass_place(th, look.glass, emulated, strip),
    };
    Some(strip)
}

fn tab(s: &State, th: &Theme, thread: &Thread) -> El {
    let active = s.selected.as_ref() == Some(&thread.id);
    let glance = s.sidebar.glance(thread);
    let strong = active || glance.is_some_and(Glance::needs_you) || thread.sidebar.unread;
    let (open, close) = (thread.id.clone(), thread.id.clone());
    let project = (s.sidebar.tabs.len() == 1 && active)
        .then(|| {
            s.store
                .shell
                .projects
                .iter()
                .find(|p| p.id == thread.project && !p.sidebar.scratch)
        })
        .flatten();
    let title = project.map_or_else(
        || thread.title.clone(),
        |p| format!("{} / {}", p.name, thread.title),
    );
    let base = row()
        .key(format!("tab-{}", thread.id))
        .role("tab")
        .label(thread.title.clone())
        .focusable(true)
        .hit()
        .hover_group()
        .w(if project.is_some() {
            TAB_WIDTH * 2.
        } else {
            TAB_WIDTH
        })
        .h(size::TAB)
        .pl(space::X2)
        .pr(space::X1)
        .gap(space::X2)
        .center_y()
        .radius(radius::CONTROL);
    let base = if project.is_some() {
        base.checked(true)
    } else if active {
        parts::selected_row(th, base).checked(true)
    } else {
        motion::hover(base, th.hover).checked(false)
    };
    let close_button = projects::icon_button(
        th,
        format!("tab-close-{}", thread.id),
        th.tr("Close tab"),
        icon::small(&icon::X, th.ink2),
    )
    .on_press(move |s: &mut State| s.close_tab(&close));
    // The closed title clears before its neighbour slides across the gap.
    motion::screen(motion::press_only(base))
        .frame_motion(motion::SNAP)
        .on_press(move |s: &mut State| s.open_thread(open.clone()))
        .children(glance.and_then(|g| g.shows_mark().then(|| g.mark(th))))
        .child(
            text::clipped(
                th,
                title,
                if project.is_some() {
                    ftll_design::theme::brand::geist(14., 530., 21.)
                } else {
                    text::BAR_TITLE
                },
            )
            .color(if strong { th.ink } else { th.ink2 })
            .grow(1.0)
            .shrink(),
        )
        .child(if active {
            close_button
        } else {
            close_button.group_opacity(0.0, 1.0)
        })
}
