use rune::{El, ScrollSpec, Transition, col, el, row};

use crate::theme::{self, Theme, blur, glass, motion, radius, size, space};
use crate::window::{TITLE_INSET, WindowLook};

/// The whole window: the field, then `sidebar`, `main` and `overlays` over it.
///
/// With a translucent window the sidebar becomes a native material flush with the window's left
/// edge (the desktop shows through it), and the field starts where it ends: a material sits
/// under the window's pixels, so nothing Rune paints may cover it.
pub fn window(th: &Theme, look: WindowLook, sidebar: Option<El>, main: El, overlays: Vec<El>) -> El {
    let Some(sidebar) = sidebar else {
        return el()
            .key("window")
            .w_full()
            .h_full()
            .child(theme::field(th))
            .child(row().w_full().h_full().pl(size::GUTTER).child(main))
            .children(overlays);
    };
    let root = el().key("window").w_full().h_full();
    let root = if look.translucent {
        let side = glass::vibrant_pane(th, sidebar.w_full().h_full())
            .key("sidebar")
            .w(size::SIDEBAR + size::GUTTER)
            .h_full()
            .radius(radius::NONE);
        let rest = el()
            .key("main-region")
            .grow(1.0)
            .shrink()
            .h_full()
            .child(theme::field(th))
            .child(row().w_full().h_full().child(main));
        root.child(row().w_full().h_full().child(side).child(rest))
    } else {
        root.child(theme::field(th)).child(
            row()
                .w_full()
                .h_full()
                .child(
                    el().key("sidebar-slot")
                        .w(size::SIDEBAR + size::GUTTER)
                        .h_full()
                        .pl(size::GUTTER)
                        .py(size::GUTTER)
                        .child(glass::pane(th, sidebar.key("sidebar").w_full().h_full())),
                )
                .child(main),
        )
    };
    root.children(overlays)
}

/// What a window `width` points wide has room for (DESIGN.md section 4). The main column always
/// keeps `size::MAIN_MIN`: the sidebar closes first below `SIDEBAR_FROM`, and the right panel
/// shrinks to `PANEL_MIN` before it stops docking and opens only as an overlay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub sidebar: bool,
    pub panel: Panel,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Panel {
    /// Docked beside main at this width.
    Docked(f32),
    /// No room to dock: it opens over main, from the right edge, when asked for.
    Overlay,
}

impl Room {
    /// The main column's width in a window `width` points wide.
    pub fn main_width(&self, width: f32) -> f32 {
        let side = if self.sidebar {
            size::SIDEBAR + size::GUTTER
        } else {
            size::GUTTER
        };
        let panel = match self.panel {
            Panel::Docked(w) => w + size::GUTTER,
            Panel::Overlay => 0.0,
        };
        width - side - panel
    }
}

pub fn room(width: f32) -> Room {
    let sidebar = width >= size::SIDEBAR_FROM.max(size::SIDEBAR + size::GUTTER + size::MAIN_MIN);
    let used = if sidebar {
        size::SIDEBAR + size::GUTTER
    } else {
        size::GUTTER
    };
    let spare = width - used - size::MAIN_MIN - size::GUTTER;
    let panel = if spare >= size::PANEL_MIN {
        Panel::Docked(spare.min(size::PANEL))
    } else {
        Panel::Overlay
    };
    Room { sidebar, panel }
}

/// The sidebar's inside: a title row past the traffic lights (a drag region), `list` scrolling
/// beneath it, and `foot` pinned to the bottom (machines, settings).
pub fn sidebar(title: El, list: El, foot: El) -> El {
    col()
        .w_full()
        .h_full()
        .child(
            row()
                .key("sidebar-title")
                .window_drag()
                .w_full()
                .h(size::BAR)
                .pl(TITLE_INSET - size::GUTTER)
                .pr(space::X3)
                .center_y()
                .gap(space::X2)
                .child(title),
        )
        .child(
            col()
                .key("sidebar-list")
                .w_full()
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .px(space::X2)
                .scroll(ScrollSpec { stick_bottom: false })
                .child(list),
        )
        .child(
            col()
                .key("sidebar-foot")
                .w_full()
                .px(space::X2)
                .pt(space::X2)
                .child(foot),
        )
}

/// The main column: content on the field, scrolling under a floating bar, with an optional dock
/// floating at its foot. The scroll content is padded by both so nothing rests beneath glass, and
/// it is clipped at the bar's top edge so nothing shows in the gutter above it.
pub struct Stage {
    top: El,
    body: El,
    dock: Option<(El, f32)>,
    pinned: bool,
    clear_traffic_lights: bool,
}

impl Stage {
    pub fn new(top: El, body: El) -> Stage {
        Stage {
            top,
            body,
            dock: None,
            pinned: false,
            clear_traffic_lights: false,
        }
    }

    /// A dock at the foot, with `room` points of scroll padding so the last line clears it.
    pub fn dock(mut self, dock: El, room: f32) -> Stage {
        self.dock = Some((dock, room));
        self
    }

    /// Keep the scroll at its bottom as content grows: a transcript, not a page.
    pub fn pinned(mut self, on: bool) -> Stage {
        self.pinned = on;
        self
    }

    /// With no sidebar, the bar starts past the traffic lights.
    pub fn clear_traffic_lights(mut self, on: bool) -> Stage {
        self.clear_traffic_lights = on;
        self
    }

    pub fn build(self) -> El {
        let dock_room = self.dock.as_ref().map_or(space::X8, |(_, r)| *r);
        let clip_top = if self.clear_traffic_lights {
            size::BAR
        } else {
            size::GUTTER
        };
        let scroll = col()
            .key("stage-scroll")
            .pin(Some(0.0), Some(clip_top), Some(0.0), Some(0.0))
            .clip_rounded(radius::CARD)
            .scroll(ScrollSpec {
                stick_bottom: self.pinned,
            })
            .child(
                col()
                    .w_full()
                    .px(space::X8)
                    .pt(size::BAR + space::X4 - (clip_top - size::GUTTER))
                    .pb(dock_room)
                    .child(self.body),
            );
        let bar_left = if self.clear_traffic_lights {
            TITLE_INSET - size::GUTTER
        } else {
            size::GUTTER
        };
        let mut st = el()
            .key("stage")
            .grow(1.0)
            .shrink()
            .min_w(size::MAIN_MIN)
            .h_full()
            .clip_soft(0.0)
            .child(scroll)
            .child(
                el().pin(Some(bar_left), Some(size::GUTTER), Some(size::GUTTER), None)
                    .child(self.top),
            );
        if let Some((d, _)) = self.dock {
            st = st.child(
                col()
                    .key("dock")
                    .pin(Some(space::X8), None, Some(space::X8), Some(space::X4))
                    .items_center()
                    .child(
                        col()
                            .w_full()
                            .max_w(size::MEASURE + space::X8)
                            .gap(space::X2 + 2.0)
                            .child(d),
                    ),
            );
        }
        st
    }
}

/// The right pane, docked: `Pane` glass, `w` wide, inset 8 from the window and from main.
pub fn side_pane(th: &Theme, w: f32, inner: El) -> El {
    el().key("side-pane")
        .w(w + size::GUTTER)
        .h_full()
        .pr(size::GUTTER)
        .py(size::GUTTER)
        .child(glass::pane(th, inner.w_full().h_full().clip_soft(0.0)))
}

/// A pane's top band: tabs and a note, 52 pt. The note gives way first: it truncates, so pass
/// a line whose start says the most.
pub fn pane_head(tabs: El, note: El) -> El {
    row()
        .w_full()
        .h(size::BAR)
        .px(space::X2 + 1.0)
        .center_y()
        .gap(space::X2)
        .child(tabs)
        .child(el().grow(1.0))
        .child(note.truncate().shrink().min_w(0.0))
        .child(el().w(space::X1))
}

/// The right pane with no room to dock: `Float` glass over main from the right edge, gliding in.
/// Mount it whether or not `inner` is open, so the pane leaves with its glass intact. While
/// open it is modal: focus moves into it and stays there, the window behind ignores input,
/// and Escape or a press outside calls `dismiss`; focus then goes back where it was. `mounted`
/// runs as its glass mounts, opening or as the window narrows: admit it to the window's
/// [`glass::BlurSlot`] there, and draw it with [`glass::admitted`].
pub fn side_overlay<S: 'static>(
    th: &Theme,
    inner: Option<El>,
    dismiss: impl Fn(&mut S, &mut rune::Tx) + 'static,
    mounted: impl Fn(&mut S, &mut rune::Tx) + 'static,
) -> El {
    let pane = inner.map(|inner| {
        glass::float(th, inner.w_full().h_full().clip_soft(0.0))
            .key("side-overlay")
            .role("dialog")
            .label("Side panel")
            .w(size::PANEL_MIN)
            .h_full()
            .motion(motion::GLIDE)
            .transition(Transition::offset(space::X6, 0.0).combined(Transition::opacity()))
            .modal_tx(true, dismiss)
            .on_mount(mounted)
    });
    el().key("side-overlay-place")
        .pin(None, Some(size::GUTTER), Some(size::GUTTER), Some(size::GUTTER))
        .children(pane)
}

/// The themes the dock's surfaces draw with, in order, after the bar: each blurs while the bar
/// and the surfaces before it leave room in the window's blur budget
/// (`blur::PERSISTENT_SHARE`), and takes the solid tint past it. `heights` are the surfaces'
/// heights at text size 1.0; they grow with the text.
pub fn dock_glass(th: &Theme, window: (f32, f32), main_width: f32, heights: &[f32]) -> Vec<Theme> {
    let budget = blur::PERSISTENT_SHARE * window.0 * window.1;
    let dock_width = (main_width - 2.0 * space::X8).min(size::MEASURE + space::X8);
    let mut used = (size::BAR - size::GUTTER) * (main_width - 2.0 * size::GUTTER);
    heights
        .iter()
        .map(|h| {
            let area = h * th.text_scale.max(1.0) * dock_width;
            if th.blur && used + area <= budget {
                used += area;
                *th
            } else {
                th.solid(true)
            }
        })
        .collect()
}
