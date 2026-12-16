//! The chief's guardrails (C1 1b, `docs/CHIEF.md` §7): what it may start, what it spent, why it
//! acted, and its pause. Everything is checked by the commander, before the act, under the core's
//! lock: a prompt can't talk its way past a number here.
//!
//! - **Budgets.** At most [`THREADS`] of its crew running, [`BATCHES`] of its batches running with
//!   at most [`BATCH_ITEMS`] items each, and [`TOKENS`] tokens a day across its own turns and its
//!   crew's. Usage is recorded for every run in its tree when the run finishes ([`spent`]); a launch
//!   also **reserves** [`RESERVE`] tokens per thread until its first run finishes, so work already
//!   in flight counts before it reports.
//! - **Reasons and audit.** Every changing call the chief makes carries a `reason` argument, taken
//!   off before the tool parses its arguments ([`take_reason`]); the act and its reason are an audit
//!   row ([`audit`]).
//! - **Pause** ([`paused`]): no wakes, no new delegation, until the chosen deadline or a manual resume.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, PoisonError};

use ftll_protocol::{Millis, RequestId, ThreadId, ThreadStatus};
use rusqlite::{Connection, OptionalExtension, params};

use crate::core::Core;

/// Crew threads it may have running.
pub const THREADS: u32 = 6;
/// Its batches running, and items in one.
pub const BATCHES: u32 = 2;
pub const BATCH_ITEMS: u32 = 20;
/// Tokens a day, across its own turns and its crew's.
pub const TOKENS: u64 = 2_000_000;
/// Tokens a launched thread holds until its first run reports.
pub const RESERVE: u64 = 100_000;
/// A reservation no run released is let go after this long.
const RESERVE_FOR: Millis = 2 * 60 * 60 * 1000;
const DAY: Millis = 24 * 60 * 60 * 1000;

/// The chief subject's second step: usage, reservations, and why it is paused.
pub const STEP_2: &str = "
    CREATE TABLE chief_usage (run TEXT PRIMARY KEY, thread TEXT NOT NULL, tokens INTEGER NOT NULL, at INTEGER NOT NULL);
    CREATE INDEX chief_usage_by_age ON chief_usage (at);
    CREATE TABLE chief_reservations (
        request TEXT PRIMARY KEY,
        thread TEXT,
        tokens INTEGER NOT NULL,
        at INTEGER NOT NULL,
        released INTEGER NOT NULL DEFAULT 0
    );
    ALTER TABLE chief ADD COLUMN pause_reason TEXT;
    ALTER TABLE chief_followups ADD COLUMN every INTEGER NOT NULL DEFAULT 3600000;
";

/// What a launch asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Launch {
    Threads(u32),
    Batch { items: u32 },
}

/// The reasons the chief gave, by its call's request id, until the call is audited.
static REASONS: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Default::default);

/// Takes the `reason` off a chief's call's arguments and keeps it for the call's audit row.
pub fn take_reason(request: &RequestId, arguments: &mut serde_json::Value) {
    if let Some(reason) = arguments
        .as_object_mut()
        .and_then(|map| map.remove("reason"))
        .and_then(|r| r.as_str().map(str::to_owned))
        .filter(|r| !r.trim().is_empty())
    {
        REASONS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(request.0.clone(), reason.chars().take(500).collect());
    }
}

/// The reason given for `request` (or the call it was derived from).
pub fn reason(request: &RequestId) -> Option<String> {
    let reasons = REASONS.lock().unwrap_or_else(PoisonError::into_inner);
    let mut key = request.0.as_str();
    loop {
        if let Some(reason) = reasons.get(key) {
            return Some(reason.clone());
        }
        key = key.rsplit_once('/')?.0;
    }
}

/// Whether the chief is paused, and why.
pub fn paused(conn: &Connection) -> crate::Result<Option<String>> {
    Ok(conn
        .query_row("SELECT paused, pause_reason FROM chief WHERE id = 1", [], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?))
        })
        .optional()?
        .filter(|(paused, _)| *paused != 0)
        .map(|(_, reason)| reason.unwrap_or_else(|| "a person paused it".into())))
}

pub fn set_paused(
    tx: &Connection,
    paused: Option<&str>,
    until: Option<Millis>,
    now: Millis,
) -> crate::Result<()> {
    tx.execute(
        "UPDATE chief SET paused = ?1, pause_reason = ?2, updated = ?3, resume_at = ?4 WHERE id = 1",
        params![paused.is_some(), paused, now, until],
    )?;
    crate::autopilot::reschedule(tx, now)
}

/// The wake loop reads the current deadline under the core lock. A later manual
/// pause cancels the timer, even if the previous wake has already been scheduled.
pub(crate) fn resume_due(
    core: &mut Core,
    now: Millis,
    plan: &mut crate::captain::wake::Plan,
) -> crate::Result<()> {
    let Some(at) = core
        .conn()
        .query_row(
            "SELECT resume_at FROM chief WHERE id = 1 AND paused = 1 AND resume_at IS NOT NULL",
            [],
            |r| r.get::<_, Millis>(0),
        )
        .optional()?
    else {
        return Ok(());
    };
    if at > now {
        plan.at(at);
        return Ok(());
    }
    core.write(Vec::new(), |tx| {
        set_paused(tx, None, None, now)?;
        audit(
            tx,
            &RequestId(format!("chief/resume/{at}")),
            "chief.resume",
            None,
            "The scheduled pause ended.",
            now,
        )
    })?;
    plan.changed = true;
    core.scheduler_signal().bump();
    Ok(())
}

/// The start of the commander's day (UTC).
fn day_start(now: Millis) -> Millis {
    now - now.rem_euclid(DAY)
}

/// Tokens spent today and still reserved.
pub fn tokens(conn: &Connection, now: Millis) -> crate::Result<(u64, u64)> {
    let spent: i64 = conn.query_row(
        "SELECT IFNULL(SUM(tokens), 0) FROM chief_usage WHERE at >= ?1",
        [day_start(now)],
        |r| r.get(0),
    )?;
    let reserved: i64 = conn.query_row(
        "SELECT IFNULL(SUM(tokens), 0) FROM chief_reservations WHERE released = 0 AND at >= ?1",
        [now - RESERVE_FOR],
        |r| r.get(0),
    )?;
    Ok((spent.max(0) as u64, reserved.max(0) as u64))
}

/// Its crew threads in a turn now.
fn running(core: &Core) -> crate::Result<u32> {
    let id = ftll_protocol::captain::CaptainId(super::ID.into());
    let crew = crate::captain::crew(core, &id, 500)?;
    // Count each accepted errand even before its scratch thread reaches the mirror.
    let cleanup: u32 = core.conn().query_row(
        "SELECT count(*) FROM issues i JOIN swarm_batches b ON i.batch = b.id WHERE b.state = 'running'",
        [],
        |r| r.get(0),
    )?;
    let mut count = cleanup + crew.iter().filter(|w| w.status == ThreadStatus::Running).count() as u32;
    let mut query = core
        .conn()
        .prepare("SELECT thread FROM chief_errands WHERE settled IS NULL")?;
    for row in query.query_map([], |r| r.get::<_, Option<String>>(0))? {
        let thread = row?.map(ThreadId);
        if !crew
            .iter()
            .any(|w| Some(&w.thread) == thread.as_ref() && w.status == ThreadStatus::Running)
        {
            count += 1;
        }
    }
    if let Some(project) = super::project(core.conn())?
        && crate::hub::dream::live(core.conn(), &project)?.is_some()
    {
        count += 1;
    }
    Ok(count)
}

/// Its batches still running.
fn batches(core: &Core, now: Millis) -> crate::Result<u32> {
    let sessions: Vec<String> = {
        let mut statement = core
            .conn()
            .prepare("SELECT thread FROM captain_sessions WHERE captain = ?1")?;
        let rows = statement.query_map([super::ID], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    Ok(crate::swarm::snapshot(core, now)?
        .iter()
        .filter(|b| b.state == ftll_protocol::swarm::BatchState::Running && sessions.contains(&b.by))
        .count() as u32)
}

/// Whether the chief may launch `launch` now: refused with the reason the chief reads.
pub fn check(core: &Core, launch: Launch, now: Millis) -> Result<(), String> {
    let conn = core.conn();
    let failed = |e: crate::Error| format!("FTLL's construct failed: {e}");
    if let Some(why) = paused(conn).map_err(failed)? {
        return Err(format!(
            "Construct is paused ({why}); it starts nothing until a person resumes it."
        ));
    }
    let threads = match launch {
        Launch::Threads(n) => {
            let now_running = running(core).map_err(failed)?;
            if now_running + n > THREADS {
                return Err(format!(
                    "That would make {} of your threads run at once; the most is {THREADS}. Wait for some to finish, \
                     or ask the user.",
                    now_running + n
                ));
            }
            n
        }
        Launch::Batch { items } => {
            if items > BATCH_ITEMS {
                return Err(format!(
                    "A batch of yours has at most {BATCH_ITEMS} items; this one has {items}."
                ));
            }
            let now_running = batches(core, now).map_err(failed)?;
            if now_running >= BATCHES {
                return Err(format!(
                    "{now_running} of your batches are running; the most is {BATCHES}."
                ));
            }
            items
        }
    };
    let (spent, reserved) = tokens(conn, now).map_err(failed)?;
    let asked = u64::from(threads) * RESERVE;
    if spent + reserved + asked > TOKENS {
        return Err(format!(
            "That would pass today's budget: {spent} tokens spent and {reserved} held for running work, of \
             {TOKENS}. Ask the user to raise it, or wait until tomorrow."
        ));
    }
    Ok(())
}

/// Holds tokens for a launch, under its request id (a resend holds them once).
pub fn reserve(tx: &Connection, request: &RequestId, launch: Launch, now: Millis) -> crate::Result<()> {
    let n = match launch {
        Launch::Threads(n) | Launch::Batch { items: n } => n,
    };
    tx.execute(
        "INSERT OR IGNORE INTO chief_reservations (request, tokens, at) VALUES (?1, ?2, ?3)",
        params![request.as_str(), u64::from(n) * RESERVE, now],
    )?;
    Ok(())
}

/// Names the thread a reservation was made for, once it exists.
pub fn reserved_for(tx: &Connection, request: &RequestId, thread: &ThreadId) -> crate::Result<()> {
    tx.execute(
        "UPDATE chief_reservations SET thread = ?2 WHERE request = ?1",
        params![request.as_str(), thread.as_str()],
    )?;
    Ok(())
}

/// A run of the chief's tree finished: keeps what it spent, and lets go what its launch held.
pub fn spent(tx: &Connection, run: &str, thread: &ThreadId, tokens: u64, now: Millis) -> crate::Result<()> {
    tx.execute(
        "INSERT OR IGNORE INTO chief_usage (run, thread, tokens, at) VALUES (?1, ?2, ?3, ?4)",
        params![run, thread.as_str(), tokens, now],
    )?;
    tx.execute(
        "UPDATE chief_reservations SET released = 1 WHERE thread = ?1",
        [thread.as_str()],
    )?;
    Ok(())
}

/// One act of the chief's, with its reason and outcome. Kept 90 days.
pub fn audit(
    tx: &Connection,
    request: &RequestId,
    action: &str,
    target: Option<&str>,
    outcome: &str,
    now: Millis,
) -> crate::Result<()> {
    let reason = reason(request).unwrap_or_else(|| "(no reason given)".into());
    tx.execute(
        "INSERT INTO chief_audit (action, target, summary, reason, outcome, request, at)
         VALUES (?1, ?2, ?1, ?3, ?4, ?5, ?6)",
        params![action, target, reason, outcome, request.as_str(), now],
    )?;
    tx.execute("DELETE FROM chief_audit WHERE at < ?1", [now - 90 * DAY])?;
    Ok(())
}
