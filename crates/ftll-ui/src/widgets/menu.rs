//! A context menu at a point: items that act on the state, separators, and headings.

use rune::tok::{radius, type_};
use rune::{Align, El, Side, Tx, col, row, text};

use crate::theme::Palette;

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

/// The menu `key`, opening `at`. Picking an item runs it and then `dismiss`; Escape or a press
/// outside only dismisses.
pub fn menu<S: 'static>(
    p: &Palette,
    key: &str,
    at: &MenuAt,
    entries: Vec<Entry<S>>,
    dismiss: fn(&mut S),
) -> El {
    let mut list = col()
        .key(key)
        .role("menu")
        .w(MENU_WIDTH)
        .padding(4.0)
        .gap(1.0)
        .radius(radius::MD)
        .fill(p.card)
        .border(1.0, p.border)
        .shadow(6.0, 18.0, p.shadow);
    list = match at {
        MenuAt::Point(x, y) => list.absolute(*x, *y),
        MenuAt::Below(anchor) => list.anchored_fit(anchor.clone(), Side::Bottom, Align::End, 4.0),
    };
    list = list.raise().modal(true, dismiss);
    for entry in entries {
        list = list.child(match entry {
            Entry::Item {
                key,
                label,
                hint,
                danger,
                keep_open,
                action,
            } => row()
                .key(key)
                .role("menuitem")
                .label(label.clone())
                .focusable(true)
                .w_full()
                .h(26.0)
                .px(8.0)
                .gap(8.0)
                .center_y()
                .radius(radius::SM)
                .hover_fill(p.hover)
                .on_press_tx(move |s: &mut S, tx: &mut Tx| {
                    action(s, tx);
                    if !keep_open {
                        dismiss(s);
                    }
                })
                .child(
                    text(label)
                        .font(type_::BODY)
                        .color(if danger { p.danger } else { p.text })
                        .grow(1.0)
                        .truncate(),
                )
                .children(hint.map(|hint| text(hint).font(type_::LABEL).color(p.muted).nowrap())),
            Entry::Separator => rune::el().w_full().h(1.0).my(3.0).fill(p.border),
            // Headings can explain something, so they wrap rather than cut a sentence short.
            Entry::Heading(title) => row()
                .w_full()
                .min_h(22.0)
                .px(8.0)
                .py(4.0)
                .center_y()
                .child(text(title).font(type_::LABEL).color(p.muted).w_full().wrap()),
        });
    }
    list
}
