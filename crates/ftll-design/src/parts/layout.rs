use rune::{El, ScrollSpec, Transition, col, el, row};

use super::brand;
use crate::theme::{Theme, dither, glass, mark, motion, size, space};
use crate::window::{TITLE_INSET, WindowLook};

/// The whole window as one flat plane divided by hairlines: the sidebar flush to the left edge
/// on `base` with a hairline on its right, then `main`, then `overlays` above both.
///
/// With a translucent window the sidebar becomes a native material (the desktop shows through
/// it); everything else stays `base`.
pub fn window(th: &Theme, look: WindowLook, sidebar: Option<El>, main: El, overlays: Vec<El>) -> El {
    let root = el().key("window").w_full().h_full().fill(th.base);
    let Some(sidebar) = sidebar else {
        return root.child(row().w_full().h_full().child(main)).children(overlays);
    };
    let side = el().key("sidebar").w(size::SIDEBAR).h_full();
    let side = if look.translucent {
        glass::vibrant_pane(th, side)
    } else {
        glass::pane(th, side, glass::RIGHT)
    };
    root.child(
        row()
            .w_full()
            .h_full()
            .child(side.child(sidebar.w_full().h_full()))
            .child(main),
    )
    .children(overlays)
}

/// What a window `width` points wide has room for. The main column always keeps
/// `size::MAIN_MIN`: the sidebar closes first below `SIDEBAR_FROM`, and the right panel shrinks
/// to `PANEL_MIN` before it stops docking and opens only as an overlay.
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
    /// The main column's width in a window `width` points wide, on a screen with no panel.
    pub fn main_width_alone(&self, width: f32) -> f32 {
        width - if self.sidebar { size::SIDEBAR } else { 0.0 }
    }

    /// The main column's width in a window `width` points wide, beside a docked panel.
    pub fn main_width(&self, width: f32) -> f32 {
        let side = if self.sidebar { size::SIDEBAR } else { 0.0 };
        let panel = match self.panel {
            Panel::Docked(w) => w,
            Panel::Overlay => 0.0,
        };
        width - side - panel
    }
}

pub fn room(width: f32) -> Room {
    let sidebar = width >= size::SIDEBAR_FROM.max(size::SIDEBAR + size::MAIN_MIN);
    let used = if sidebar { size::SIDEBAR } else { 0.0 };
    let spare = width - used - size::MAIN_MIN;
    let panel = if spare >= size::PANEL_MIN {
        Panel::Docked(spare.min(size::PANEL))
    } else {
        Panel::Overlay
    };
    Room { sidebar, panel }
}

/// Where the sidebar shows the FTLL mark.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BrandPlace {
    /// In its own header row under the traffic lights, aligned with the content's left edge.
    #[default]
    Header,
    /// In the title row, just past the traffic lights.
    TitleRow,
}

/// The sidebar's height for its brand header.
pub const BRAND_HEADER: f32 = 36.0;

/// The sidebar's inside: the title row past the traffic lights (a drag region) with the brand
/// where `place` puts it, `list` scrolling beneath, and `foot` pinned to the bottom (machines,
/// settings).
pub fn sidebar(th: &Theme, place: BrandPlace, list: El, foot: El) -> El {
    sidebar_with(th, place, None, list, foot)
}

/// [`sidebar`] with `head` held still between the brand and the scrolling `list`: a search
/// field that stays in reach however far the list scrolls.
pub fn sidebar_with(th: &Theme, place: BrandPlace, head: Option<El>, list: El, foot: El) -> El {
    let title = row()
        .key("sidebar-title")
        .window_drag()
        .w_full()
        .h(if place == BrandPlace::Header {
            size::BAR - space::X2
        } else {
            size::BAR
        })
        .pl(TITLE_INSET)
        .pr(space::X3)
        .center_y();
    let (title, header) = match place {
        BrandPlace::TitleRow => (title.child(brand(th)), None),
        BrandPlace::Header => (
            title,
            Some(
                row()
                    .key("sidebar-brand")
                    .window_drag()
                    .w_full()
                    .h(BRAND_HEADER)
                    .px(space::X2 + 10.0)
                    .center_y()
                    .child(
                        row().w_full().items_end().child(brand(th)).child(
                            dither::slot(th, dither::id::TRAIL, dither::Spec::trail(th, mark::SMALL))
                                .grow(1.0)
                                .h(2.0 * mark::SMALL),
                        ),
                    ),
            ),
        ),
    };
    col()
        .w_full()
        .h_full()
        .child(title)
        .children(header)
        .children(head.map(|h| {
            col()
                .key("sidebar-head")
                .w_full()
                .px(space::X2)
                .pt(space::X1)
                .pb(space::X2)
                .child(h)
        }))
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

/// The main column: the bar in flow at the top, content scrolling beneath it on `base`, and an
/// optional dock at the foot (the approval and the composer), centred at the measure.
pub struct Stage {
    top: El,
    body: El,
    dock: Option<El>,
    pinned: bool,
    clear_traffic_lights: bool,
    above: Option<El>,
}

impl Stage {
    pub fn new(top: El, body: El) -> Stage {
        Stage {
            top,
            body,
            dock: None,
            pinned: false,
            clear_traffic_lights: false,
            above: None,
        }
    }

    /// A dock at the foot.
    pub fn dock(mut self, dock: El) -> Stage {
        self.dock = Some(dock);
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

    /// Something drawn at the top of the scrolling content, full width, under the bar: a screen's
    /// dither band. It scrolls away with the content.
    pub fn above(mut self, e: El) -> Stage {
        self.above = Some(e);
        self
    }

    pub fn build(self) -> El {
        let top = if self.clear_traffic_lights {
            row().w_full().pl(TITLE_INSET - space::X5).child(self.top)
        } else {
            self.top
        };
        let content = col().w_full().children(self.above).child(
            col()
                .w_full()
                .px(space::X8)
                .pt(space::X8)
                .pb(space::X8)
                .child(self.body),
        );
        let scroll = col()
            .key("stage-scroll")
            .w_full()
            .grow(1.0)
            .shrink()
            .min_h(0.0)
            .clip_soft(0.0)
            .scroll(ScrollSpec {
                stick_bottom: self.pinned,
            })
            .child(content);
        let mut st = col()
            .key("stage")
            .grow(1.0)
            .shrink()
            .w(0.0)
            .min_w(size::MAIN_MIN)
            .h_full()
            .child(top)
            .child(scroll);
        if let Some(d) = self.dock {
            st = st.child(
                col()
                    .key("dock")
                    .w_full()
                    .px(space::X8)
                    .pb(space::X5)
                    .items_center()
                    .child(
                        col()
                            .w_full()
                            .max_w(size::MEASURE + 2.0 * space::X5)
                            .gap(space::X3)
                            .child(d),
                    ),
            );
        }
        st
    }
}

/// The right panel, docked: the window's plane, `w` wide, a hairline on its left.
pub fn side_pane(th: &Theme, w: f32, inner: El) -> El {
    glass::pane(
        th,
        col().key("side-pane").w(w).h_full().clip_soft(0.0),
        glass::LEFT,
    )
    .child(inner.w_full().h_full())
}

/// A pane's top band: tabs and a note, 48 pt, a hairline below. The note gives way first: it
/// truncates, so pass a line whose start says the most.
pub fn pane_head(th: &Theme, tabs: El, note: El) -> El {
    row()
        .w_full()
        .h(size::BAR)
        .px(space::X5)
        .center_y()
        .gap(space::X2)
        .border_sides(glass::BOTTOM, th.line)
        .child(tabs)
        .child(el().grow(1.0))
        .child(note.truncate().shrink().min_w(0.0))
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
        .pin(None, Some(space::X2), Some(space::X2), Some(space::X2))
        .children(pane)
}
