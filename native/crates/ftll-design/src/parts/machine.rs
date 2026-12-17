//! The machine layer's parts: load meters, progress, thinking, plan pixels and the bands that
//! give a place with nothing to read yet its texture. Each dither part is a slot of
//! [`crate::theme::dither`]; each takes a slot `id` unique among slots on screen at once.

use rune::{Color, El, col, el, row};

use super::{Button, Look, label, mark};
use crate::theme::dither::{self, Spec};
use crate::theme::{
    Status, Theme, glass, motion, radius, size, space,
    text::{self, clipped, line, para},
};

/// A machine's load over the last hour as segmented columns. With no samples the grid stays unlit.
pub fn load_meter(th: &Theme, id: u32, load: &[f32]) -> El {
    dither::slot(th, id, Spec::bars(th, load))
        .role("img")
        .label(th.word("load, last hour"))
        .w_full()
        .h(size::METER)
}

/// A progress track: dense fill, a dithered leading edge stepping with the host's tick while
/// `live`, sparse ahead.
pub fn progress(th: &Theme, id: u32, value: f32, live: bool, tick: u64) -> El {
    dither::slot(th, id, Spec::progress(th, value, live, tick))
        .role("progressbar")
        .w_full()
        .h(5.0 * size::PIXEL)
}

/// Forty segments with one moving edge. Only the dither slot follows the live clock.
pub fn segmented_progress(th: &Theme, id: u32, percent: u8, tick: u64) -> El {
    segments(th, percent, Some((id, tick)))
}

/// A measured count changes only when the build reports another target.
pub fn target_progress(th: &Theme, percent: u8) -> El {
    segments(th, percent, None)
}

fn segments(th: &Theme, percent: u8, live: Option<(u32, u64)>) -> El {
    const SEGMENTS: usize = 40;
    let count = (usize::from(percent.min(100)) * SEGMENTS + 50) / 100;
    let p = crate::theme::brand::palette(th);
    row()
        .w_full()
        .role("progressbar")
        .label(format!("{percent}%"))
        .gap(3.)
        .children((0..SEGMENTS).map(|index| {
            let segment = if let Some((id, tick)) = live
                && index == count.saturating_sub(1)
            {
                let edge = Spec {
                    lo: th.live,
                    hi: th.live,
                    ..Spec::progress(th, if count == 0 { 0. } else { 0.85 }, true, tick)
                };
                dither::slot(th, id, edge)
            } else {
                let filled = if live.is_some() { th.live } else { p.live };
                el().fill(if index < count { filled } else { p.input })
            };
            segment.grow(1.).w(0.).h(space::X3)
        }))
}

/// The thinking strip: 28 by 3 pixels, a dense head walking across, stepping with the host's
/// tick. Drawn in `c`.
pub fn thinking(th: &Theme, id: u32, tick: u64, c: Color) -> El {
    let (w, h) = size::THINKING;
    let spec = Spec {
        lo: c,
        hi: c,
        ..Spec::thinking(th, tick)
    };
    dither::slot(th, id, spec)
        .role("img")
        .label(th.word("writing"))
        .size(w, h)
}

/// What a busy region shows: the thinking strip and what it is doing, in sentence case. The
/// strip is the machine register; the words are plain.
pub fn running(th: &Theme, id: u32, tick: u64, what: &str) -> El {
    row()
        .key("running")
        .h(20.0)
        .gap(space::X3)
        .center_y()
        .child(thinking(th, id, tick, th.live))
        .child(line(th, what, text::UI).color(th.live))
}

/// A captain's plan as pixels: one square per step, 2 pt apart.
pub fn plan_bar(th: &Theme, steps: &[Status]) -> El {
    row()
        .key("plan")
        .role("img")
        .label(format!("{} {}", steps.len(), th.word("steps")))
        .gap(size::PIXEL)
        .children(steps.iter().map(|s| {
            el().size(size::PLAN_PIXEL, size::PLAN_PIXEL).fill(match s {
                Status::Done => th.ink2,
                Status::Running => th.live,
                Status::Waiting => th.signal,
                Status::Failed => th.fail,
                _ => th.line_strong,
            })
        }))
}

/// A dither band across the top of a card, `h` tall, a hairline below. Nothing is read over it.
pub fn band(th: &Theme, id: u32, spec: Spec, h: f32) -> El {
    el().key(format!("band-{id}"))
        .w_full()
        .h(h)
        .border_sides(glass::BOTTOM, th.line)
        .child(dither::slot(th, id, spec).absolute(0.0, 0.0).w_full().h_full())
}

/// The empty state's band: tall enough to read as a landscape, short enough to keep in-app
/// dither under a tenth of the window.
pub const EMPTY_BAND: f32 = 140.0;

/// The empty band's height for a card `width` points wide in a `window`: [`EMPTY_BAND`], or
/// shorter so the band stays under 9% of the window.
pub fn empty_band(width: f32, window: (f32, f32)) -> f32 {
    EMPTY_BAND
        .min(0.09 * window.0 * window.1 / width.max(1.0))
        .floor()
}

/// An empty state: a card whose top band is a Bayer landscape arriving with the field reveal,
/// then the place's label, the fact in `DISPLAY`, one sentence and one action. No amber.
///
/// `band` is the band's height: [`EMPTY_BAND`], or less in a small window, so in-app dither
/// stays under a tenth of it ([`empty_band`]).
pub fn empty_state(
    th: &Theme,
    id: u32,
    band_h: f32,
    place: &str,
    fact: &str,
    sentence: &str,
    action: El,
) -> El {
    let spec = Spec::field(th, 6.0)
        .intensity(0.9)
        .reveal(th, motion::FIELD_REVEAL);
    glass::card(
        th,
        col()
            .key("empty")
            .w_full()
            .clip_rounded(radius::CARD)
            .child(band(th, id, spec, band_h))
            .child(
                col()
                    .w_full()
                    .padding(space::X8)
                    .gap(space::X3)
                    .child(label(th, place, th.ink3))
                    .child(text::display(th, fact).color(th.ink))
                    .child(para(th, sentence, text::READ).color(th.ink2).max_w(620.0))
                    .child(row().pt(space::X2).child(action)),
            ),
    )
}

/// An empty state in a smaller place (a list with nothing in it): the fact in `TITLE`, one
/// sentence, one action. No dither: a list is a place you read.
pub fn empty_line(th: &Theme, fact: &str, sentence: &str, action: El) -> El {
    col()
        .key("empty")
        .max_w(size::PROSE)
        .gap(space::X2)
        .child(line(th, fact, text::TITLE).color(th.ink))
        .child(para(th, sentence, text::READ).color(th.ink2))
        .child(row().pt(space::X3).child(action))
}

/// What a machine is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MachineState {
    Online,
    Busy,
    Offline,
    /// Its satellite speaks another protocol version.
    Mismatch,
    /// Joining: the code on both screens must match.
    Pairing,
}

/// A machine as a tile shows it. Online and busy tiles show the load meter and mono figures;
/// the others show `note`, the pairing `code`, and an `action`.
pub struct Machine<'a> {
    pub name: &'a str,
    pub kind: &'a str,
    pub state: MachineState,
    /// The last hour, oldest first, 0..1.
    pub load: &'a [f32],
    /// The tile's figures: CPU, memory, threads.
    pub figures: [&'a str; 3],
    pub note: &'a str,
    pub code: Option<&'a str>,
    pub action: Option<El>,
}

/// A machine tile: a card with its pixel mark, name and kind over its dithered load, figures in
/// mono. Hover is a fill: it opens.
pub fn machine_tile(th: &Theme, id: u32, m: Machine) -> El {
    let (status, ink) = match m.state {
        MachineState::Offline => (Status::Offline, th.ink2),
        MachineState::Mismatch => (Status::Failed, th.ink),
        MachineState::Pairing => (Status::Waiting, th.ink),
        _ => (Status::Online, th.ink),
    };
    let head = row()
        .w_full()
        .center_y()
        .gap(space::X2)
        .child(mark(th, status))
        .child(line(th, m.name, text::UI_STRONG).color(ink))
        .child(el().grow(1.0))
        .child(clipped(th, m.kind, text::UI).color(th.ink3).shrink());
    let mut c = col()
        .key(format!("machine-{}", m.name))
        .role("button")
        .label(m.name.to_string())
        .hit()
        .w_full()
        .padding(space::X4)
        .gap(space::X3)
        .child(head);
    match m.state {
        MachineState::Online | MachineState::Busy => {
            let [cpu, mem, threads] = m.figures;
            c = c.child(load_meter(th, id, m.load)).child(
                row()
                    .w_full()
                    .gap(space::X3)
                    .child(line(th, cpu, text::FIGURE).color(th.ink2))
                    .child(line(th, mem, text::FIGURE).color(th.ink2))
                    .child(el().grow(1.0))
                    .child(line(th, threads, text::FIGURE).color(th.ink3)),
            );
        }
        MachineState::Offline => {
            c = c
                .child(load_meter(th, id, &[]))
                .child(para(th, m.note, text::UI).color(th.ink3));
        }
        _ => {
            c = c.child(para(th, m.note, text::UI).color(th.ink2));
            if m.code.is_some() || m.action.is_some() {
                let mut foot = row().w_full().flex_wrap().gap(space::X3).center_y();
                if let Some(code) = m.code {
                    foot = foot
                        .child(line(th, code, text::TITLE).color(th.ink))
                        .child(el().grow(1.0));
                }
                c = c.child(foot.children(m.action));
            }
        }
    }
    let tile = motion::hover(glass::card(th, c), th.hover);
    if m.state == MachineState::Pairing {
        glass::waiting_edge(th, tile)
    } else {
        tile
    }
}

/// The finish of an install or a clone: the progress track with its mono figures.
pub fn progress_block(th: &Theme, id: u32, value: f32, live: bool, tick: u64, done: &str, left: &str) -> El {
    col()
        .w_full()
        .gap(space::X2)
        .child(progress(th, id, value, live, tick))
        .child(
            row()
                .w_full()
                .child(text::figure(th, done).color(th.ink2))
                .child(el().grow(1.0))
                .child(text::figure(th, left)),
        )
}

/// A quiet action with its key beside it, as an empty state offers it.
pub fn action_with_key(th: &Theme, label_text: &str, key: &str) -> El {
    row()
        .gap(space::X2)
        .center_y()
        .child(Button::new(label_text).look(Look::Rest).build(th))
        .child(line(th, key, text::FIGURE).color(th.ink3))
}
