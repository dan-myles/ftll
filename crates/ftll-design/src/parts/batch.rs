//! A swarm's batch: one ask fanned out to many agents, rolled up in one card (H10 runs it; A1
//! drew it first, docs/DESIGN.md §20.4). It fills in as agents land and settles into a line.
//!
//! - One pixel mark per agent, in order. A mark swaps the moment its agent's state changes
//!   (marks never fade: the silhouette is the news), so the grid fills in like a board.
//! - The count rolls up as agents finish ([`motion::tally`]). No progress track: the grid is
//!   the progress, and a third way of saying it would be decoration.
//! - The last three results move down together as a new one arrives at the top.
//! - When every agent has landed the card settles in its own shape: the tally becomes the
//!   summary in place ([`motion::screen`]), and the last to land stay as the record.

use rune::{Anim, Edge, El, Transition, col, row};

use super::mark;
use crate::theme::text::{self, line};
use crate::theme::{Status, Theme, glass, motion, radius, size, space};

/// How many landed agents the card lists while the batch runs.
pub const LANDED: usize = 3;

/// One agent of a batch.
#[derive(Clone, Copy, Debug)]
pub struct BatchAgent<'a> {
    /// Stable for the agent's life: its thread id.
    pub key: &'a str,
    pub status: Status,
    pub title: &'a str,
    /// Where and when: "studio · 1m 12s".
    pub meta: &'a str,
}

/// A batch as a swarm's chat shows it.
#[derive(Clone, Copy, Debug)]
pub struct Batch<'a> {
    pub title: &'a str,
    pub agents: &'a [BatchAgent<'a>],
    /// The agents that landed, newest first, by place in `agents`.
    pub landed: &'a [usize],
    /// "4m 12s" so far, or in all once settled.
    pub elapsed: &'a str,
}

/// Landed: done, failed, or canceled before it finished (H10 marks those `Offline`, a dotted ring).
fn landed(s: Status) -> bool {
    matches!(s, Status::Done | Status::Failed | Status::Offline)
}

/// Whether every agent of `b` has landed.
pub fn batch_settled(b: &Batch) -> bool {
    b.agents.iter().all(|a| landed(a.status))
}

/// The batch's card.
pub fn batch(th: &Theme, b: Batch) -> El {
    let n = b.agents.len();
    let done = b.agents.iter().filter(|a| a.status == Status::Done).count();
    let failed = b.agents.iter().filter(|a| a.status == Status::Failed).count();
    let canceled = b.agents.iter().filter(|a| a.status == Status::Offline).count();
    let settled = batch_settled(&b);
    // Finished is done: a failed agent shows as its own X in the grid and in the summary's words.
    let state = if settled { Status::Done } else { Status::Running };
    let head = row()
        .key("batch-head")
        .w_full()
        .h(size::TOOL_LINE)
        .gap(space::X3)
        .center_y()
        .child(mark(th, state))
        .child(text::clipped(th, b.title, text::UI_STRONG).color(th.ink).shrink());
    let spanish = th.language == crate::theme::Language::Spanish;
    let grid = row()
        .key("batch-grid")
        .role("img")
        .label(if spanish {
            format!(
                "{done} completados, {failed} con error, {} en curso",
                n - done - failed - canceled
            )
        } else {
            format!(
                "{done} done, {failed} failed, {} working",
                n - done - failed - canceled
            )
        })
        .w_full()
        .flex_wrap()
        .gap(space::X1)
        .children(b.agents.iter().map(|a| {
            // The bitmap's individual pixels must change together, including any
            // rectangles the next silhouette gains or loses.
            mark(th, a.status)
                .key(format!("batch-mark-{}", a.key))
                .instant_changes()
                .motion(rune::Spring::NONE)
        }));
    // The last to land, newest first: a feed while it runs, the record once it settles.
    let feed = b
        .landed
        .iter()
        .take(LANDED)
        .filter_map(|i| b.agents.get(*i))
        .map(|a| {
            // Keep each result keyed as it moves. A single update can replace several
            // lines, so clear departing text before the remaining rows travel through it.
            let result = row()
                .key(format!("batch-landed-{}", a.key))
                .w_full()
                .h(size::TOOL_LINE)
                .gap(space::X2)
                .center_y()
                .child(mark(th, a.status))
                .child(
                    text::clipped(th, a.title, text::UI)
                        .color(th.ink2)
                        .grow(1.0)
                        .shrink()
                        .min_w(0.0),
                )
                .child(line(th, a.meta, text::FIGURE).color(th.ink3));
            if th.reduced_motion {
                motion::replace(result)
            } else {
                motion::moves(result)
                    .transition(Transition::roll(Edge::Top))
                    .transition_motion(motion::ENTER, Anim::INSTANT)
                    .motion_intent(rune::MotionIntent::CUT)
            }
        });
    // Settling keeps the card's shape: the tally becomes the summary in place, so the layout
    // around it doesn't move.
    let foot = if settled {
        let words = if spanish {
            let mut words = format!("{n} agentes · {done} completados");
            if failed > 0 {
                words.push_str(&format!(" · {failed} con error"));
            }
            if canceled > 0 {
                words.push_str(&format!(" · {canceled} cancelados"));
            }
            format!("{words} · {}", b.elapsed)
        } else {
            match (failed, canceled) {
                (0, 0) => format!("{n} agents · all done · {}", b.elapsed),
                (f, 0) => format!("{n} agents · {done} done · {f} failed · {}", b.elapsed),
                (0, c) => format!("{n} agents · {done} done · {c} canceled · {}", b.elapsed),
                (f, c) => format!(
                    "{n} agents · {done} done · {f} failed · {c} canceled · {}",
                    b.elapsed
                ),
            }
        };
        motion::screen(
            row()
                .key("batch-foot.settled")
                .h(size::TOOL_LINE)
                .center_y()
                .child(line(th, words, text::FIGURE).color(th.ink3)),
        )
    } else {
        motion::screen(
            row()
                .key("batch-foot.running")
                .h(size::TOOL_LINE)
                .gap(space::X1)
                .center_y()
                .child(motion::tally(
                    th,
                    "batch-count",
                    done + failed + canceled,
                    n,
                    text::FIGURE,
                    th.ink2,
                ))
                .child(
                    line(
                        th,
                        format!("{} {n} {}", th.word("of"), th.word("landed")),
                        text::FIGURE,
                    )
                    .key("batch-card-total")
                    .color(th.ink3),
                ),
        )
    };
    let body = vec![
        foot,
        col().key("batch-feed").w_full().clip_rounded(0.0).children(feed),
    ];
    glass::card(
        th,
        col()
            .key("batch")
            .w_full()
            .clip_rounded(radius::CARD)
            .px(space::X5)
            .py(space::X3)
            .gap(space::X2)
            .child(head)
            .child(grid)
            .children(body),
    )
    .role("group")
    .label(b.title)
}
