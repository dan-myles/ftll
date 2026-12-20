//! A context menu at a point: items that act on the state, separators, and headings. It is the
//! `Float` glass, blurring what lies beneath while it is the window's one transient blur.

use crate::theme::font;
use rune::{Align, El, Side, Tx, col, row};

use crate::theme::parts::hairline;
use crate::theme::{Theme, glass, motion, radius, size, space, text};

pub const MENU_WIDTH: f32 = 220.0;

type Action<S> = Box<dyn Fn(&mut S, &mut Tx)>;

/// Where a menu opens.
#[derive(Debug, Clone, PartialEq)]
pub enum MenuAt {
    /// At a point in window coordinates, as a right-click gives.
    Point(f32, f32),
    /// Below the element with this key, as a menu button opens one.
    Below(String),
    Beside(&'static str),
}

pub enum Entry<S> {
    Item {
        key: String,
        label: String,
        /// A shortcut shown on the right, such as `⌘⇧P`.
        hint: Option<String>,
        glyph: Option<&'static rune::Icon>,
        danger: bool,
        /// The menu stays open after it runs, as for an item that opens a submenu.
        keep_open: bool,
        action: Action<S>,
    },
    Separator,
    Heading(String),
    /// An item that can't run yet: its label greyed, and why on a quiet line under it.
    Disabled {
        key: String,
        label: String,
        why: String,
    },
}

impl<S> Entry<S> {
    pub fn item(
        key: impl Into<String>,
        label: impl Into<String>,
        action: impl Fn(&mut S, &mut Tx) + 'static,
    ) -> Self {
        Entry::Item {
            key: key.into(),
            label: label.into(),
            hint: None,
            glyph: None,
            danger: false,
            keep_open: false,
            action: Box::new(action),
        }
    }

    pub fn glyph(mut self, icon: &'static rune::Icon) -> Self {
        if let Entry::Item { glyph, .. } = &mut self {
            *glyph = Some(icon);
        }
        self
    }

    pub fn hint(mut self, shortcut: &str) -> Self {
        if let Entry::Item { hint, .. } = &mut self {
            *hint = Some(shortcut.to_owned());
        }
        self
    }

    pub fn keep_open(mut self) -> Self {
        if let Entry::Item { keep_open, .. } = &mut self {
            *keep_open = true;
        }
        self
    }

    pub fn danger(mut self) -> Self {
        if let Entry::Item { danger, .. } = &mut self {
            *danger = true;
        }
        self
    }
}

/// The menu `key`, opening `at`, drawn with `th` (the theme its blur admission gives it).
/// Picking an item runs it and then `dismiss`; Escape or a press outside only dismisses.
/// `mounted` runs as its glass mounts: admit it to the window's blur there.
pub fn menu<S: 'static>(
    th: &Theme,
    key: &str,
    at: &MenuAt,
    entries: Vec<Entry<S>>,
    dismiss: fn(&mut S),
    mounted: fn(&mut S),
) -> El {
    let panel = col().key(key).w(MENU_WIDTH).padding(space::X1 + 1.);
    let list = menu_panel(th, panel, at, dismiss, mounted);
    fill(th, list, entries, dismiss, Style::Standard)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Style {
    Standard,
    Thread,
    Project,
    Older,
}

pub(crate) fn sidebar_menu<S: 'static>(
    th: &Theme,
    at: &MenuAt,
    entries: Vec<Entry<S>>,
    style: Style,
    window: (f32, f32),
    dismiss: fn(&mut S),
    mounted: fn(&mut S),
) -> El {
    let (width, pad, gap) = match style {
        Style::Older => (276., 12., 5.),
        Style::Project => (253., 6., 1.),
        Style::Thread | Style::Standard => (256., 6., 1.),
    };
    let panel = col().key(crate::appearance::MENU_GLASS).w(width).padding(pad);
    let list = col()
        .key(if matches!(style, Style::Project) {
            "project-actions"
        } else {
            "thread-actions"
        })
        .shrink()
        .min_h(0.)
        .w_full()
        .gap(gap)
        .max_h((window.1 - 2. * pad - space::X4).max(size::ROW))
        .scroll(rune::ScrollSpec { stick_bottom: false });
    menu_panel(th, panel, at, dismiss, mounted).child(fill(th, list, entries, dismiss, style))
}

fn fill<S: 'static>(
    th: &Theme,
    mut list: El,
    entries: Vec<Entry<S>>,
    dismiss: fn(&mut S),
    style: Style,
) -> El {
    use ftll_design::theme::brand::{self, geist, palette};
    let (height, inset, rounding, label_style, hover) = match style {
        Style::Standard => (size::ROW, space::X2, radius::CONTROL, text::UI, th.hover),
        Style::Thread | Style::Project => (34., 11., radius::EXCERPT, text::SCRIPT_MENU, palette(th).input),
        Style::Older => (
            43.,
            12.,
            brand::RADIUS_CARD,
            geist(15., 480., 23.),
            palette(th).input,
        ),
    };
    for entry in entries {
        list = list.child(match entry {
            Entry::Item {
                key,
                label,
                hint,
                glyph,
                danger,
                keep_open,
                action,
            } => motion::hover(
                row()
                    .key(key)
                    .role("menuitem")
                    .label(label.clone())
                    .focusable(true)
                    .hit()
                    .w_full()
                    .h(height)
                    .px(inset)
                    .gap(if style == Style::Standard { space::X2 } else { 12. })
                    .center_y()
                    .radius(rounding),
                hover,
            )
            .on_press_tx(move |s: &mut S, tx: &mut Tx| {
                action(s, tx);
                if !keep_open {
                    dismiss(s);
                }
            })
            .children(glyph.map(|i| rune::icon(i, crate::theme::icon::QUERY).color(th.ink2)))
            .child(
                text::clipped(th, label, label_style)
                    .color(if danger { th.fail } else { th.ink })
                    .grow(1.0)
                    .shrink(),
            )
            .children(hint.map(|hint| {
                text::line(
                    th,
                    hint,
                    if style == Style::Standard {
                        text::FIGURE
                    } else {
                        font::CAPTION
                    },
                )
                .color(th.ink3)
            })),
            Entry::Separator if style != Style::Standard => hairline(th),
            Entry::Disabled { key, label, why } if style == Style::Older => col()
                .key(key)
                .role("menuitem")
                .label(format!("{label}. {why}"))
                .disabled(true)
                .w_full()
                .padding(10.)
                .gap(5.)
                .child(text::line(th, label, geist(14., 400., 21.)).color(th.ink2))
                .child(text::para(th, why, font::CAPTION).color(th.ink2).w_full()),
            Entry::Separator => col().w_full().py(space::X1).child(hairline(th)),
            Entry::Disabled { key, label, why } => col()
                .key(key)
                .role("menuitem")
                .label(format!("{label}, unavailable: {why}"))
                .disabled(true)
                .w_full()
                .min_h(size::ROW)
                .px(space::X2)
                .py(space::X1 + 2.0)
                .gap(2.0)
                .child(text::line(th, label, text::UI).color(th.ink2))
                .child(text::para(th, why, text::FIGURE).color(th.ink3).w_full()),
            // Headings can explain something, so they wrap rather than cut a sentence short.
            Entry::Heading(title) => row()
                .w_full()
                .min_h(size::ROW - space::X1)
                .px(space::X2)
                .py(space::X1)
                .center_y()
                .child(text::para(th, title, text::UI).color(th.ink3).w_full()),
        });
    }
    list
}

pub(crate) fn menu_panel<S: 'static>(
    th: &Theme,
    panel: El,
    at: &MenuAt,
    dismiss: fn(&mut S),
    mounted: fn(&mut S),
) -> El {
    let mut list = glass::menu(th, panel.role("menu"))
        .motion(motion::FLOAT_IN)
        .transition(motion::float_in(th))
        .transition_motion(motion::FLOAT_IN, motion::FLOAT_OUT)
        .on_mount(move |s: &mut S, _: &mut Tx| mounted(s));
    list = match at {
        MenuAt::Point(x, y) => list.absolute(*x, *y),
        MenuAt::Beside(anchor) => list.anchored_fit(*anchor, Side::Right, Align::Start, 0.),
        MenuAt::Below(anchor) => list.anchored_fit(anchor.clone(), Side::Bottom, Align::End, space::X1),
    };
    list.raise().modal(true, dismiss)
}
