//! A swarm dreaming: consolidating its memory between sessions (H8 runs it; A1 drew it first,
//! docs/DESIGN.md §20.4). Quietly alive while it works, and still the moment it ends.
//!
//! - A band of Bayer landscape drifts one whole pixel at a time on the live tick ([`Mode::Drift`]):
//!   weather passing over the memory, 12 steps a second, no frames between them. When the dream
//!   ends the field stops where it is; under Reduce Motion it never moves.
//! - Each file the dream rewrites arrives as a line when the dream reaches it ([`motion::enter`]),
//!   its mark running, and settles when its revision lands: the mark swaps to done and the words
//!   lift into place once the old words clear. Files not reached yet aren't listed;
//!   the plan bar and the rolling count say how far it is.
//!
//! [`Mode::Drift`]: crate::theme::dither::Mode::Drift

use std::hash::{DefaultHasher, Hash, Hasher};

use rune::{El, col, el, row};

use super::{band, mark, plan_bar};
use crate::theme::dither::{self, Spec};
use crate::theme::text::{self, line};
use crate::theme::{Status, Theme, glass, motion, radius, size, space};

/// The band's height: a strip of weather, not a landscape to look at.
pub const BAND: f32 = 56.0;

/// One file the dream reached.
#[derive(Clone, Copy, Debug)]
pub struct DreamStep<'a> {
    /// Running while the dream rewrites it, done when its revision landed, failed if it didn't.
    pub status: Status,
    /// The journal label or the memory file's path.
    pub name: &'a str,
    /// Only file paths use the code face.
    pub is_path: bool,
    /// What is happening to it, or what its revision did.
    pub meta: &'a str,
}

/// A dream as the Memory tab shows it.
#[derive(Clone, Copy, Debug)]
pub struct Dream<'a> {
    /// The dream is running: the band drifts.
    pub live: bool,
    /// The live pacer's tick (`motion::Pacer`).
    pub tick: u64,
    /// "Dreaming", or once it ended, what it was ("Dreamt 2m ago").
    pub head: &'a str,
    /// What it does, in one sentence.
    pub sentence: &'a str,
    /// Every step it plans, in order: the plan bar shows them all.
    pub plan: &'a [Status],
    /// The files it reached so far, in order.
    pub steps: &'a [DreamStep<'a>],
}

/// The dream's card: the drifting band, its head, and a line per file it reached.
pub fn dream(th: &Theme, d: Dream) -> El {
    let done = d.plan.iter().filter(|s| **s == Status::Done).count();
    let spec = Spec::drift(th, 3.0, d.live, d.tick).intensity(0.8);
    // The sentence can change while the dream is still live. Keep error messages out of keys.
    let mut sentence = DefaultHasher::new();
    d.sentence.hash(&mut sentence);
    let head = row()
        .key("dream-head")
        .w_full()
        .h(size::TOOL_LINE)
        .gap(space::X3)
        .center_y()
        .child(
            mark(th, if d.live { Status::Running } else { Status::Done })
                .instant_changes()
                .motion(rune::Spring::NONE),
        )
        .child(motion::words(
            th,
            line(th, d.head, text::UI_STRONG)
                .key(format!("dream-word.{}", d.live))
                .color(th.ink),
        ))
        .child(el().grow(1.0))
        .child(plan_bar(th, d.plan))
        .child(motion::count(
            th,
            "dream-count",
            match th.language {
                crate::theme::Language::English => format!("{done} of {}", d.plan.len()),
                crate::theme::Language::Spanish => format!("{done} de {}", d.plan.len()),
            },
            text::FIGURE,
            th.ink3,
        ));
    let steps = d.steps.iter().map(|s| {
        let face = if s.is_path { text::CODE } else { text::UI };
        motion::enter(
            row()
                .key(format!("dream-{}", s.name))
                .w_full()
                .h(size::TOOL_LINE)
                .gap(space::X3)
                .center_y()
                .child(mark(th, s.status).instant_changes().motion(rune::Spring::NONE))
                .child(line(th, s.name, face).color(th.ink2))
                .child(el().grow(1.0))
                .child(motion::words(
                    th,
                    line(th, s.meta, text::FIGURE)
                        .key(format!("dream-meta-{}.{}", s.name, s.meta))
                        .color(th.ink3),
                )),
        )
    });
    glass::card(
        th,
        col()
            .key("dream")
            .w_full()
            .clip_rounded(radius::CARD)
            .child(band(th, dither::id::DREAM, spec, BAND))
            .child(
                col()
                    .key("dream-body")
                    .w_full()
                    .px(space::X5)
                    .pt(space::X3)
                    .pb(space::X4)
                    .gap(space::X1)
                    .child(head)
                    .child(motion::words(
                        th,
                        text::para(th, d.sentence, text::UI)
                            .key(format!("dream-sentence.{}", sentence.finish()))
                            .color(th.ink2)
                            .mb(space::X2),
                    ))
                    .children(steps),
            ),
    )
    .role("group")
    .label(d.head)
}
