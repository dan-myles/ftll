//! Colours, sizes and the few shared controls every area uses.

use rune::tok::{self, radius, type_};
use rune::{Color, El, oklch, row, text};

pub const SIDEBAR_WIDTH: f32 = 272.0;
pub const TRANSCRIPT_WIDTH: f32 = 760.0;
pub const ROW_HEIGHT: f32 = 30.0;

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark: bool,
    pub bg: Color,
    pub sidebar: Color,
    pub card: Color,
    pub border: Color,
    pub text: Color,
    pub muted: Color,
    pub control: Color,
    pub hover: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub danger: Color,
    pub running: Color,
    // Sidebar & thread management
    pub warning: Color,
    pub attention: Color,
    pub shadow: Color,
    pub scrim: Color,
}

pub fn palette(dark: bool) -> Palette {
    let t = tok::theme(dark);
    Palette {
        dark,
        bg: t.bg,
        sidebar: if dark {
            oklch(0.165, 0.004, 265.0)
        } else {
            oklch(0.965, 0.003, 265.0)
        },
        card: t.card,
        border: t.card_border,
        text: t.text,
        muted: t.text_secondary,
        control: t.control_off,
        hover: t.hover,
        accent: tok::accent(0, dark),
        on_accent: oklch(0.99, 0.0, 0.0),
        danger: if dark {
            oklch(0.70, 0.17, 25.0)
        } else {
            oklch(0.58, 0.19, 25.0)
        },
        running: tok::accent(4, dark),
        warning: if dark {
            oklch(0.80, 0.15, 75.0)
        } else {
            oklch(0.66, 0.16, 65.0)
        },
        attention: tok::accent(2, dark),
        shadow: oklch(0.0, 0.0, 0.0).alpha(if dark { 0.45 } else { 0.16 }),
        scrim: oklch(0.0, 0.0, 0.0).alpha(if dark { 0.45 } else { 0.25 }),
    }
}

/// How a [`button`] looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Primary,
    Plain,
    Danger,
}

/// A labelled push button. Wire it with `.on_press` or `.on_press_tx`.
pub fn button(p: &Palette, key: &str, label: &str, tone: Tone) -> El {
    let (fill, color) = match tone {
        Tone::Primary => (p.accent, p.on_accent),
        Tone::Plain => (p.control, p.text),
        Tone::Danger => (p.danger, p.on_accent),
    };
    row()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .h(28.0)
        .px(12.0)
        .center()
        .radius(radius::SM)
        .fill(fill)
        .child(text(label).font(type_::LABEL).color(color).nowrap())
}

/// A small status dot.
pub fn dot(color: Color) -> El {
    rune::el().size(7.0, 7.0).radius(3.5).fill(color)
}
