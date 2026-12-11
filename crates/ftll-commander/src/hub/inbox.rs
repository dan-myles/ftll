//! The inbox's feeders: folds over the mirrors, run under the core's lock right after each batch
//! is mirrored ([`feed`]), and for every mirror at the start of each plan, which catches up what a
//! crash left unfed.
//!
//! Each mirror has a cursor (`hub_feeds.fed`), moved in the same transaction as the inbox rows it
//! produced, and each row names its origin (`<log>:<seq>`) uniquely, so a crash between the
//! mirror's commit and the feed leaves only a gap the next feed (or the next open) fills, and a
//! repeat adds nothing. A mirror first seen starts at its end: hubs see what happens from then on.
//! Events are timed by the commander's clock when fed, so skewed machine clocks can't hurry or hold
//! a batch.
//!
//! What a feed takes from a batch:
//! - a thread the PM launched finishing a turn: `thread_completed` or `thread_failed`;
//! - the PM's own turn ending: the wake it was working on is done or failed, the breaker's count
//!   of failed wakes and the fallback's count of failed turns move ([`finish_wake`]);
//! - anything about a hub's threads: the hubs changed, for subscribers.

use ftll_protocol::hub::{self, InboxKind};
use ftll_protocol::{Event, LogId, MachineId, Millis, ProjectId, RunOutcome, Seq, ThreadId};
use rusqlite::{OptionalExtension, params};

use super::{breaker, pm_project, worker_project};
use crate::core::Core;

/// The most characters of a worker's last message an inbox event quotes.
const QUOTE: usize = 300;

/// Adds one inbox event, unless one of the same origin is there already.
#[allow(clippy::too_many_arguments)]
pub fn insert(
    tx: &rusqlite::Connection,
    project: &ProjectId,
    kind: InboxKind,
    thread: Option<&ThreadId>,
    machine: Option<&MachineId>,
    summary: &str,
    detail: &str,
    origin: &str,
    at: Millis,
) -> crate::Result<bool> {
    let added = tx.execute(
        "INSERT OR IGNORE INTO hub_inbox (project, kind, thread, machine, summary, detail, origin, at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            project.as_str(),
            kind.name(),
            thread.map(ThreadId::as_str),
            machine.map(MachineId::as_str),
            summary,
            detail,
            origin,
            at
        ],
    )?;
    Ok(added > 0)
}

fn quote(text: &str) -> String {
    let text = text.trim().replace('\n', " ");
    if text.chars().count() <= QUOTE {
        return text;
    }
    let mut cut: String = text.chars().take(QUOTE).collect();
    cut.push_str(" …");
    cut
}

/// What one feed found.
enum Found {
    Inbox {
        project: ProjectId,
        kind: InboxKind,
        thread: ThreadId,
        machine: Option<MachineId>,
        summary: String,
        detail: String,
        origin: String,
        at: Millis,
    },
    PmTurn {
        project: ProjectId,
        run: String,
        outcome: RunOutcome,
    },
    // Hub finish (H11)
    /// What a run of one of a swarm's threads spent.
    Spent(super::usage::Spent),
}

/// Feeds the hubs what `log`'s mirror holds past its cursor. Returns whether any hub may look
/// different.
pub fn feed(core: &mut Core, log: &LogId, now: Millis) -> crate::Result<bool> {
    let Some(mirror) = core.mirrors.get(log) else {
        return Ok(false);
    };
    let last = mirror.last;
    let conn = core.conn();
    let fed: Option<i64> = conn
        .query_row("SELECT fed FROM hub_feeds WHERE log = ?1", [log.as_str()], |r| {
            r.get(0)
        })
        .optional()?;
    let any_on: Option<i64> = conn
        .query_row("SELECT 1 FROM hubs WHERE enabled = 1 LIMIT 1", [], |r| r.get(0))
        .optional()?;
    let last_i = i64::try_from(last.0).unwrap_or(i64::MAX);
    let from = match (fed, any_on) {
        (Some(fed), Some(_)) if fed < last_i => Seq(u64::try_from(fed).unwrap_or_default()),
        (Some(_), _) => return Ok(false),
        // A mirror first seen starts at its end. With no hub on, nothing is written per batch:
        // turning the first hub on moves every cursor to its mirror's end ([`start_cursors`]).
        (None, _) => {
            set_fed(conn, log, last_i)?;
            return Ok(false);
        }
    };
    let records = mirror.store.events_after(from, None)?;
    // A batch of transcript detail alone (no shell events) leaves the cursor where it is, unless
    // it has fallen far behind: no write on the streaming path.
    if records.is_empty() && last.0.saturating_sub(from.0) < 512 {
        return Ok(false);
    }
    let mut found = Vec::new();
    let mut touched = false;
    for record in records {
        let thread = match &record.event {
            Event::RunFinished { thread, run, outcome } => {
                // Hub finish (H11): its spending, by the thread's role in its swarm.
                if let Some((project, role)) = super::usage::role_of(conn, &mirror.store, thread)?
                    && let Some(usage) = super::usage::of_run(&mirror.store, thread, run.as_str())?
                {
                    found.push(Found::Spent(super::usage::Spent {
                        run: run.as_str().to_owned(),
                        project,
                        role,
                        usage,
                    }));
                }
                if let Some(project) = pm_project(conn, thread)? {
                    found.push(Found::PmTurn {
                        project,
                        run: run.as_str().to_owned(),
                        outcome: outcome.clone(),
                    });
                } else if let Some(project) = worker_project(conn, thread)? {
                    let worker = mirror.store.thread(thread)?;
                    let title = worker.as_ref().map(|t| t.title.clone()).unwrap_or_default();
                    let said = crate::tools::thread::last_message(&mirror.store, thread)?;
                    // What a person reads ("Split the protocol finished on studio"), and what only
                    // the model needs: which thread, why it stopped, what it said.
                    let title = if title.trim().is_empty() {
                        "A thread".to_owned()
                    } else {
                        title
                    };
                    let mut detail = format!("thread {thread}");
                    let (kind, how) = match outcome {
                        RunOutcome::Completed => (InboxKind::ThreadCompleted, "finished"),
                        RunOutcome::Failed { message } => {
                            detail.push_str(&format!("; failed: {}", quote(message)));
                            (InboxKind::ThreadFailed, "failed")
                        }
                        RunOutcome::Interrupted { reason } => {
                            detail.push_str(&format!("; stopped: {}", quote(reason)));
                            (InboxKind::ThreadFailed, "was stopped")
                        }
                    };
                    let summary = format!("{title} {how} on {}", mirror.machine);
                    if let Some(said) = said.filter(|s| !s.trim().is_empty()) {
                        detail.push_str(&format!("; its last message: \"{}\"", quote(&said)));
                    }
                    found.push(Found::Inbox {
                        project,
                        kind,
                        thread: thread.clone(),
                        machine: Some(mirror.machine.clone()),
                        summary,
                        detail,
                        origin: format!("{log}:{}", record.seq.0),
                        // The commander's clock, not the satellite's: batches gather by when the
                        // commander learned of them, whatever another machine's clock says.
                        at: now,
                    });
                }
                Some(thread)
            }
            Event::RunStarted { run } => Some(&run.thread),
            Event::ThreadStatusChanged { thread, .. }
            | Event::ThreadRenamed { thread, .. }
            | Event::ThreadTitled { thread, .. }
            | Event::ThreadDeleted { thread } => Some(thread),
            _ => None,
        };
        if let Some(thread) = thread
            && !touched
            && (pm_project(conn, thread)?.is_some() || worker_project(conn, thread)?.is_some())
        {
            touched = true;
        }
    }
    let mut events = Vec::new();
    // The breaker's trips are decided before the write, under the same lock, so the events and
    // the rows they describe commit together.
    let mut finishes = Vec::new();
    for item in &found {
        if let Found::PmTurn {
            project,
            run,
            outcome,
        } = item
        {
            finishes.push((project.clone(), run.clone(), outcome.clone()));
        }
    }
    let plans = finishes
        .iter()
        .map(|(project, run, outcome)| plan_finish(conn, project, Some(run), outcome, now))
        .collect::<crate::Result<Vec<_>>>()?;
    for plan in plans.iter().flatten() {
        if let Some(alert) = &plan.trip {
            events.push(Event::Hub(hub::Event::Tripped {
                project: plan.project.clone(),
                alert: alert.clone(),
            }));
        }
    }
    let log = log.clone();
    core.write(events, move |tx| {
        for item in found {
            // Hub finish (H11)
            if let Found::Spent(spent) = &item {
                super::usage::record(tx, spent, now)?;
                continue;
            }
            if let Found::Inbox {
                project,
                kind,
                thread,
                machine,
                summary,
                detail,
                origin,
                at,
            } = item
            {
                insert(
                    tx,
                    &project,
                    kind,
                    Some(&thread),
                    machine.as_ref(),
                    &summary,
                    &detail,
                    &origin,
                    at,
                )?;
            }
        }
        for (project, _, outcome) in &finishes {
            turn_counted(tx, project, outcome)?;
        }
        for plan in plans.into_iter().flatten() {
            plan.write(tx)?;
        }
        set_fed(tx, &log, last_i)?;
        Ok(())
    })?;
    Ok(touched)
}

/// Moves every mirror's cursor to its end, as the first hub turns on: hubs see what happens from
/// then on.
pub fn start_cursors(tx: &rusqlite::Connection, ends: &[(LogId, Seq)]) -> crate::Result<()> {
    for (log, last) in ends {
        tx.execute(
            "INSERT INTO hub_feeds (log, fed) VALUES (?1, ?2) ON CONFLICT (log) DO UPDATE SET fed = excluded.fed",
            params![log.as_str(), i64::try_from(last.0).unwrap_or(i64::MAX)],
        )?;
    }
    Ok(())
}

fn set_fed(conn: &rusqlite::Connection, log: &LogId, fed: i64) -> crate::Result<()> {
    conn.execute(
        "INSERT INTO hub_feeds (log, fed) VALUES (?1, ?2)
         ON CONFLICT (log) DO UPDATE SET fed = max(fed, excluded.fed)",
        params![log.as_str(), fed],
    )?;
    Ok(())
}

/// A PM turn ended with `outcome`: the fallback's count of failed turns moves.
fn turn_counted(tx: &rusqlite::Connection, project: &ProjectId, outcome: &RunOutcome) -> crate::Result<()> {
    let sql = match outcome {
        RunOutcome::Completed => "UPDATE hubs SET pm_failures = 0 WHERE project = ?1",
        RunOutcome::Failed { .. } => "UPDATE hubs SET pm_failures = pm_failures + 1 WHERE project = ?1",
        RunOutcome::Interrupted { .. } => return Ok(()),
    };
    tx.execute(sql, [project.as_str()])?;
    Ok(())
}

/// How a wake ends: its new state, the hub's failed-wake count, and a trip if that stops it.
pub struct Finish {
    project: ProjectId,
    wake: i64,
    done: bool,
    failures: u32,
    trip: Option<hub::Alert>,
}

impl Finish {
    pub fn write(self, tx: &rusqlite::Connection) -> crate::Result<()> {
        tx.execute(
            "UPDATE hub_wakes SET state = ?2 WHERE id = ?1",
            params![self.wake, if self.done { "done" } else { "failed" }],
        )?;
        tx.execute(
            "UPDATE hubs SET failures = ?2 WHERE project = ?1",
            params![self.project.as_str(), self.failures],
        )?;
        if let Some(alert) = &self.trip {
            tx.execute(
                "UPDATE hubs SET alert = ?2 WHERE project = ?1",
                params![self.project.as_str(), serde_json::to_string(alert)?],
            )?;
        }
        Ok(())
    }
}

/// The PM turn `run` (or, with `None` or no wake naming it, the oldest wake sent with its run not
/// known, as a queued one is) ended with `outcome`: how its wake ends, if it was a wake's.
pub fn plan_finish(
    conn: &rusqlite::Connection,
    project: &ProjectId,
    run: Option<&str>,
    outcome: &RunOutcome,
    now: Millis,
) -> crate::Result<Option<Finish>> {
    let named: Option<i64> = match run {
        Some(run) => conn
            .query_row(
                "SELECT id FROM hub_wakes WHERE project = ?1 AND run = ?2 AND state = 'sent'",
                params![project.as_str(), run],
                |r| r.get(0),
            )
            .optional()?,
        None => None,
    };
    let wake = match named {
        Some(wake) => Some(wake),
        None => conn
            .query_row(
                "SELECT id FROM hub_wakes WHERE project = ?1 AND state = 'sent' AND run IS NULL ORDER BY id LIMIT 1",
                [project.as_str()],
                |r| r.get(0),
            )
            .optional()?,
    };
    let Some(wake) = wake else { return Ok(None) };
    let failures: i64 = conn.query_row(
        "SELECT failures FROM hubs WHERE project = ?1",
        [project.as_str()],
        |r| r.get(0),
    )?;
    let done = matches!(outcome, RunOutcome::Completed);
    let failures = match outcome {
        RunOutcome::Completed => 0,
        RunOutcome::Failed { .. } => u32::try_from(failures).unwrap_or_default() + 1,
        RunOutcome::Interrupted { .. } => u32::try_from(failures).unwrap_or_default(),
    };
    Ok(Some(Finish {
        project: project.clone(),
        wake,
        done,
        trip: if done {
            None
        } else {
            breaker::failures(failures, now)
        },
        failures,
    }))
}
