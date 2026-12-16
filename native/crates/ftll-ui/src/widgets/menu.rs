//! A context menu at a point: items that act on the state, separators, and headings. It is the
//! `Float` glass, blurring what lies beneath while it is the window's one transient blur.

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
}

pub enum Entry<S> {
    Item {
        key: String,
        label: String,
        /// A shortcut shown on the right, such as `⌘⇧P`.
        hint: Option<String>,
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
            danger: false,
            keep_open: false,
            action: Box::new(action),
        }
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
    build(th, key, at, entries, dismiss, mounted, false)
}

pub(crate) fn sidebar_menu<S: 'static>(
    th: &Theme,
    key: &str,
    at: &MenuAt,
    entries: Vec<Entry<S>>,
    dismiss: fn(&mut S),
    mounted: fn(&mut S),
) -> El {
    build(th, key, at, entries, dismiss, mounted, true)
}

fn build<S: 'static>(
    th: &Theme,
    key: &str,
    at: &MenuAt,
    entries: Vec<Entry<S>>,
    dismiss: fn(&mut S),
    mounted: fn(&mut S),
    sidebar: bool,
) -> El {
    use ftll_design::theme::brand;
    let (width, padding, height, inset, gap, corner, label_style, hint_style) = if sidebar {
        (
            256.,
            6.,
            size::THREAD,
            11.,
            12.,
            5.,
            brand::geist(14., 450., 21.),
            brand::mono(12., 400., 18.),
        )
    } else {
        (
            MENU_WIDTH,
            space::X1 + 1.,
            size::ROW,
            space::X2,
            space::X2,
            radius::CONTROL,
            text::UI,
            text::FIGURE,
        )
    };
    let mut list = glass::menu(
        th,
        col()
            .key(key)
            .role("menu")
            .w(width)
            .padding(padding)
            .gap(if sidebar { 1. } else { 0. }),
    )
    .motion(motion::FLOAT_IN)
    .transition(motion::float_in(th))
    .transition_motion(motion::FLOAT_IN, motion::FLOAT_OUT)
    .on_mount(move |s: &mut S, _: &mut Tx| mounted(s));
    list = match at {
        MenuAt::Point(_, _) if sidebar => {
            list.anchored_fit("sidebar-menu-origin", Side::Right, Align::Start, 0.)
        }
        MenuAt::Below(anchor) if sidebar => {
            list.anchored_fit(anchor.clone(), Side::Right, Align::Start, space::X1)
        }
        MenuAt::Point(x, y) => list.absolute(*x, *y),
        MenuAt::Below(anchor) => list.anchored_fit(anchor.clone(), Side::Bottom, Align::End, space::X1),
    };
    list = list.raise().modal(true, dismiss);
    if sidebar {
        list = list.scroll(Default::default());
    }
    for entry in entries {
        list = list.child(match entry {
            Entry::Item {
                key,
                label,
                hint,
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
                    .gap(gap)
                    .center_y()
                    .radius(corner),
                th.hover,
            )
            .on_press_tx(move |s: &mut S, tx: &mut Tx| {
                action(s, tx);
                if !keep_open {
                    dismiss(s);
                }
            })
            .child(
                text::clipped(th, label, label_style)
                    .color(if danger { th.fail } else { th.ink })
                    .grow(1.0)
                    .shrink(),
            )
            .children(hint.map(|hint| text::line(th, hint, hint_style).color(th.ink3))),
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
    if sidebar && let MenuAt::Point(x, y) = at {
        return rune::el()
            .absolute(0., 0.)
            .child(
                rune::el()
                    .key("sidebar-menu-origin")
                    .size(1., 1.)
                    .absolute(*x, *y),
            )
            .child(list);
    }
    list
}
