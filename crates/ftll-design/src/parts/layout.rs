use rune::{El, ScrollSpec, Transition, col, el, row};

use super::brand;
use crate::theme::text::{self, line};
use crate::theme::{Theme, glass, icon, motion, radius, size, space};
use crate::window::{TITLE_INSET, WindowLook};

/// The whole window: the sidebar at the left, then `main`, then `overlays` above both, in the
/// frame `look` asks for (`window::Frame`): one flat plane divided by hairlines, a tinted
/// sidebar, a floating sidebar, or both panes floating on a quieter ground.
///
/// With a translucent window the sidebar becomes a native material (the desktop shows through
/// it); everything else stays `base`.
pub fn window(th: &Theme, look: WindowLook, sidebar: Option<El>, main: El, overlays: Vec<El>) -> El {
    window_with(th, look, (0.0, 0.0), size::SIDEBAR, sidebar, main, overlays)
}

/// How wide the sidebar's place is in `look` for a sidebar `inner` points wide: the floating
/// frames add their gutter on either side. What the main column loses to it.
pub fn side_width(look: WindowLook, inner: f32) -> f32 {
    use crate::window::Frame;
    match look.frame {
        Frame::FloatSidebar | Frame::FloatBoth if !look.translucent => inner + 2.0 * space::X2,
        _ => inner,
    }
}

/// [`window`] in a window `window_size` points big (what a backdrop fills) with a sidebar `inner`
/// points wide (a rail and the list, say). The sidebar slides in from the left edge as it opens
/// and back out as it closes, while the main column's edge follows it on the commit's spring.
pub fn window_with(
    th: &Theme,
    look: WindowLook,
    window_size: (f32, f32),
    inner: f32,
    sidebar: Option<El>,
    main: El,
    overlays: Vec<El>,
) -> El {
    use crate::theme::elevation::{self, Lift};
    use crate::theme::wallpaper::{self, Emulated, Glass};
    use crate::window::Frame;
    // Floating panes sit a step up from a quieter ground; glass has no ground of ours under it,
    // only the desktop (or, in a snapshot, the wallpaper fixture).
    let glass = look.glass != Glass::Solid && look.frame == Frame::FloatSidebar;
    let ground = match look.frame {
        _ if glass => rune::Color::TRANSPARENT,
        Frame::FloatBoth | Frame::FloatSidebar => th.well,
        _ => th.base,
    };
    let root =
        el().key("window")
            .w_full()
            .h_full()
            .fill(ground)
            .children(look.emulate.filter(|_| glass).map(|w| {
                el().absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .child(wallpaper::wallpaper(w))
            }));
    let Some(sidebar) = sidebar else {
        return root
            .child(row().w_full().h_full().child(main))
            .children(overlays)
            .children(crate::window::stand_ins());
    };
    let float = |e: El| {
        elevation::lift(
            th,
            // One temperature, a step up from the ground; corners concentric with the rows
            // inset 8 inside it.
            e.radius(radius::FLOAT)
                .fill(th.panel)
                .border(1.0, th.line)
                .clip_rounded(radius::FLOAT),
            Lift::Pane,
        )
    };
    let gap = space::X2;
    let content = sidebar.w_full().h_full();
    let emulated = match look.emulate {
        Some(w) => Emulated::Over(w),
        None => Emulated::No,
    };
    let floating_side = |content: El| {
        let panel = if glass {
            wallpaper::glass_panel(
                th,
                look.glass,
                el().key("sidebar").w_full().h_full(),
                wallpaper::PANEL_RADIUS,
            )
        } else {
            float(el().key("sidebar").w_full().h_full()).trace_name(glass::Surface::Pane.name())
        };
        let place = el()
            .key("sidebar-place")
            .w(inner + 2.0 * gap)
            .h_full()
            .padding(gap)
            .child(panel.child(content));
        if glass {
            wallpaper::glass_place(th, look.glass, emulated, place)
        } else {
            place
        }
    };
    let (side, main) = match look.frame {
        _ if look.translucent => (
            glass::vibrant_pane(th, el().key("sidebar").w(inner).h_full()).child(content),
            main,
        ),
        // The backdrop under the sidebar's content, through its dithered material, the main
        // column on base beside it.
        Frame::Flush | Frame::L if look.backdrop.is_some() => (
            el().key("sidebar")
                .trace_name(glass::Surface::Pane.name())
                .w(inner)
                .h_full()
                .clip_rounded(0.0)
                .border_sides(glass::RIGHT, th.line)
                .children(
                    look.backdrop
                        .map(|b| crate::theme::backdrop::view(b, look.frost, th, inner, window_size.1)),
                )
                .child(content),
            main.fill(th.base),
        ),
        Frame::Flush | Frame::L => (
            glass::pane(th, el().key("sidebar").w(inner).h_full(), glass::RIGHT).child(content),
            main,
        ),
        Frame::Tinted => (
            el().key("sidebar")
                .trace_name(glass::Surface::Pane.name())
                .w(inner)
                .h_full()
                .fill(th.raised)
                .child(content),
            main,
        ),
        // The main column keeps the base ground beside the floating sidebar.
        Frame::FloatSidebar => (floating_side(content), main.fill(th.base)),
        Frame::FloatBoth => (
            floating_side(content),
            row()
                .key("main-place")
                .grow(1.0)
                .shrink()
                .w(0.0)
                .h_full()
                .padding(gap)
                .child(float(main.w_full().h_full())),
        ),
    };
    // Opening and closing slide the whole sidebar along the window's edge.
    let width = side_width(look, inner);
    let side = side.transition(Transition::offset(-width, 0.0).combined(Transition::opacity()));
    root.child(row().w_full().h_full().child(side).child(main))
        .children(overlays)
        .children(crate::window::stand_ins())
}

/// The L frame's pieces, from the host: the top bar's content (the full width, the traffic
/// lights' room at its left), the rail's content, the sidebar panel's content (`None` while the
/// sidebar is closed), the main column, and the layers over everything.
pub struct LFrame {
    pub bar: El,
    pub rail: El,
    pub side: Option<El>,
    pub main: El,
    pub overlays: Vec<El>,
}

/// The L frame's top bar: the traffic lights' row, its centre line theirs.
pub const L_BAR: f32 = size::BAR;
/// The radius where the L turns: the inset's top-left corner, concentric with the rail's
/// buttons one step out.
pub const L_CORNER: f32 = 12.0;

/// How wide the L frame's left side is: the rail, then the sidebar panel when it is open (and,
/// with separate insets, the gap after it).
pub fn l_side_width(look: WindowLook, open: bool) -> f32 {
    use crate::window::Inset;
    if look.lookout() && open {
        return size::NAVIGATION;
    }
    size::RAIL
        + if open {
            size::SIDEBAR
                + match look.inset {
                    Inset::Shared => 0.0,
                    Inset::Separate => space::X2,
                }
        } else {
            0.0
        }
}

/// In Lookout the toolbar sits between the picture and the scrolling list. When the
/// sidebar closes the destinations stay available in a vertical strip beside the tabs.
fn lookout(th: &Theme, look: WindowLook, window_size: (f32, f32), f: LFrame) -> El {
    use crate::theme::{
        backdrop::{self, Backdrop},
        station,
    };
    let nav = if let Some(content) = f.side {
        let picture = look.backdrop.filter(|b| *b != Backdrop::Default);
        col()
            .key("sidebar")
            .trace_name(glass::Surface::Pane.name())
            .w(size::NAVIGATION)
            .h_full()
            .clip_rounded(radius::PIXEL)
            .fill(th.panel)
            .children(
                picture.map(|b| backdrop::view(b, look.frost, th, size::NAVIGATION, window_size.1 - L_BAR)),
            )
            .child(station::masthead(th, look.backdrop == Some(Backdrop::Default)))
            .child(f.rail)
            .child(content.w_full().grow(1.0).shrink().min_h(0.0))
            .transition(Transition::offset(-size::NAVIGATION, 0.0).combined(Transition::opacity()))
    } else {
        f.rail.w(size::RAIL).h_full().fill(th.panel)
    };
    el().key("window")
        .w_full()
        .h_full()
        .fill(th.base)
        .child(
            col()
                .w_full()
                .h_full()
                .child(f.bar.w_full().h(L_BAR).border_sides(glass::BOTTOM, th.line))
                .child(
                    row()
                        .w_full()
                        .grow(1.0)
                        .shrink()
                        .min_h(0.0)
                        .child(nav.border_sides(glass::RIGHT, th.line))
                        .child(f.main.grow(1.0).shrink().w(0.0).h_full()),
                ),
        )
        .children(f.overlays)
        .children(crate::window::stand_ins())
}

/// The window as an L of chrome (v4): the rail down the left turning into the top bar across
/// the top, one continuous surface with no seam, and inside it the sidebar panel (over its
/// backdrop) and the main column, inset under a rounded corner where the L turns.
pub fn l_frame(th: &Theme, look: WindowLook, window_size: (f32, f32), f: LFrame) -> El {
    use crate::theme::backdrop;
    use crate::window::{ChromeMaterial, Inset};
    if look.lookout() {
        return lookout(th, look, window_size, f);
    }
    let frost = look.chrome == ChromeMaterial::Frost;
    // The L: solid, a step below the ground, or the backdrop's frost across the whole window.
    let root = el().key("window").w_full().h_full().fill(th.well).children(
        look.backdrop
            .filter(|_| frost)
            .map(|b| backdrop::view(b, look.frost, th, window_size.0, window_size.1)),
    );
    let side = f.side.map(|content| {
        // The panel on its material: the backdrop when the L is solid, a deeper wash over the
        // L's frost when it is not, so the inset still reads as one.
        let panel = el()
            .key("sidebar")
            .trace_name(glass::Surface::Pane.name())
            .w(size::SIDEBAR)
            .h_full()
            .clip_rounded(0.0);
        let panel = match (look.backdrop, frost) {
            // A photograph fades into the panel, so the panel lies under it.
            (Some(b), false) => panel.fill(th.panel).child(backdrop::view(
                b,
                look.frost,
                th,
                size::SIDEBAR,
                window_size.1 - L_BAR,
            )),
            (Some(_), true) => panel.fill(th.rail),
            (None, _) => panel.fill(th.panel),
        };
        panel.child(content.w_full().h_full())
    });
    let side_place =
        |e: El| e.transition(Transition::offset(-size::SIDEBAR, 0.0).combined(Transition::opacity()));
    let inset = match look.inset {
        Inset::Shared => row()
            .key("inset")
            .grow(1.0)
            .shrink()
            .w(0.0)
            .h_full()
            .corners([L_CORNER, 0.0, 0.0, 0.0])
            .clip_corners([L_CORNER, 0.0, 0.0, 0.0])
            .fill(th.base)
            .children(side.map(|p| side_place(p.border_sides(glass::RIGHT, th.line))))
            .child(f.main.grow(1.0).shrink().w(0.0).h_full())
            // One hairline along the inset's top and left, round the corner, over both
            // surfaces.
            .child(
                el().absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .corners([L_CORNER, 0.0, 0.0, 0.0])
                    .border(1.0, th.line),
            ),
        Inset::Separate => row()
            .key("inset")
            .grow(1.0)
            .shrink()
            .w(0.0)
            .h_full()
            .gap(space::X2)
            .children(side.map(|p| {
                side_place(
                    p.corners([L_CORNER, L_CORNER, L_CORNER, L_CORNER])
                        .clip_corners([L_CORNER, L_CORNER, L_CORNER, L_CORNER])
                        .border(1.0, th.line)
                        .mb(space::X2),
                )
            }))
            .child(
                el().grow(1.0)
                    .shrink()
                    .w(0.0)
                    .h_full()
                    .corners([L_CORNER, 0.0, 0.0, 0.0])
                    .clip_corners([L_CORNER, 0.0, 0.0, 0.0])
                    .border(1.0, th.line)
                    .fill(th.base)
                    .child(f.main.w_full().h_full()),
            ),
    };
    root.child(
        col().w_full().h_full().child(f.bar.w_full().h(L_BAR)).child(
            row()
                .w_full()
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .child(f.rail.w(size::RAIL).h_full())
                .child(inset),
        ),
    )
    .children(f.overlays)
    .children(crate::window::stand_ins())
}

/// What a window `width` points wide has room for. The main column always keeps
/// `size::MAIN_MIN`: the sidebar closes first below `SIDEBAR_FROM`, and the right panel shrinks
/// to `PANEL_MIN` before it stops docking and opens only as an overlay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Room {
    pub sidebar: bool,
    /// How wide the sidebar is when it shows.
    pub side: f32,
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
        width - if self.sidebar { self.side } else { 0.0 }
    }

    /// The main column's width in a window `width` points wide, beside a docked panel.
    pub fn main_width(&self, width: f32) -> f32 {
        let side = if self.sidebar { self.side } else { 0.0 };
        let panel = match self.panel {
            Panel::Docked(w) => w,
            Panel::Overlay => 0.0,
        };
        width - side - panel
    }
}

pub fn room(width: f32) -> Room {
    room_with(width, size::SIDEBAR)
}

/// [`room`] for a sidebar `side` points wide (0 while it is closed).
pub fn room_with(width: f32, side: f32) -> Room {
    let sidebar = side > 0.0 && width >= size::SIDEBAR_FROM.max(side + size::MAIN_MIN);
    let used = if sidebar { side } else { 0.0 };
    let spare = width - used - size::MAIN_MIN;
    let panel = if spare >= size::PANEL_MIN {
        Panel::Docked(spare.min(size::PANEL))
    } else {
        Panel::Overlay
    };
    Room { sidebar, side, panel }
}

/// Where the sidebar shows the FTLL mark.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BrandPlace {
    /// In its own header row under the traffic lights, aligned with the content's left edge.
    #[default]
    Header,
    /// In the title row, just past the traffic lights.
    TitleRow,
    /// The host draws the titlebar band itself ([`titlebar`]): the sidebar starts with its
    /// list.
    Outside,
}

/// The window's titlebar band over the sidebar, `h` tall (the bar's 48 pt less the inset a
/// floating sidebar sits at, so its centre line is the thread bar's): the traffic lights at its
/// left (the OS draws them there), the brand centred. A drag region; a double press zooms the
/// window as the system's titlebar setting says.
pub fn titlebar(th: &Theme, h: f32) -> El {
    row()
        .key("titlebar")
        .window_drag()
        .w_full()
        .h(h)
        .center()
        .child(brand(th))
}

/// How tall the sidebar's titlebar band is in `look`: its centre line is the thread bar's.
pub fn titlebar_height(look: WindowLook) -> f32 {
    use crate::window::Frame;
    match look.frame {
        Frame::FloatSidebar | Frame::FloatBoth if !look.translucent => size::BAR - 2.0 * space::X2,
        _ => size::BAR,
    }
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
        BrandPlace::Outside => (el(), None),
        BrandPlace::TitleRow => (title.child(brand(th)), None),
        BrandPlace::Header => (
            title,
            Some(
                row()
                    .key("sidebar-brand")
                    .window_drag()
                    .w_full()
                    .h(BRAND_HEADER)
                    .px(space::X4)
                    .center_y()
                    .child(brand(th)),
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
                // Rows fade as they pass under the foot rather than cut mid-line.
                .clip_fade(0.0, 0.0, 0.0, space::X6)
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

/// The right pane with no room to dock: `Float` glass over the window, inset 8 pt from its right
/// and bottom edges and below the bar, over a scrim, gliding in. The scrim and the inset make it
/// read as a surface above the thread, never as the thread cut off at its edge. Mount it whether
/// or not `inner` is open, so the pane leaves with its glass intact. While open it is modal:
/// focus moves into it and stays there, the window behind ignores input, and Escape or a press
/// outside calls `dismiss`; focus then goes back where it was. `mounted` runs as its glass
/// mounts, opening or as the window narrows: admit it to the window's [`glass::BlurSlot`] there,
/// and draw it with [`glass::admitted`].
pub fn side_overlay<S: 'static>(
    th: &Theme,
    inner: Option<El>,
    dismiss: impl Fn(&mut S, &mut rune::Tx) + 'static,
    mounted: impl Fn(&mut S, &mut rune::Tx) + 'static,
) -> El {
    let scrim = inner.is_some().then(|| {
        el().key("side-overlay-scrim")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .fill(th.scrim)
            .motion(motion::FLOAT_IN)
            .transition(Transition::opacity())
    });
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
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .children(scrim)
        .child(
            el().key("side-overlay-slot")
                .pin(None, Some(OVERLAY_TOP), Some(space::X2), Some(space::X2))
                .children(pane),
        )
}

/// How far below the window's top a floating side pane starts: under the bar, with a gap, so the
/// bar (and the button that opened it) stays in view.
pub const OVERLAY_TOP: f32 = size::BAR + space::X2;

/// A tab of the right panel: its key (`panel-tab-{key}`), its name and its icon.
#[derive(Clone, Copy, Debug)]
pub struct PanelTab {
    pub key: &'static str,
    pub name: &'static str,
    pub icon: &'static rune::Icon,
}

/// The right panel's shell: a 48 pt head with its tabs and `actions` at the right, a hairline
/// below, then `body` filling the rest. The body scrolls itself (a diff is a virtual list), so the
/// shell only gives it the height. Tabs are what a caller mounts into it; the shell draws no
/// content of its own.
///
/// Build the strip with [`panel_tabs`] and dock the panel with [`side_pane`].
pub fn panel(th: &Theme, tabs: El, actions: Vec<El>, body: El) -> El {
    col()
        .key("panel")
        .w_full()
        .h_full()
        .child(
            row()
                .key("panel-head")
                .w_full()
                .h(size::BAR)
                .pl(space::X2)
                .pr(space::X2)
                .gap(space::X1)
                .center_y()
                .border_sides(glass::BOTTOM, th.line)
                .child(tabs.shrink().min_w(0.0))
                .child(el().grow(1.0))
                .children(actions),
        )
        .child(
            col()
                .key("panel-body")
                .w_full()
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .child(body.grow(1.0).min_h(0.0)),
        )
}

/// Below this panel width the strip names only the open tab; the others are icons with their
/// names as labels.
pub const PANEL_TABS_FULL: f32 = 520.0;

/// The panel's tab strip: one 28 pt tab per entry, `on` filled. With `compact`, only the open tab
/// shows its name. Each tab is keyed `panel-tab-{key}`; `wire` adds its press.
pub fn panel_tabs(
    th: &Theme,
    tabs: &[PanelTab],
    on: usize,
    compact: bool,
    wire: impl Fn(El, usize) -> El,
) -> El {
    let mut strip = row().key("panel-tabs").role("tablist").gap(space::X1).center_y();
    // Motion (A1): the lit pill is one shape that moves to the tab you pick (one id per strip).
    let lit = tabs.first().map(|t| format!("panel-tab-lit-{}", t.key));
    for (n, tab) in tabs.iter().enumerate() {
        let selected = n == on;
        let named = selected || !compact;
        let t = panel_tab_lit(
            th,
            format!("panel-tab-{}", tab.key),
            tab.name,
            tab.icon,
            selected,
            named,
            lit.as_deref(),
        );
        strip = strip.child(wire(t, n));
    }
    strip
}

/// One tab of a panel strip, keyed `key`: a 28 pt icon and `name` (shown when `named`), the open
/// one lit. [`panel_tabs`] draws the panel's; a tab's own tabs (a terminal's) use the same part,
/// so they read as one family.
pub fn panel_tab(
    th: &Theme,
    key: String,
    name: &str,
    i: &'static rune::Icon,
    selected: bool,
    named: bool,
) -> El {
    panel_tab_lit(th, key, name, i, selected, named, None)
}

/// [`panel_tab`] whose lit fill is a pill matched as `lit` across its strip: picking another tab
/// moves the pill there on `SNAP` (move, docs/DESIGN.md §20) instead of fading one out and another
/// in. Under Reduce Motion it fades, as nothing is matched.
fn panel_tab_lit(
    th: &Theme,
    key: String,
    name: &str,
    i: &'static rune::Icon,
    selected: bool,
    named: bool,
    lit: Option<&str>,
) -> El {
    let t = row()
        .key(key)
        .role("tab")
        .label(name.to_owned())
        .a11y_selected(selected)
        .focusable(true)
        .hit()
        .h(size::ICON_BUTTON)
        .min_w(size::ICON_BUTTON)
        .px(if named { space::X2 } else { 6.0 })
        .gap(space::X2)
        .center()
        .radius(radius::CONTROL);
    let t = match (selected, lit) {
        (true, Some(id)) => t.child(
            glass::lit(th, el())
                .key(format!("{id}-pill"))
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .radius(radius::CONTROL)
                .matched(id.to_owned())
                .matched_in_place()
                .matched_motion(motion::SNAP),
        ),
        (true, None) => glass::lit(th, t),
        (false, _) => motion::hover(t, th.hover),
    };
    let ink = if selected { th.ink } else { th.ink2 };
    let t = t.child(icon::icon(i, ink));
    if named {
        t.child(line(th, name, text::UI).color(ink).shrink().truncate())
    } else {
        t
    }
}

/// A section of a panel: a quiet sentence-case name over its rows, a hairline above all but the
/// first.
pub fn panel_section(th: &Theme, key: &str, name: &str, first: bool, rows: Vec<El>) -> El {
    let s = col()
        .key(key.to_owned())
        .w_full()
        .px(space::X2)
        .pt(space::X3)
        .pb(space::X2)
        .child(
            row()
                .w_full()
                .h(size::ROW - space::X1)
                .px(space::X2)
                .center_y()
                .child(line(th, name, text::UI).color(th.ink3)),
        )
        .children(rows);
    if first {
        s
    } else {
        s.border_sides(glass::TOP, th.line)
    }
}

/// A row of a panel section: an icon, the fact, and an optional trailing figure or detail.
pub fn panel_row(th: &Theme, glyph: &'static rune::Icon, fact: El, tail: Option<El>) -> El {
    row()
        .w_full()
        .min_h(size::ROW)
        .px(space::X2)
        .gap(space::X2)
        .center_y()
        .child(icon::icon(glyph, th.ink2))
        .child(fact.grow(1.0).shrink().min_w(0.0))
        .children(tail)
}
