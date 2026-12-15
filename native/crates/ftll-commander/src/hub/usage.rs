//! What a swarm spent, by role (H11), and its overview's numbers.
//!
//! When a run of one of a swarm's threads finishes, the inbox's feed ([`super::inbox::feed`])
//! reads the run's usage item from the mirror and keeps it in `hub_usage` under the run's id, in the
//! transaction that moves the feed's cursor: a refeed adds nothing, and nothing is read per delta.
//! The role is the thread's part in the swarm when its run finished: the orchestrator, a worker it
//! launched, a delegate (a thread a worker launched), or a dream's worker.

use ftll_protocol::hub::{Metrics, RoleUsage, UsageRole};
use ftll_protocol::{Millis, ProjectId, ThreadId, TokenUsage, TurnItemBody};
use ftll_store::Store;
use rusqlite::{OptionalExtension, params};

use super::{pm_project, worker_project};

const DAY: Millis = 24 * 60 * 60 * 1000;
/// How far back from a thread's newest item its run's usage item is looked for.
const LOOK_BACK: i64 = 64;

/// One finished run's spending, to keep.
#[derive(Debug, Clone, PartialEq)]
pub struct Spent {
    pub run: String,
    pub project: ProjectId,
    pub role: UsageRole,
    pub usage: TokenUsage,
}

/// The project and role of `thread` in a swarm that is on, if it has one.
pub fn role_of(
    conn: &rusqlite::Connection,
    store: &Store,
    thread: &ThreadId,
) -> crate::Result<Option<(ProjectId, UsageRole)>> {
    if let Some(project) = pm_project(conn, thread)? {
        return Ok(Some((project, UsageRole::Orchestrator)));
    }
    // Dreaming (H8): a dream's worker, as its context block reads it, ahead of a worker.
    if let Some(project) = store.thread(thread)?.map(|t| t.project)
        && super::dream::tool::worker_of(conn, &project, thread)?.is_some()
    {
        return Ok(Some((project, UsageRole::Dream)));
    }
    if let Some(project) = worker_project(conn, thread)? {
        return Ok(Some((project, UsageRole::Worker)));
    }
    let delegate: Option<String> = conn
        .query_row(
            "SELECT s.project FROM tool_children c
               JOIN tool_children w ON w.thread = c.parent
               JOIN hub_sessions s ON s.thread = w.parent
               JOIN hubs h ON h.project = s.project AND h.enabled = 1
              WHERE c.thread = ?1",
            [thread.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    Ok(delegate.map(|project| (ProjectId(project), UsageRole::Delegate)))
}

/// The usage item of `run`, among `thread`'s newest items in its mirror.
pub fn of_run(store: &Store, thread: &ThreadId, run: &str) -> crate::Result<Option<TokenUsage>> {
    let mut statement = store
        .conn()
        .prepare("SELECT json FROM items WHERE thread = ?1 AND run = ?2 ORDER BY ordinal DESC LIMIT ?3")?;
    let rows = statement.query_map(params![thread.as_str(), run, LOOK_BACK], |r| {
        r.get::<_, String>(0)
    })?;
    for json in rows {
        if let Ok(item) = serde_json::from_str::<ftll_protocol::TurnItem>(&json?)
            && let TurnItemBody::Usage { usage } = item.body
        {
            return Ok(Some(usage));
        }
    }
    Ok(None)
}

/// Keeps `spent`, once per run.
pub fn record(tx: &rusqlite::Connection, spent: &Spent, at: Millis) -> crate::Result<()> {
    let u = &spent.usage;
    tx.execute(
        "INSERT OR IGNORE INTO hub_usage (run, project, role, input, output, cost, at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            spent.run,
            spent.project.as_str(),
            spent.role.name(),
            i64::try_from(u.input + u.cache_read + u.cache_write).unwrap_or(i64::MAX),
            i64::try_from(u.output + u.reasoning).unwrap_or(i64::MAX),
            u.cost,
            at
        ],
    )?;
    Ok(())
}

fn count(conn: &rusqlite::Connection, sql: &str, project: &ProjectId, since: Millis) -> crate::Result<u32> {
    let n: i64 = conn
        .prepare_cached(sql)?
        .query_row(params![project.as_str(), since], |r| r.get(0))?;
    Ok(u32::try_from(n).unwrap_or_default())
}

/// `project`'s overview numbers at `now`.
pub fn metrics(conn: &rusqlite::Connection, project: &ProjectId, now: Millis) -> crate::Result<Metrics> {
    let since = now - DAY;
    let mut usage = Vec::new();
    // Kept by a trigger as runs are recorded (hub migration step 3): a few rows, not every run.
    let mut statement = conn
        .prepare_cached("SELECT role, runs, input, output, cost FROM hub_usage_totals WHERE project = ?1")?;
    let rows = statement.query_map([project.as_str()], |r| {
        Ok(RoleUsage {
            role: UsageRole::parse(&r.get::<_, String>(0)?),
            runs: u32::try_from(r.get::<_, i64>(1)?).unwrap_or_default(),
            input: u64::try_from(r.get::<_, i64>(2)?).unwrap_or_default(),
            output: u64::try_from(r.get::<_, i64>(3)?).unwrap_or_default(),
            cost: r.get(4)?,
        })
    })?;
    for row in rows {
        usage.push(row?);
    }
    usage.sort_by_key(|u| u.role.map_or(usize::MAX, |role| role as usize));
    Ok(Metrics {
        wakes_day: count(
            conn,
            "SELECT count(*) FROM hub_wakes WHERE project = ?1 AND at > ?2",
            project,
            since,
        )?,
        finished_day: count(
            conn,
            "SELECT count(*) FROM hub_inbox WHERE project = ?1 AND at > ?2
               AND kind IN ('thread_completed', 'thread_failed')",
            project,
            since,
        )?,
        failed_day: count(
            conn,
            "SELECT count(*) FROM hub_inbox WHERE project = ?1 AND at > ?2 AND kind = 'thread_failed'",
            project,
            since,
        )?,
        tasks_open: count(
            conn,
            "SELECT count(*) FROM board_tasks WHERE project = ?1 AND ?2 = ?2
               AND status IN ('todo', 'in_progress', 'in_review')",
            project,
            since,
        )?,
        tasks_done: count(
            conn,
            "SELECT count(*) FROM board_tasks WHERE project = ?1 AND ?2 = ?2 AND status = 'done'",
            project,
            since,
        )?,
        usage,
    })
}
