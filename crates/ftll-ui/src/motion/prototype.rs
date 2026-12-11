//! Prototypes of what H8 (dreaming) and H10 (batches) will draw, run on fake timelines so their
//! motion can be judged before the features exist (docs/DESIGN.md §20.4). Each run is a pure
//! function of the seconds since it started: the view reads the moment, `poll` wakes only at
//! the next step and asks for motion when one lands, and the dream's band drifts on the app's
//! live pacer. When a run ends nothing more is scheduled, so the window rests.
//!
//! When H8 and H10 land, their state replaces these runs and the views keep calling
//! `parts::dream` and `parts::batch` the same way.

use rune::{El, Tx};

use crate::app::State;
use crate::theme::parts::{self, Batch, BatchAgent, Dream, DreamStep};
use crate::theme::{Status, Theme};

/// One file a fake dream reaches: its path, what happens while it runs, what its revision did.
const DREAM: &[(&str, &str, &str)] = &[
    ("journal/2026-12-10.md", "reading 14 entries", "3 facts drawn out"),
    ("facts/build.md", "rewriting", "revision 4 · 2 notes merged"),
    ("facts/opencode.md", "rewriting", "revision 3 · 1 note merged"),
    ("topics/hub.md", "rewriting", "revision 2 · tightened"),
    ("INSTRUCTIONS.md", "looking for habits", "1 habit proposed"),
];

/// Seconds before the dream reaches its first file, between files, and that each file takes.
const DREAM_LEAD: f64 = 0.4;
const DREAM_EVERY: f64 = 1.0;
const DREAM_TAKES: f64 = 0.7;

/// A fake dream, `elapsed` seconds in once its first frame set `start`.
#[derive(Clone, Copy, Debug, Default)]
pub struct DreamRun {
    start: Option<f64>,
    elapsed: f64,
    /// Seconds already run when the scene opens: a still scene opens mid-dream or after it.
    pub from: f64,
}

impl DreamRun {
    pub fn at(from: f64) -> DreamRun {
        DreamRun {
            from,
            elapsed: from,
            ..DreamRun::default()
        }
    }

    fn end() -> f64 {
        DREAM_LEAD + (DREAM.len() - 1) as f64 * DREAM_EVERY + DREAM_TAKES
    }

    /// Whether the dream still runs.
    pub fn live(&self) -> bool {
        self.elapsed < Self::end()
    }

    /// The moments the view changes: each file reached and each revision landing.
    fn moments() -> impl Iterator<Item = f64> {
        (0..DREAM.len()).flat_map(|i| {
            let at = DREAM_LEAD + i as f64 * DREAM_EVERY;
            [at, at + DREAM_TAKES]
        })
    }

    fn status(&self, i: usize) -> Status {
        let at = DREAM_LEAD + i as f64 * DREAM_EVERY;
        if self.elapsed >= at + DREAM_TAKES {
            Status::Done
        } else if self.elapsed >= at {
            Status::Running
        } else {
            Status::Idle
        }
    }
}

/// The agents of a fake batch: the crate each one moves, where it runs, when it lands, and how.
const BATCH: &[(&str, &str, f64, Status)] = &[
    ("ftll-protocol", "studio", 1.1, Status::Done),
    ("ftll-client", "this-mac", 1.6, Status::Done),
    ("ftll-store", "studio", 1.9, Status::Done),
    ("ftll-link", "this-mac", 2.3, Status::Failed),
    ("ftll-mcp", "studio", 2.6, Status::Done),
    ("ftll-backend", "this-mac", 3.0, Status::Done),
    ("ftll-opencode", "studio", 3.2, Status::Done),
    ("ftll-satellite", "this-mac", 3.7, Status::Done),
    ("ftll-commander", "studio", 4.1, Status::Done),
    ("ftll-design", "this-mac", 4.4, Status::Done),
    ("ftll-ui", "studio", 4.9, Status::Done),
    ("ftll-keychain", "this-mac", 5.2, Status::Done),
];

/// Seconds until the agents start, one after another.
const BATCH_STAGGER: f64 = 0.08;

/// A fake batch, as [`DreamRun`].
#[derive(Clone, Copy, Debug, Default)]
pub struct BatchRun {
    start: Option<f64>,
    elapsed: f64,
    pub from: f64,
}

impl BatchRun {
    pub fn at(from: f64) -> BatchRun {
        BatchRun {
            from,
            elapsed: from,
            ..BatchRun::default()
        }
    }

    fn moments() -> impl Iterator<Item = f64> {
        BATCH
            .iter()
            .enumerate()
            .flat_map(|(i, (_, _, lands, _))| [i as f64 * BATCH_STAGGER, *lands])
    }

    fn status(&self, i: usize) -> Status {
        let (_, _, lands, how) = BATCH[i];
        if self.elapsed >= lands {
            how
        } else if self.elapsed >= i as f64 * BATCH_STAGGER {
            Status::Running
        } else {
            Status::Idle
        }
    }

    /// Whether any agent still works.
    pub fn live(&self) -> bool {
        (0..BATCH.len()).any(|i| !matches!(self.status(i), Status::Done | Status::Failed))
    }
}

/// Advances `elapsed` to `now` for a run started at `start`, wakes at its next moment, and says
/// whether a moment passed.
fn advance(
    start: &mut Option<f64>,
    elapsed: &mut f64,
    from: f64,
    now: f64,
    moments: impl Iterator<Item = f64>,
    tx: &mut Tx,
) -> bool {
    let t0 = *start.get_or_insert(now - from);
    let before = *elapsed;
    *elapsed = now - t0;
    let mut passed = false;
    let mut next = f64::INFINITY;
    for m in moments {
        if m > before && m <= *elapsed + 1e-9 {
            passed = true;
        }
        if m > *elapsed + 1e-9 {
            next = next.min(m);
        }
    }
    if next.is_finite() {
        tx.wake_at(t0 + next);
    }
    passed
}

/// The prototypes' share of the app's poll.
pub fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    let mut changed = false;
    if let Some(run) = s.motion.dream.as_mut() {
        let DreamRun { start, elapsed, from } = run;
        changed |= advance(start, elapsed, *from, now, DreamRun::moments(), tx);
    }
    if let Some(run) = s.motion.batch.as_mut() {
        let BatchRun { start, elapsed, from } = run;
        changed |= advance(start, elapsed, *from, now, BatchRun::moments(), tx);
    }
    if changed {
        tx.animated();
    }
    changed
}

/// Whether a prototype's live dither runs: the dream's drift.
pub fn live(s: &State) -> bool {
    s.motion.dream.is_some_and(|d| d.live())
}

/// The dream's card, while a dream runs or has just run.
pub fn dream(s: &State, th: &Theme) -> Option<El> {
    let run = s.motion.dream?;
    let plan: Vec<Status> = (0..DREAM.len()).map(|i| run.status(i)).collect();
    let steps: Vec<DreamStep> = DREAM
        .iter()
        .enumerate()
        .filter(|(i, _)| plan[*i] != Status::Idle)
        .map(|(i, (path, doing, did))| DreamStep {
            status: plan[i],
            path,
            meta: if plan[i] == Status::Done { did } else { doing },
        })
        .collect();
    let live = run.live();
    Some(parts::dream(
        th,
        Dream {
            live,
            tick: s.appearance.pacer.tick(),
            head: if live { "Dreaming" } else { "Dreamt just now" },
            sentence: if live {
                "Folding this week's journal into facts, and tightening what no longer holds."
            } else {
                "Folded this week's journal into facts. 4 files revised, 1 habit proposed."
            },
            plan: &plan,
            steps: &steps,
        },
    ))
}

/// The batch's card, while a batch runs or has just settled.
pub fn batch(s: &State, th: &Theme) -> Option<El> {
    let run = s.motion.batch?;
    let metas: Vec<String> = BATCH
        .iter()
        .map(|(_, machine, lands, _)| format!("{machine} · {}m", (lands * 0.8).ceil()))
        .collect();
    let agents: Vec<BatchAgent> = BATCH
        .iter()
        .enumerate()
        .map(|(i, (name, ..))| BatchAgent {
            key: name,
            status: run.status(i),
            title: name,
            meta: &metas[i],
        })
        .collect();
    let mut landed: Vec<usize> = (0..BATCH.len())
        .filter(|i| matches!(agents[*i].status, Status::Done | Status::Failed))
        .collect();
    landed.sort_by(|a, b| BATCH[*b].2.total_cmp(&BATCH[*a].2));
    Some(parts::batch(
        th,
        Batch {
            title: "Move crates to edition 2024",
            agents: &agents,
            landed: &landed,
            elapsed: "4m 12s",
        },
    ))
}
