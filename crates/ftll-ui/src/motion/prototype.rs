//! The prototype of what H10 (batches) will draw, run on a fake timeline so its motion can be
//! judged before the feature exists (docs/DESIGN.md §20.4). H8's dream started here too; it now
//! draws real runs (`crate::hub::dreams`), fed in its scenes by a scripted feed. The run is a pure
//! function of the seconds since it started: the view reads the moment, and `poll` wakes only at
//! the next step and asks for motion when one lands. When it ends nothing more is scheduled, so
//! the window rests.
//!
//! When H10 lands, its state replaces this run and the view keeps calling `parts::batch` the
//! same way.

use rune::{El, Tx};

use crate::app::State;
use crate::theme::parts::{self, Batch, BatchAgent};
use crate::theme::{Status, Theme};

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

/// A fake batch, `elapsed` seconds in once its first frame set `start`.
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
    if let Some(run) = s.motion.batch.as_mut() {
        let BatchRun { start, elapsed, from } = run;
        changed |= advance(start, elapsed, *from, now, BatchRun::moments(), tx);
    }
    if changed {
        tx.animated();
    }
    changed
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
