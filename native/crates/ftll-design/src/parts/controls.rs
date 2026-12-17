use rune::{Color, El, el, row};

use super::{Glyph, Look, ellipsis, glyph, glyph_sized, label, mark};
use crate::theme::{
    self, Status, Theme, glass, icon, motion, over, radius, size, space,
    text::{self, line},
    tint,
};

/// What a button does on its surface. Amber never fills a button.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tone {
    /// The one filled action on a surface, in reverse video.
    Primary,
    /// A hairline around the label.
    Secondary,
    /// Text only, `ink2`.
    Quiet,
    /// An action that destroys data: a hairline key with its label in the muted `fail` red, never
    /// filled, so it doesn't invite the click (O2).
    Destructive,
}

/// The keys a button or cap shows: `Return`, `Shift Return`, or text such as `esc` or `⌘2`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Keys {
    Return,
    ShiftReturn,
    CmdReturn,
    Text(&'static str),
}

fn keys_row(th: &Theme, k: Keys, c: Color) -> El {
    let cap = |g| glyph_sized(g, c, icon::KEY);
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
            .child(line(th, "⌘", text::FIGURE).color(c))
            .child(cap(Glyph::Return)),
        Keys::Text(t) => row().center_y().child(line(th, t, text::FIGURE).color(c)),
    }
}

/// A button: `UI_STRONG`, its key drawn inside it at 60% of the label colour. 30 pt, or 38 pt
/// [`Button::large`] for onboarding and dialogs.
#[derive(Clone, Debug)]
pub struct Button {
    label: String,
    tone: Tone,
    keys: Option<Keys>,
    look: Look,
    large: bool,
    arrow: bool,
}

impl Button {
    pub fn new(label: impl Into<String>) -> Button {
        Button {
            label: label.into(),
            tone: Tone::Secondary,
            keys: None,
            look: Look::Rest,
            large: false,
            arrow: false,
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

    pub fn large(mut self) -> Button {
        self.large = true;
        self
    }

    /// An arrow after the label: only on the one action that moves you forward.
    pub fn arrow(mut self) -> Button {
        self.arrow = true;
        self
    }

    pub fn build(self, th: &Theme) -> El {
        let style = if self.large {
            text::READ_STRONG
        } else {
            text::UI_STRONG
        };
        self.styled(th, style)
    }

    /// Paper's 30 and 40 pt actions use a medium label and a transparent hairline key.
    pub fn build_paper(self, th: &Theme) -> El {
        let large = self.large;
        let tone = self.tone;
        let style = theme::brand::geist(if large { 14. } else { 13. }, 500., 20.);
        let button = self
            .styled(th, style)
            .min_h(if large { 40. } else { 30. })
            .px(if large { 18. } else { 12. })
            .gap(10.)
            .radius(theme::brand::RADIUS_CARD);
        if tone == Tone::Secondary {
            button
                .border(1., theme::brand::palette(th).input)
                .fill(Color::TRANSPARENT)
        } else {
            button
        }
    }

    fn styled(self, th: &Theme, style: rune::TextStyle) -> El {
        let h = if self.large {
            size::CONTROL_LG
        } else {
            size::CONTROL
        };
        let (fill, ink) = match self.tone {
            Tone::Primary => (th.action, th.on_action),
            Tone::Secondary => (th.raised, th.ink),
            Tone::Quiet => (Color::TRANSPARENT, th.ink2),
            Tone::Destructive => (th.raised, th.fail),
        };
        let busy = self.look == Look::Busy;
        let label_ink = if busy { Color::TRANSPARENT } else { ink };
        let mut b = row()
            .key(format!("button-{}", self.label))
            .role("button")
            .label(self.label.clone())
            .focusable(self.look != Look::Disabled)
            .hit()
            .min_h(h)
            .px(if self.large { space::X5 } else { space::X3 + 2.0 })
            .gap(space::X2)
            .center()
            .radius(radius::CONTROL)
            .fill(fill);
        // Motion (A1): every tone keeps its 1 pt border, transparent where it isn't drawn, so a
        // button changing tone (Log opening reads as pressed) changes a colour, which springs,
        // never the border's width, which steps.
        b = if self.tone == Tone::Secondary {
            // The key can start with no edge at all. Fade in a tint of the ink over
            // its fill so the edge follows the fill as the button changes tone.
            let edge = if th.dark {
                th.ink3.alpha(tint::BUTTON_EDGE)
            } else {
                th.line_strong
            };
            b.radius(radius::PIXEL).border(1.0, edge)
        } else if self.tone == Tone::Destructive {
            b.radius(radius::PIXEL).border(1.0, th.fail)
        } else {
            b.border(1.0, Color::TRANSPARENT)
        };
        let primary = self.tone == Tone::Primary;
        b = match (self.look, primary) {
            (Look::Rest, true) => motion::brighten(th, b),
            (Look::Rest, false) => motion::hover(b, over(th.hover, fill)),
            (Look::Hover, true) => b.brightness(if th.dark {
                tint::PRIMARY_HOVER_DARK
            } else {
                tint::PRIMARY_HOVER_LIGHT
            }),
            (Look::Hover, false) => b.fill(over(th.hover, fill)),
            (Look::Pressed, _) => b.fill(over(th.press, fill)).scale(motion::PRESS_SCALE),
            (Look::Focus, _) => theme::focus_ring(th, b),
            (Look::Disabled, _) => b.opacity(0.4).disabled(true),
            (Look::Busy, _) => b.busy(true),
        };
        if self.look == Look::Rest {
            b = motion::press(b);
        }
        b = b.child(line(th, self.label, style).color(label_ink));
        if let Some(k) = self.keys {
            b = b.child(keys_row(
                th,
                k,
                label_ink.alpha(label_ink.a * tint::KEYS_IN_LABEL),
            ));
        }
        if self.arrow {
            b = b.child(glyph(Glyph::Arrow, label_ink));
        }
        if busy {
            b = b.child(
                row()
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .center()
                    .child(ellipsis(ink).label(th.word("working"))),
            );
        }
        b
    }
}

/// A key hint on its own: mono `FIGURE`, a `line_strong` hairline, no fill. Only for keys that
/// are bound.
pub fn key_cap(th: &Theme, k: Keys) -> El {
    row()
        .min_h(size::KEY_CAP)
        .min_w(size::KEY_CAP)
        .px(5.0)
        .center()
        .radius(radius::CHIP)
        .border(1.0, th.line_strong)
        .child(keys_row(th, k, th.ink2))
}

/// [`key_cap`] for keys the user chose, such as a rebound `⇧⌘K`.
pub fn key_cap_label(th: &Theme, label: &str) -> El {
    row()
        .min_h(size::KEY_CAP)
        .min_w(size::KEY_CAP)
        .px(5.0)
        .center()
        .radius(radius::CHIP)
        .border(1.0, th.line_strong)
        .child(line(th, label, text::FIGURE).color(th.ink2))
}

/// A quiet fact about a thing: a project, a machine, a branch. A hairline, no fill; mono for
/// paths and refs.
pub fn chip(th: &Theme, label: &str, mono: bool, look: Look) -> El {
    let c = row()
        .key(format!("chip-{label}"))
        .min_h(size::CHIP)
        .px(space::X2)
        .center()
        .radius(radius::CHIP)
        .border(1.0, th.line);
    let c = if look == Look::Hover { c.fill(th.hover) } else { c };
    c.child(line(th, label, if mono { text::CODE } else { text::UI }).color(th.ink2))
}

/// A chip that opens something: it washes under the pointer.
pub fn link_chip(th: &Theme, label: &str, mono: bool) -> El {
    motion::hover(chip(th, label, mono, Look::Rest).hit().role("link"), th.hover)
}

/// A state in the label voice: the pixel mark and a mono label, coloured only for waiting,
/// running and failed. The bar's one state.
pub fn state(th: &Theme, s: Status, text: &str) -> El {
    state_at(th, s, text, crate::theme::motion::DECODE_STEPS)
}

/// [`state`] with its label `step` of the way through a decode.
pub fn state_at(th: &Theme, s: Status, text: &str, step: u32) -> El {
    let c = match s {
        Status::Waiting | Status::Running | Status::Failed => th.status(s),
        _ => th.ink3,
    };
    row()
        .key("state")
        .gap(space::X2)
        .center_y()
        .child(mark(th, s))
        .child(label(th, motion::decoded(text, motion::decode_step(th, step)), c))
}

/// How many wait on you, in the sidebar: an amber mono figure, no pill.
pub fn count(th: &Theme, n: usize) -> El {
    line(th, n.to_string(), text::FIGURE)
        .key("count")
        .color(th.signal)
}

/// Let the active rule travel between tabs whose widths follow their labels.
pub fn selected_rule(key: &'static str, ink: Color) -> El {
    el().key(key)
        .pin(Some(0.), None, Some(0.), Some(0.))
        .h(2.)
        .fill(ink)
        .matched(key)
        // Across a whole tab strip the first spring step can carry the
        // rule past its own edge. Ease into the trip from the old tab.
        .matched_motion(rune::Curve::tween(
            motion::SNAP.duration,
            rune::Easing::EASE_IN_OUT,
        ))
}

/// View tabs: underlined. The selected one in `ink` with a 2 pt `ink` rule that springs between
/// tabs on `SNAP`; the rest `ink2`. `hover` and `focus` force those looks on one tab.
pub fn tabs(
    th: &Theme,
    key: &str,
    names: &[&str],
    on: usize,
    hover: Option<usize>,
    focus: Option<usize>,
) -> El {
    let shown: Vec<usize> = (0..names.len()).collect();
    row()
        .key(key.to_string())
        .h(size::BAR)
        .gap(space::X5)
        .role("tablist")
        .children(tab_rule(th, key, names, &shown, on))
        .children(
            names
                .iter()
                .enumerate()
                .map(|(i, n)| tab(th, key, i, n, i == on, hover == Some(i), focus == Some(i))),
        )
}

/// A tab's width: its name in bold, whether or not it's selected, so picking a tab doesn't move
/// its neighbours.
fn tab_name_width(th: &Theme, name: &str) -> f32 {
    rune::text::measure(name, &[], th.text(text::UI_STRONG), None).0
}

/// Motion (A1): the selected tab's rule, one element under the strip that springs to the tab you
/// pick on `SNAP` (not a hand-over between tabs). `shown` are the tabs drawn, in order.
fn tab_rule(th: &Theme, key: &str, names: &[&str], shown: &[usize], on: usize) -> Option<El> {
    let at = shown.iter().position(|&i| i == on)?;
    let x: f32 = shown[..at]
        .iter()
        .map(|&i| tab_name_width(th, names[i]) + space::X5)
        .sum();
    Some(
        el().key(format!("{key}-rule"))
            .absolute(x, size::BAR - 2.0)
            .size(tab_name_width(th, names[on]), 2.0)
            .fill(th.ink)
            .motion(motion::SNAP),
    )
}

fn tab(th: &Theme, key: &str, _i: usize, n: &str, selected: bool, hover: bool, focus: bool) -> El {
    let ink = if selected || hover { th.ink } else { th.ink2 };
    let name = row()
        .radius(radius::CHIP)
        .w_full()
        .justify_center()
        .child(line(th, n, if selected { text::UI_STRONG } else { text::UI }).color(ink));
    // The forced focus look rings the name, not the whole column with its rule.
    let name = if focus { theme::focus_ring(th, name) } else { name };
    rune::col()
        .key(format!("{key}-{n}"))
        .role("tab")
        .label(n.to_string())
        .focusable(true)
        .hit()
        .w(tab_name_width(th, n))
        .h_full()
        .justify_end()
        .gap(space::X3 - 1.0)
        .child(name)
        // Room for the rule, which the strip draws (`tab_rule`).
        .child(el().w_full().h(2.0))
}

/// A recessed track with a raised tile sliding under the current choice.
pub fn segmented(th: &Theme, key: &str, names: &[&str], on: usize) -> El {
    segments(th, key, names, on, |_, seg| seg)
}

/// [`segmented`] whose segments pick: a press on segment `i` calls `pick(state, i)`.
pub fn segmented_on<S: 'static>(
    th: &Theme,
    key: &str,
    names: &[&str],
    on: usize,
    pick: fn(&mut S, usize),
) -> El {
    segments(th, key, names, on, move |i, seg| {
        seg.on_press(move |s: &mut S| pick(s, i))
    })
}

/// [`segmented_on`] with a closure: what a schema-driven settings row needs, where the key of
/// the setting rides along.
pub fn segmented_with<S: 'static>(
    th: &Theme,
    key: &str,
    names: &[&str],
    on: usize,
    pick: impl Fn(&mut S, usize) + Clone + 'static,
) -> El {
    segments(th, key, names, on, move |i, seg| {
        let pick = pick.clone();
        seg.on_press(move |s: &mut S| pick(s, i))
    })
}

fn segments(th: &Theme, key: &str, names: &[&str], on: usize, decorate: impl Fn(usize, El) -> El) -> El {
    let h = size::CONTROL;
    let inner = h - 4.0;
    // Each segment is as wide as its name in bold, so picking one never resizes the others.
    let widths: Vec<f32> = names
        .iter()
        .map(|n| rune::text::measure(n, &[], th.text(text::UI_STRONG), None).0 + 2.0 * space::X3)
        .collect();
    // Motion (A1): the selection is one tile under the segments that slides to the one you pick:
    // one element moving on SNAP, not a hand-over between segments.
    let lit = widths.get(on).map(|w| {
        let x = 2.0 + widths[..on].iter().map(|w| w + 2.0).sum::<f32>();
        el().key(format!("{key}-lit"))
            .absolute(x, 2.0)
            .size(*w, inner)
            .radius(radius::CHIP)
            .fill(th.raised)
            .border(1.0, th.line_strong)
            .motion(motion::SNAP)
    });
    row()
        .key(key.to_string())
        .role("radiogroup")
        .h(h)
        .padding(2.0)
        .gap(2.0)
        .radius(radius::CONTROL)
        .fill(th.well)
        .children(lit)
        .children(names.iter().enumerate().map(|(i, n)| {
            let sel = i == on;
            let s = row()
                .key(format!("{key}-{n}"))
                .role("radio")
                .label(n.to_string())
                .checked(sel)
                .focusable(true)
                .hit()
                .w(widths[i])
                .h_full()
                .center()
                .radius(radius::CHIP);
            let s = if sel { s } else { motion::hover(s, th.hover) };
            decorate(
                i,
                s.child(
                    line(th, *n, if sel { text::UI_STRONG } else { text::UI }).color(if sel {
                        th.ink
                    } else {
                        th.ink2
                    }),
                ),
            )
        }))
}

/// An on and off switch, drawn as a hardware slide: a square track with a square knob. On, the
/// track takes the action colour; off, it is a recess with a firm edge.
pub fn switch(th: &Theme, key: &str, on: bool) -> El {
    switch_after(th, key, on, 0.0)
}

/// [`switch`] whose change waits `delay` seconds: then the track and knob take their colours at
/// once, as a hardware slide's would, and the knob slides on `SNAP`. Where one setting flips many
/// switches (a default every machine follows), each takes its turn in order, not all at once.
pub fn switch_after(th: &Theme, key: &str, on: bool, delay: f32) -> El {
    slide(th, key, on, delay, false)
        .role("switch")
        .focusable(true)
        .hit()
}

/// A switch whose action changes key. Keep the slide mounted and replace
/// only the focusable target above it when the change is confirmed.
pub fn action_switch(th: &Theme, key: &str, on: bool, action: El) -> El {
    slide(th, key, on, 0., false).child(
        action
            .role("switch")
            .checked(on)
            .focusable(true)
            .hit()
            .absolute(0., 0.)
            .w_full()
            .h_full(),
    )
}

pub fn compact_switch(th: &Theme, key: &str, on: bool, delay: f32) -> El {
    slide(th, key, on, delay, true)
        .role("switch")
        .checked(on)
        .focusable(true)
        .hit()
}

fn slide(th: &Theme, key: &str, on: bool, delay: f32, compact: bool) -> El {
    use rune::AnimExt;
    let (w, h, k, track, knob) = if compact {
        (31., 18., 12., 20., 20.)
    } else {
        (34., 20., 14., radius::CHIP, radius::PIXEL)
    };
    let inset = (h - k) / 2.0;
    let lit = |e: El, shown: bool| {
        e.opacity(if shown { 1.0 } else { 0.0 })
            .opacity_motion(rune::Anim::INSTANT.delay(delay))
    };
    el().key(key.to_string())
        .size(w, h)
        .radius(track)
        .fill(th.well)
        .border(if compact { 0. } else { 1. }, th.line_strong)
        // On: the action colour fills the recess.
        .child(lit(
            el().key(format!("{key}.track"))
                .absolute(0.0, 0.0)
                .size(w, h)
                .radius(track)
                .fill(if compact { th.ink } else { th.action }),
            on,
        ))
        .child(
            el().key(format!("{key}.knob"))
                .absolute(if on { w - k - inset } else { inset }, inset)
                .size(k, k)
                .radius(knob)
                .frame_motion(motion::SNAP.delay(delay))
                .fill(th.ink3)
                .child(lit(
                    el().key(format!("{key}.knob-on"))
                        .size(k, k)
                        .radius(knob)
                        .fill(if compact { th.base } else { th.on_action }),
                    on,
                )),
        )
}

/// Which of `names` fit in `width` points beside a More tab: `shown` in order, the selected one
/// always among them, and `hidden`, which More opens. When even the selected tab and More don't
/// fit, `shown` is empty and More alone stands for every tab, labelled with the selected one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TabFit {
    pub shown: Vec<usize>,
    pub hidden: Vec<usize>,
}

fn tab_width(th: &Theme, name: &str) -> f32 {
    rune::text::measure(name, &[], th.text(text::UI_STRONG), None).0 + space::X5
}

fn more_width(th: &Theme, name: &str) -> f32 {
    tab_width(th, name) + size::MARK + space::X1
}

/// Fits tabs into `width`; see [`TabFit`].
pub fn tab_fit(th: &Theme, names: &[&str], on: usize, width: f32) -> TabFit {
    let all: Vec<usize> = (0..names.len()).collect();
    if names.iter().map(|n| tab_width(th, n)).sum::<f32>() <= width {
        return TabFit {
            shown: all,
            hidden: Vec::new(),
        };
    }
    let selected = names.get(on).map_or(0.0, |n| tab_width(th, n));
    let mut used = more_width(th, th.word("More"));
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
/// `tab` dresses each visible tab, given its index in `names` (the host adds its press); `more`
/// dresses More, given the hidden indices (the host adds its press and the menu it opens).
pub fn tabs_within(
    th: &Theme,
    key: &str,
    names: &[&str],
    on: usize,
    width: f32,
    tab_press: impl Fn(usize, El) -> El,
    more: impl FnOnce(El, &[usize]) -> El,
) -> El {
    let fit = tab_fit(th, names, on, width);
    let more_tab = (!fit.hidden.is_empty()).then(|| {
        let (text_label, ink) = if fit.shown.is_empty() {
            (names.get(on).copied().unwrap_or(th.word("More")), th.ink)
        } else {
            (th.word("More"), th.ink2)
        };
        let t = row()
            .key(format!("{key}-more"))
            .role("button")
            .label(text_label)
            .expanded(false)
            .focusable(true)
            .hit()
            .h_full()
            .gap(space::X1)
            .center_y()
            .child(line(th, text_label, text::UI).color(ink))
            .child(glyph_sized(Glyph::Down, th.ink3, size::MARK));
        more(t, &fit.hidden)
    });
    row()
        .key(key.to_string())
        .h(size::BAR)
        .gap(space::X5)
        .role("tablist")
        .children(tab_rule(th, key, names, &fit.shown, on))
        .children(
            fit.shown
                .iter()
                .map(|&i| tab_press(i, tab(th, key, i, names[i], i == on, false, false))),
        )
        .children(more_tab)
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

/// A 36 pt field in a `well`, as a still: placeholder or value, the block cursor and focus ring,
/// or the `fail` ring with its reason below. The editable field is the kit's `TextInput` through
/// [`crate::kit::kit`], which draws the same box.
pub fn field(
    th: &Theme,
    label_text: &str,
    placeholder: &str,
    value: &str,
    state: FieldState,
    error: &str,
) -> El {
    let shown = if value.is_empty() {
        line(th, placeholder, text::UI).color(th.ink3)
    } else {
        line(th, value, text::UI).color(th.ink)
    };
    let mut b = glass::well(th, row(), radius::CONTROL)
        .key(format!("field-{label_text}"))
        .role("textbox")
        .label(label_text.to_string())
        .w_full()
        .min_h(size::FIELD)
        .px(space::X3)
        .gap(1.0)
        .center_y()
        .child(shown);
    if state == FieldState::Focus {
        b = theme::focus_ring(th, b.child(super::cursor(th, 16.0)));
    }
    if state == FieldState::Invalid {
        b = b.outline(2.0, 2.0, th.fail.alpha(tint::INVALID));
    }
    let mut c = rune::col()
        .w_full()
        .gap(6.0)
        .child(line(th, label_text, text::UI_STRONG).color(th.ink))
        .child(b);
    if state == FieldState::Invalid {
        c = c.child(line(th, error, text::UI).color(th.fail));
    }
    c
}

/// The search field at the top of the sidebar, with its bound shortcut.
pub fn search_field(th: &Theme) -> El {
    motion::hover(
        row()
            .key("search")
            .role("button")
            .label(th.word("Search or run"))
            .hit()
            .w_full()
            .min_h(size::CONTROL)
            .px(space::X2)
            .gap(space::X2)
            .center_y()
            .radius(radius::CONTROL)
            .border(1.0, th.line),
        th.hover,
    )
    .child(glyph(Glyph::Search, th.ink3))
    .child(
        line(th, th.word("Search or run"), text::UI)
            .color(th.ink3)
            .grow(1.0),
    )
    .child(key_cap(th, Keys::Text("⌘K")))
}

/// A secondary control as a square key with a hairline edge (DESIGN.md, controls).
pub fn hairline_key(th: &Theme, e: El) -> El {
    e.radius(radius::PIXEL).border(1.0, th.line)
}

/// A key whose menu is open stays down: the select fill and a firmer edge, until the menu closes.
pub fn key_open(th: &Theme, e: El, open: bool) -> El {
    if open {
        e.fill(th.select).border(1.0, th.line_strong)
    } else {
        e
    }
}

/// A picker in the composer: a 26 pt hairline key with a chevron.
pub fn picker(th: &Theme, label_text: &str) -> El {
    motion::hover(
        hairline_key(th, row())
            .key(format!("picker-{label_text}"))
            .role("button")
            .label(label_text.to_string())
            .hit()
            .min_h(size::PILL)
            .px(space::X2)
            .gap(space::X1)
            .center(),
        th.hover,
    )
    .child(line(th, label_text, text::UI).color(th.ink2))
    .child(glyph_sized(Glyph::Down, th.ink3, size::MARK))
}

/// The composer's round send button: an ink disc with an arrow when there is something to send,
/// a quiet disc while there isn't, and an ink disc with a square to stop a run.
pub fn send_button(th: &Theme, running: bool, disabled: bool) -> El {
    if running {
        send_disc(th, &icon::STOP, th.word("Stop"), false, false)
    } else {
        send_disc(th, &icon::ARROW_UP, th.word("Send"), disabled, false)
    }
}

/// A send disc holding `glyph`: ink with the glyph in `on_action` when it acts, quiet
/// (`select`, `ink3`) while `disabled`; `quiet` keeps the select fill with the glyph in `ink` (stop).
pub fn send_disc(th: &Theme, glyph: &'static rune::Icon, label: &str, disabled: bool, quiet: bool) -> El {
    let b = row()
        .key("send")
        .role("button")
        .label(label.to_owned())
        .hit()
        .size(size::SEND, size::SEND)
        .center()
        .radius(radius::pill(size::SEND))
        .fill(if disabled {
            crate::theme::brand::palette(th).input
        } else if quiet {
            th.select
        } else {
            th.action
        })
        // Motion (A1): send becoming queue or steer cross-fades its glyph; the fill springs.
        .child(motion::swap(
            "send-glyph",
            label,
            icon::icon(
                glyph,
                if quiet {
                    th.ink
                } else if disabled {
                    th.ink3
                } else {
                    th.on_action
                },
            ),
        ));
    if disabled {
        b.disabled(true)
    } else if quiet {
        motion::press_to(motion::hover(b, th.press), motion::SEND_PRESS_SCALE)
    } else {
        motion::press_to(motion::brighten(th, b), motion::SEND_PRESS_SCALE)
    }
}

/// A square button holding one icon: `size::ICON_BUTTON` in a bar, washed under the pointer.
/// `label` names the action for screen readers and the tooltip.
pub fn icon_button(th: &Theme, i: &'static rune::Icon, label: &str) -> El {
    icon_button_at(th, i, label, size::ICON_BUTTON)
}

/// [`icon_button`] `side` points square: `size::CHIP` inside a row.
pub fn icon_button_at(th: &Theme, i: &'static rune::Icon, label: &str, side: f32) -> El {
    let glyph = if side < size::ICON_BUTTON {
        icon::small(i, th.ink2)
    } else {
        icon::icon(i, th.ink2)
    };
    motion::hover(
        row()
            .role("button")
            .label(label.to_owned())
            .focusable(true)
            .hit()
            .size(side, side)
            .center()
            .radius(if side < size::ICON_BUTTON {
                radius::CHIP
            } else {
                radius::CONTROL
            }),
        th.hover,
    )
    // Motion (A1): a button that changes what it does (Read aloud becoming Stop) cross-fades its
    // glyph in place, as send and stop do.
    .child(motion::swap("glyph", label, glyph))
}
