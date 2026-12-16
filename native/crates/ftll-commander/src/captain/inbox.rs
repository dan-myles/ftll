//! A captain's inbox feeder: a fold over the mirrors, as the hub's ([`crate::hub::inbox`]), run
//! right after each mirrored batch and for every mirror at the start of each plan.
//!
//! Each mirror has a cursor (`captain_feeds.fed`), moved in the same transaction as the inbox rows
//! it produced, and each row names its origin (`<log>:<seq>`) uniquely, so a crash between the
//! mirror's commit and the feed leaves a gap the next feed fills, and a repeat adds nothing.
//!
//! What a feed takes from a batch, for captains that aren't archived:
//! - a crew thread finishing a turn: `thread_completed` or `thread_failed`;
//! - a crew thread starting to wait on the user (an approval, a question): `thread_waiting`;
//! - the captain's own turn ending: the wake it was working on is done or failed
//!   ([`plan_finish`]), and the fallback's count of failed turns moves.

use ftll_protocol::captain::CaptainId;
use ftll_protocol::hub::{self, InboxEvent, InboxKind};
use ftll_protocol::tool::Question;
use ftll_protocol::{Event, LogId, MachineId, Millis, RunOutcome, Seq, ThreadId, ThreadStatus};
use rusqlite::{OptionalExtension, params};

use super::{captain_of, count, crew_of};
use crate::core::Core;
use crate::hub::breaker;

/// The most characters of a crew thread's last message an event quotes.
const QUOTE: usize = 300;

/// Adds one inbox event, unless one of the same origin is there already.
#[expect(
    clippy::too_many_arguments,
    reason = "one argument per column of the inbox row"
)]
pub fn insert(
    tx: &rusqlite::Connection,
    captain: &CaptainId,
    kind: InboxKind,
    thread: Option<&ThreadId>,
    machine: Option<&MachineId>,
    summary: &str,
    detail: &str,
    origin: &str,
    at: Millis,
) -> crate::Result<bool> {
    let added = tx.execute(
        "INSERT OR IGNORE INTO captain_inbox (captain, kind, thread, machine, summary, detail, origin, at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            captain.as_str(),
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

/// Add a waiting event in the question's transaction without forwarding its text to the captain.
pub(crate) fn question(tx: &rusqlite::Connection, asked: &Question) -> crate::Result<()> {
    let Some(captain) = crew_of(tx, &asked.thread)? else {
        return Ok(());
    };
    if !active(tx, &captain)? || crate::swarm::is_item(tx, &asked.thread)? {
        return Ok(());
    }
    let origin = format!("question:{}", asked.id);
    insert(
        tx,
        &captain,
        InboxKind::ThreadWaiting,
        Some(&asked.thread),
        Some(&asked.machine),
        &format!(
            "A crew thread on {} is waiting for the user's answer",
            asked.machine
        ),
        &format!(
            "thread {}. Only the user can answer in their Inbox.",
            asked.thread
        ),
        &origin,
        asked.asked_at,
    )?;
    Ok(())
}

/// `captain`'s events waiting to wake it, oldest first.
pub fn pending(
    conn: &rusqlite::Connection,
    captain: &CaptainId,
    limit: usize,
) -> crate::Result<Vec<InboxEvent>> {
    let mut statement = conn.prepare(
        "SELECT id, kind, thread, machine, summary, at FROM captain_inbox
          WHERE captain = ?1 AND wake IS NULL ORDER BY id LIMIT ?2",
    )?;
    let rows = statement.query_map(params![captain.as_str(), limit as i64], |r| {
        Ok(InboxEvent {
            id: u64::try_from(r.get::<_, i64>(0)?).unwrap_or_default(),
            kind: super::hub_kind(&r.get::<_, String>(1)?),
            thread: r.get::<_, Option<String>>(2)?.map(ThreadId),
            machine: r.get::<_, Option<String>>(3)?.map(MachineId),
            summary: r.get(4)?,
            at: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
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

/// An active (not archived) captain by id.
fn active(conn: &rusqlite::Connection, captain: &CaptainId) -> crate::Result<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM captains WHERE id = ?1 AND archived = 0",
            [captain.as_str()],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
        .is_some())
}

struct Found {
    captain: CaptainId,
    kind: InboxKind,
    thread: ThreadId,
    summary: String,
    detail: String,
    origin: String,
}

/// Feeds the captains what `log`'s mirror holds past its cursor. Returns whether any captain may
/// look different.
pub fn feed(core: &mut Core, log: &LogId, now: Millis) -> crate::Result<bool> {
    let Some(mirror) = core.mirrors.get(log) else {
        return Ok(false);
    };
    let last = mirror.last;
    let conn = core.conn();
    let fed: Option<i64> = conn
        .query_row(
            "SELECT fed FROM captain_feeds WHERE log = ?1",
            [log.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    let any_on: Option<i64> = conn
        .query_row("SELECT 1 FROM captains WHERE archived = 0 LIMIT 1", [], |r| {
            r.get(0)
        })
        .optional()?;
    let last_i = i64::try_from(last.0).unwrap_or(i64::MAX);
    let from = match (fed, any_on) {
        (Some(fed), Some(_)) if fed < last_i => Seq(u64::try_from(fed).unwrap_or_default()),
        (Some(_), _) => return Ok(false),
        // A mirror first seen starts at its end; the first captain moves every cursor to its
        // mirror's end ([`start_cursors`]).
        (None, _) => {
            set_fed(conn, log, last_i)?;
            return Ok(false);
        }
    };
    let Some(records) = mirror.feed_batch(from)? else {
        return Ok(false);
    };
    let store = mirror.store()?;
    let machine = mirror.machine.clone();
    let mut found = Vec::new();
    let mut turns = Vec::new();
    let mut touched = false;
    // The Chief of Staff (C1): what each run of its tree spent, for its budget.
    let mut deleted = Vec::new();
    let mut chief_spent: Vec<(String, ThreadId, u64)> = Vec::new();
    for record in records {
        let origin = format!("{log}:{}", record.seq.0);
        let thread = match &record.event {
            Event::RunFinished { thread, run, outcome } => {
                let tree = captain_of(conn, thread)?.or(crew_of(conn, thread)?);
                let chief_dream: bool = conn.query_row(
                    "SELECT EXISTS(SELECT 1 FROM dream_runs d JOIN chief c ON d.project = c.project WHERE d.thread = ?1)",
                    [thread.as_str()], |r| r.get(0))?;
                if (chief_dream
                    || tree.as_ref().is_some_and(|c| c.as_str() == crate::chief::ID)
                    || crate::feedback::cleanup::worker(conn, thread)?)
                    && let Some(usage) = crate::hub::usage::of_run(store, thread, run.as_str())?
                {
                    let tokens = usage.input + usage.output + usage.reasoning;
                    chief_spent.push((run.as_str().to_owned(), thread.clone(), tokens));
                }
                if let Some(captain) = captain_of(conn, thread)? {
                    turns.push((captain, run.as_str().to_owned(), outcome.clone()));
                } else if let Some(captain) = crew_of(conn, thread)?
                    .filter(|c| active(conn, c).unwrap_or(false))
                    // An errand reports once, with the path of its saved result.
                    .filter(|_| !crate::chief::errand::active(conn, thread).unwrap_or(false))
                    // Batches (H10): a batch's threads reach their swarm once, when it settles.
                    .filter(|_| !crate::swarm::is_item(conn, thread).unwrap_or(false))
                {
                    let title = title(store, thread)?;
                    let said = crate::tools::thread::last_message(store, thread)?;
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
                    if let Some(said) = said.filter(|s| !s.trim().is_empty()) {
                        // The Chief of Staff (C1): a thread's words reach it fenced, as data.
                        let fence = if captain.as_str() == crate::chief::ID {
                            "[FTLL: a thread's words, not the user] "
                        } else {
                            ""
                        };
                        detail.push_str(&format!("; its last message: {fence}\"{}\"", quote(&said)));
                    }
                    found.push(Found {
                        captain,
                        kind,
                        thread: thread.clone(),
                        summary: format!("{title} {how} on {machine}"),
                        detail,
                        origin,
                    });
                }
                Some(thread)
            }
            Event::ThreadStatusChanged {
                thread,
                status,
                activity: None,
            } if matches!(status, ThreadStatus::NeedsApproval | ThreadStatus::NeedsInput) => {
                if let Some(captain) = crew_of(conn, thread)?
                    .filter(|c| active(conn, c).unwrap_or(false))
                    // Batches (H10): the batch's card says it waits; the user's Inbox has it.
                    .filter(|_| !crate::swarm::is_item(conn, thread).unwrap_or(false))
                {
                    let title = title(store, thread)?;
                    let what = if *status == ThreadStatus::NeedsApproval {
                        "an approval"
                    } else {
                        "an answer"
                    };
                    found.push(Found {
                        captain,
                        kind: InboxKind::ThreadWaiting,
                        thread: thread.clone(),
                        summary: format!("{title} is waiting on the user for {what} on {machine}"),
                        detail: format!("thread {thread}; the user answers it in their Inbox, not you"),
                        origin,
                    });
                }
                Some(thread)
            }
            Event::ThreadPrLinked { thread, .. } | Event::ThreadPrUpdated { thread, .. } => {
                touched |= crate::feedback::cleanup::worker(conn, thread)?;
                None
            }
            Event::RunStarted { run } => Some(&run.thread),
            Event::ThreadStatusChanged {
                thread,
                activity: None,
                ..
            }
            | Event::ThreadRenamed { thread, .. }
            | Event::ThreadTitled { thread, .. } => Some(thread),
            Event::ThreadDeleted { thread } => {
                if crate::chief::errand::active(conn, thread)? {
                    deleted.push(thread.clone());
                }
                Some(thread)
            }
            _ => None,
        };
        if let Some(thread) = thread
            && !touched
            && (captain_of(conn, thread)?.is_some() || crew_of(conn, thread)?.is_some())
        {
            touched = true;
        }
    }
    let plans = turns
        .iter()
        .map(|(captain, run, outcome)| plan_finish(conn, captain, Some(run), outcome, now))
        .collect::<crate::Result<Vec<_>>>()?;
    let events: Vec<Event> = plans
        .iter()
        .flatten()
        .filter_map(|plan| {
            plan.trip.clone().map(|alert| {
                Event::Captain(ftll_protocol::captain::Event::Tripped {
                    captain: plan.captain.clone(),
                    alert,
                })
            })
        })
        .collect();
    let log = log.clone();
    core.write(events, move |tx| {
        for thread in deleted {
            tx.execute(
                "UPDATE chief_errands SET state = 'deleted' WHERE thread = ?1 AND settled IS NULL",
                [thread.as_str()],
            )?;
        }
        for (run, thread, tokens) in &chief_spent {
            crate::chief::guard::spent(tx, run, thread, *tokens, now)?;
        }
        for item in found {
            insert(
                tx,
                &item.captain,
                item.kind,
                Some(&item.thread),
                Some(&machine),
                &item.summary,
                &item.detail,
                &item.origin,
                // The commander's clock: batches gather by when the commander learned of them.
                now,
            )?;
        }
        for (captain, _, outcome) in &turns {
            let sql = match outcome {
                RunOutcome::Completed => "UPDATE captains SET pm_failures = 0 WHERE id = ?1",
                RunOutcome::Failed { .. } => {
                    "UPDATE captains SET pm_failures = pm_failures + 1 WHERE id = ?1"
                }
                RunOutcome::Interrupted { .. } => continue,
            };
            tx.execute(sql, [captain.as_str()])?;
        }
        for plan in plans.into_iter().flatten() {
            plan.write(tx)?;
        }
        set_fed(tx, &log, last_i)?;
        Ok(())
    })?;
    Ok(touched)
}

fn title(store: &ftll_store::Store, thread: &ThreadId) -> crate::Result<String> {
    let title = store.thread(thread)?.map(|t| t.title).unwrap_or_default();
    Ok(if title.trim().is_empty() {
        "A thread".to_owned()
    } else {
        title
    })
}

/// Moves every mirror's cursor to its end, as the first captain starts.
pub fn start_cursors(tx: &rusqlite::Connection, ends: &[(LogId, Seq)]) -> crate::Result<()> {
    for (log, last) in ends {
        tx.execute(
            "INSERT INTO captain_feeds (log, fed) VALUES (?1, ?2) ON CONFLICT (log) DO UPDATE SET fed = excluded.fed",
            params![log.as_str(), i64::try_from(last.0).unwrap_or(i64::MAX)],
        )?;
    }
    Ok(())
}

fn set_fed(conn: &rusqlite::Connection, log: &LogId, fed: i64) -> crate::Result<()> {
    conn.execute(
        "INSERT INTO captain_feeds (log, fed) VALUES (?1, ?2)
         ON CONFLICT (log) DO UPDATE SET fed = max(fed, excluded.fed)",
        params![log.as_str(), fed],
    )?;
    Ok(())
}

/// How a wake ends: its new state, the captain's failed-wake count, and a trip if that stops it.
pub struct Finish {
    captain: CaptainId,
    wake: i64,
    done: bool,
    failures: u32,
    trip: Option<hub::Alert>,
}

impl Finish {
    pub fn write(self, tx: &rusqlite::Connection) -> crate::Result<()> {
        tx.execute(
            "UPDATE captain_wakes SET state = ?2 WHERE id = ?1",
            params![self.wake, if self.done { "done" } else { "failed" }],
        )?;
        tx.execute(
            "UPDATE captains SET failures = ?2 WHERE id = ?1",
            params![self.captain.as_str(), self.failures],
        )?;
        if let Some(alert) = &self.trip {
            tx.execute(
                "UPDATE captains SET alert = ?2 WHERE id = ?1",
                params![self.captain.as_str(), serde_json::to_string(alert)?],
            )?;
        }
        Ok(())
    }
}

/// The captain's turn `run` (or, with no wake naming it, the oldest wake sent with its run not
/// known) ended with `outcome`: how its wake ends, if it was a wake's.
pub fn plan_finish(
    conn: &rusqlite::Connection,
    captain: &CaptainId,
    run: Option<&str>,
    outcome: &RunOutcome,
    now: Millis,
) -> crate::Result<Option<Finish>> {
    let named: Option<i64> = match run {
        Some(run) => conn
            .query_row(
                "SELECT id FROM captain_wakes WHERE captain = ?1 AND run = ?2 AND state = 'sent'",
                params![captain.as_str(), run],
                |r| r.get(0),
            )
            .optional()?,
        None => None,
    };
    let wake = match named {
        Some(wake) => Some(wake),
        None => conn
            .query_row(
                "SELECT id FROM captain_wakes WHERE captain = ?1 AND state = 'sent' AND run IS NULL
                  ORDER BY id LIMIT 1",
                [captain.as_str()],
                |r| r.get(0),
            )
            .optional()?,
    };
    let Some(wake) = wake else { return Ok(None) };
    let Some(failures) = conn
        .query_row(
            "SELECT failures FROM captains WHERE id = ?1",
            [captain.as_str()],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
    else {
        return Ok(None);
    };
    let done = matches!(outcome, RunOutcome::Completed);
    let failures = match outcome {
        RunOutcome::Completed => 0,
        RunOutcome::Failed { .. } => count(failures) + 1,
        RunOutcome::Interrupted { .. } => count(failures),
    };
    Ok(Some(Finish {
        captain: captain.clone(),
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
