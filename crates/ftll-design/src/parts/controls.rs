use rune::{Color, El, el, row};

use super::{Glyph, Look, glyph, glyph_sized, live_mark, live_mark_in, mark};
use crate::theme::{
    self, Status, Theme, glass, motion, over, radius, size, space,
    text::{self, line},
    tint,
};

/// What a button does on its surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tone {
    /// The one filled button on a surface: white on dark, near-black on light.
    Action,
    /// Answers something that waits on the commander. At most one on a screen.
    Signal,
    /// The select fill with a rim.
    Plain,
    /// No fill, `ink2`.
    Quiet,
}

/// The keys a button or cap shows: `Return`, `Shift Return`, or text such as `esc` or `⌘ 2`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Keys {
    Return,
    ShiftReturn,
    CmdReturn,
    Text(&'static str),
}

fn keys_row(th: &Theme, k: Keys, c: Color) -> El {
    let cap = |g| glyph_sized(g, c, 13.0);
    match k {
        Keys::Return => row().center_y().child(cap(Glyph::Return)),
        Keys::ShiftReturn => row()
            .gap(1.0)
            .center_y()
            .child(cap(Glyph::Shift))
            .child(cap(Glyph::Return)),
        Keys::CmdReturn => row()
            .gap(1.0)
            .center_y()
            .child(line(th, "⌘", text::UI).color(c))
            .child(cap(Glyph::Return)),
        Keys::Text(t) => row().center_y().child(line(th, t, text::UI).color(c)),
    }
}

/// A 30 pt button: `UI_STRONG`, 12 pt in, its key drawn inside it at 55% of the label colour.
#[derive(Clone, Debug)]
pub struct Button {
    label: String,
    tone: Tone,
    keys: Option<Keys>,
    look: Look,
}

impl Button {
    pub fn new(label: impl Into<String>) -> Button {
        Button {
            label: label.into(),
            tone: Tone::Plain,
            keys: None,
            look: Look::Rest,
        }
    }

    pub fn tone(mut self, tone: Tone) -> Button {
        self.tone = tone;
        self
    }

    pub fn keys(mut self, keys: Keys) -> Button {
        self.keys = Some(keys);
        self
    }

    pub fn look(mut self, look: Look) -> Button {
        self.look = look;
        self
    }

    pub fn build(self, th: &Theme) -> El {
        let (fill, ink) = match self.tone {
            Tone::Action => (th.action, th.on_action),
            Tone::Signal => (th.signal, th.on_signal),
            Tone::Plain => (th.select, th.ink),
            Tone::Quiet => (Color::TRANSPARENT, th.ink2),
        };
        let filled = matches!(self.tone, Tone::Action | Tone::Signal);
        let busy = self.look == Look::Busy;
        let label_ink = if busy { Color::TRANSPARENT } else { ink };
        let mut b = row()
            .key(format!("button-{}", self.label))
            .role("button")
            .label(self.label.clone())
            .focusable(self.look != Look::Disabled)
            .hit()
            .min_h(size::CONTROL)
            .px(space::X3)
            .gap(space::X2)
            .center()
            .radius(radius::CONTROL)
            .continuous_corners()
            .fill(fill);
        b = match self.tone {
            Tone::Plain => glass::raised(th, b),
            _ => b,
        };
        b = match (self.look, filled) {
            (Look::Rest, true) => motion::brighten(b),
            (Look::Rest, false) => motion::hover(
                b,
                if self.tone == Tone::Plain {
                    over(th.hover, th.select)
                } else {
                    th.hover
                },
            ),
            (Look::Hover, true) => b.brightness(1.08),
            (Look::Hover, false) => b.fill(over(th.hover, fill)),
            (Look::Pressed, _) => b.fill(over(th.press, fill)).scale(motion::PRESS_SCALE),
            (Look::Focus, _) => theme::focus_ring(th, b),
            (Look::Disabled, _) => b.opacity(0.4).disabled(true),
            (Look::Busy, _) => b.busy(true),
        };
        if self.look == Look::Rest {
            b = motion::press(b);
        }
        b = b.child(line(th, self.label, text::UI_STRONG).color(label_ink));
        if let Some(k) = self.keys {
            b = b.child(keys_row(
                th,
                k,
                label_ink.alpha(label_ink.a * tint::KEYS_IN_LABEL),
            ));
        }
        if busy {
            b = b.child(
                row()
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .center()
                    .child(live_mark_in(th, Status::Running, ink)),
            );
        }
        b
    }
}

/// A key hint on its own: a 20 pt cap with the select fill and a rim.
pub fn key_cap(th: &Theme, k: Keys) -> El {
    glass::raised(
        th,
        row()
            .min_h(size::KEY_CAP)
            .min_w(size::KEY_CAP)
            .px(5.0)
            .center()
            .radius(radius::CHIP)
            .continuous_corners()
            .child(keys_row(th, k, th.ink2)),
    )
}

/// A quiet fact about a thing: a project, a machine, a branch. Mono for paths and refs.
pub fn chip(th: &Theme, icon: Option<Glyph>, label: &str, mono: bool, look: Look) -> El {
    let mut c = row()
        .key(format!("chip-{label}"))
        .min_h(size::CHIP)
        .px(space::X2)
        .gap(6.0)
        .center()
        .radius(radius::CHIP + 1.0)
        .continuous_corners()
        .fill(if look == Look::Hover {
            over(th.hover, th.select)
        } else {
            th.select
        });
    if let Some(i) = icon {
        c = c.child(glyph_sized(i, th.ink3, 12.0));
    }
    c.child(line(th, label, if mono { text::CODE } else { text::UI }).color(th.ink2))
}

/// A chip that opens something: it washes under the pointer.
pub fn link_chip(th: &Theme, icon: Option<Glyph>, label: &str, mono: bool) -> El {
    motion::hover(
        chip(th, icon, label, mono, Look::Rest).hit().role("link"),
        over(th.hover, th.select),
    )
}

/// The bar's one state pill: waiting, running or failed.
pub fn state_pill(th: &Theme, s: Status, label: &str) -> El {
    row()
        .key("state-pill")
        .min_h(size::PILL)
        .pl(space::X2 + 2.0)
        .pr(space::X3)
        .gap(space::X2)
        .center()
        .radius(radius::round(size::PILL))
        .fill(th.status(s).alpha(tint::WASH))
        .child(live_mark(th, s))
        .child(line(th, label, text::UI_STRONG).color(th.ink))
}

/// How many wait on the commander, in the sidebar.
pub fn count_pill(th: &Theme, n: usize) -> El {
    let h = 18.0;
    row()
        .key("count-pill")
        .min_h(h)
        .min_w(h)
        .px(5.0)
        .center()
        .radius(radius::round(h))
        .fill(th.signal)
        .child(line(th, n.to_string(), text::COUNT).color(th.on_signal))
}

/// A segmented control: a `well` trough with a lit thumb that slides between positions on
/// `SNAP`. `hover` and `focus` force those looks on one segment.
pub fn tabs(
    th: &Theme,
    key: &str,
    names: &[&str],
    on: usize,
    hover: Option<usize>,
    focus: Option<usize>,
) -> El {
    let inset = 3.0;
    let trough = glass::well(th, row(), radius::CONTROL + inset);
    trough
        .key(key.to_string())
        .min_h(size::CONTROL + 2.0 * inset)
        .padding(inset)
        .gap(2.0)
        .center_y()
        .role("tablist")
        .children(names.iter().enumerate().map(|(i, n)| {
            let selected = i == on;
            let mut s = row()
                .key(format!("{key}-{n}"))
                .role("tab")
                .label(*n)
                .focusable(true)
                .hit()
                .min_h(size::CONTROL)
                .px(space::X3)
                .center()
                .radius(radius::CONTROL)
                .continuous_corners();
            if hover == Some(i) && !selected {
                s = s.fill(th.hover);
            } else if !selected {
                s = motion::hover(s, th.hover);
            }
            if focus == Some(i) {
                s = theme::focus_ring(th, s);
            }
            if selected {
                let thumb = glass::lit(
                    th,
                    el().key(format!("{key}-thumb"))
                        .matched(format!("{key}-thumb"))
                        .matched_in_place()
                        .motion(motion::SNAP)
                        .absolute(0.0, 0.0)
                        .w_full()
                        .h_full()
                        .radius(radius::CONTROL)
                        .continuous_corners(),
                );
                s = s.child(thumb);
            }
            s.child(
                line(th, *n, if selected { text::UI_STRONG } else { text::UI }).color(if selected {
                    th.ink
                } else {
                    th.ink2
                }),
            )
        }))
}

/// Which of `names` fit in `width` points beside a More tab: `shown` in order, the selected one
/// always among them, and `hidden`, which More opens. When even the selected tab and More don't
/// fit, `shown` is empty and More alone stands for every tab, labelled with the selected one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TabFit {
    pub shown: Vec<usize>,
    pub hidden: Vec<usize>,
}

const TROUGH: f32 = 6.0;

fn tab_width(th: &Theme, name: &str) -> f32 {
    rune::text::measure(name, &[], th.text(text::UI_STRONG), None).0 + 2.0 * space::X3 + 2.0
}

fn more_width(th: &Theme, name: &str) -> f32 {
    tab_width(th, name) + size::GLYPH + space::X1
}

/// Fits tabs into `width`; see [`TabFit`].
pub fn tab_fit(th: &Theme, names: &[&str], on: usize, width: f32) -> TabFit {
    let all: Vec<usize> = (0..names.len()).collect();
    if names.iter().map(|n| tab_width(th, n)).sum::<f32>() + TROUGH <= width {
        return TabFit {
            shown: all,
            hidden: Vec::new(),
        };
    }
    let selected = names.get(on).map_or(0.0, |n| tab_width(th, n));
    let mut used = TROUGH + more_width(th, "More");
    if used + selected > width {
        return TabFit {
            shown: Vec::new(),
            hidden: all,
        };
    }
    used += selected;
    let mut shown = Vec::new();
    for (i, n) in names.iter().enumerate() {
        if i == on {
            shown.push(i);
            continue;
        }
        let w = tab_width(th, n);
        if used + w > width {
            break;
        }
        used += w;
        shown.push(i);
    }
    if !shown.contains(&on) {
        shown.push(on);
    }
    let hidden = all.into_iter().filter(|i| !shown.contains(i)).collect();
    TabFit { shown, hidden }
}

/// Tabs in at most `width` points, as [`tab_fit`] fits them, with a More tab for the rest.
/// `more` dresses that tab, given the hidden indices: the host adds its press and the menu
/// it opens.
pub fn tabs_within(
    th: &Theme,
    key: &str,
    names: &[&str],
    on: usize,
    width: f32,
    more: impl FnOnce(El, &[usize]) -> El,
) -> El {
    let fit = tab_fit(th, names, on, width);
    if fit.hidden.is_empty() {
        return tabs(th, key, names, on, None, None);
    }
    let visible: Vec<&str> = fit.shown.iter().map(|&i| names[i]).collect();
    let selected = fit.shown.iter().position(|&i| i == on).unwrap_or(0);
    let (label, ink) = if fit.shown.is_empty() {
        (names.get(on).copied().unwrap_or("More"), th.ink)
    } else {
        ("More", th.ink2)
    };
    let more_tab = row()
        .key(format!("{key}-more"))
        .role("button")
        .label(label)
        .expanded(false)
        .focusable(true)
        .hit()
        .min_h(size::CONTROL)
        .px(space::X3)
        .gap(space::X1)
        .center()
        .radius(radius::CONTROL)
        .continuous_corners()
        .child(line(th, label, text::UI).color(ink))
        .child(glyph_sized(Glyph::Down, th.ink3, size::MARK));
    let more_tab = more(more_tab, &fit.hidden);
    if fit.shown.is_empty() {
        let inset = 3.0;
        return glass::well(th, row(), radius::CONTROL + inset)
            .key(key.to_string())
            .padding(inset)
            .child(more_tab);
    }
    tabs(th, key, &visible, selected, None, None).child(more_tab)
}

/// What a field shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FieldState {
    #[default]
    Empty,
    Filled,
    Focus,
    Invalid,
}

/// A 36 pt field in a `well`, as a still: placeholder or value, the focus ring, or the `fail`
/// ring with its reason below. The editable field is the kit's `TextInput` through
/// [`crate::kit::kit`], which draws the same box.
pub fn field(th: &Theme, label: &str, placeholder: &str, value: &str, state: FieldState, error: &str) -> El {
    let shown = if value.is_empty() {
        line(th, placeholder, text::UI).color(th.ink3)
    } else {
        line(th, value, text::UI).color(th.ink)
    };
    let mut b = glass::well(th, row(), radius::CONTROL)
        .key(format!("field-{label}"))
        .role("textbox")
        .label(label.to_string())
        .w_full()
        .min_h(size::FIELD)
        .px(space::X3)
        .center_y()
        .child(shown);
    if state == FieldState::Focus {
        b = b.child(el().w(1.5).h(18.0).fill(th.ink));
        b = theme::focus_ring(th, b);
    }
    if state == FieldState::Invalid {
        b = b.outline(2.0, 2.0, th.fail.alpha(tint::INVALID));
    }
    let mut c = rune::col()
        .w_full()
        .gap(6.0)
        .child(line(th, label, text::UI_STRONG).color(th.ink))
        .child(b);
    if state == FieldState::Invalid {
        c = c.child(line(th, error, text::UI).color(th.fail));
    }
    c
}

/// The search field at the top of the sidebar, with its bound shortcut.
pub fn search_field(th: &Theme) -> El {
    glass::well(th, row(), radius::CONTROL)
        .key("search")
        .role("button")
        .label("Search or run")
        .hit()
        .w_full()
        .min_h(size::CONTROL)
        .px(space::X2 + 2.0)
        .gap(space::X2)
        .center_y()
        .child(glyph(Glyph::Search, th.ink3))
        .child(line(th, "Search or run", text::UI).color(th.ink3).grow(1.0))
        .child(line(th, "⌘K", text::UI).color(th.ink3))
}

/// A picker in the composer: a quiet 26 pt chip with a chevron.
pub fn picker(th: &Theme, label: &str) -> El {
    motion::hover(
        row()
            .key(format!("picker-{label}"))
            .role("button")
            .label(label.to_string())
            .hit()
            .min_h(size::PILL)
            .px(space::X2)
            .gap(space::X1)
            .center()
            .radius(radius::CHIP + 1.0)
            .continuous_corners(),
        th.hover,
    )
    .child(line(th, label, text::UI).color(th.ink2))
    .child(glyph_sized(Glyph::Down, th.ink3, 10.0))
}

/// The composer's round send button: an arrow to send, a square to stop.
pub fn send_button(th: &Theme, running: bool, disabled: bool) -> El {
    let b = row()
        .key("send")
        .role("button")
        .label(if running { "Stop" } else { "Send" })
        .hit()
        .size(size::SEND, size::SEND)
        .center()
        .radius(radius::round(size::SEND))
        .fill(th.action)
        .child(glyph(if running { Glyph::Stop } else { Glyph::Up }, th.on_action));
    if disabled {
        b.opacity(0.4).disabled(true)
    } else {
        motion::press_to(motion::brighten(b), motion::SEND_PRESS_SCALE)
    }
}

/// A mark with a label, for legends and lists.
pub fn marked(th: &Theme, s: Status, label: &str) -> El {
    row()
        .gap(space::X2 + 2.0)
        .center_y()
        .child(mark(th, s))
        .child(line(th, label, text::UI).color(th.ink))
}
