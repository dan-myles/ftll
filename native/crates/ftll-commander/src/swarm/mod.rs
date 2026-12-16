//! Batches on the commander (`docs/COMMANDER.md` §3.5, unit H10). COMMANDER calls one a swarm
//! launch; the app calls it a batch. The shapes clients and agents see are in
//! [`ftll_protocol::swarm`].
//!
//! - **State** is the `swarm` subject's tables: each batch as launched (`swarm_batches`), each of
//!   its items with its try, machine and thread (`swarm_items`), and every thread any try made
//!   (`swarm_threads`), so a thread left behind by a try that was given up is still known.
//! - **The plan** ([`plan`]) is a function of the core and a clock, run under the core's lock:
//!   it places queued items while fewer than `max_parallel` are at work, reads each working
//!   item's thread from its mirror, tries again per the retry policy, and settles a batch once
//!   every item has: one `swarm.settled` event and one `batch_settled` inbox event, guarded by
//!   the batch's state under the lock and a unique inbox origin.
//! - **Steps** go through the router under request ids made from the item's try
//!   (`swarm/<batch>/<item>/<try>/create`, `…/brief`, `…/stop/<run>`), so a restart sends the same
//!   ids and the satellites' receipts make each land once.
//! - **Placement**: online machines holding a checkout (and allowed by the batch, or by its named
//!   swarm's "runs on"), the least busy first: the most of its own runs going there or this
//!   commander's batch items at work there.
//! - **A machine that goes away**: an item placed there that hasn't started is placed again at
//!   once; one working there is tried again once the machine has been gone its policy's
//!   `lost_after_s` (30 s by default), and its
//!   old run is stopped if the machine comes back.
//!
//! Every change runs under the core's lock, decided on the rows as they stand.

pub mod plan;
pub mod tool;

use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use ftll_protocol::captain::{CaptainId, RunsOn};
use ftll_protocol::hub::InboxKind;
use ftll_protocol::swarm::{
    self as wire, ANSWER_PREVIEW, Batch, BatchId, BatchState, Collect, Item, ItemState, Owner, Placement,
    Retry, Rollup,
};
use ftll_protocol::{ErrorCode, MachineId, Millis, ProjectId, Reply, RequestId, RpcError, ThreadId};
use ftll_store::Subject;
use rusqlite::{OptionalExtension, params};

use crate::core::Core;
use crate::server::Commander;

pub use plan::{Job, Plan};

/// The batches' tables. A step on main never changes.
pub const SWARM: Subject = Subject {
    name: "swarm",
    steps: &[
        // 1: each batch as launched, with its owner and policy, its state and collected report;
        // each item with its try, machine, thread and outcome; and every thread a try made.
        "
    CREATE TABLE swarm_batches (
        id TEXT PRIMARY KEY,
        project TEXT NOT NULL,
        owner TEXT NOT NULL,
        captain TEXT,
        title TEXT NOT NULL,
        by TEXT NOT NULL,
        spec TEXT NOT NULL,
        placement TEXT NOT NULL,
        max_parallel INTEGER NOT NULL,
        attempts INTEGER NOT NULL,
        retry_failed INTEGER NOT NULL,
        lost_after INTEGER NOT NULL,
        collect TEXT NOT NULL,
        models TEXT NOT NULL DEFAULT '[]',
        worktree INTEGER NOT NULL DEFAULT 0,
        state TEXT NOT NULL,
        created INTEGER NOT NULL,
        ended INTEGER,
        report TEXT
    );
    CREATE INDEX swarm_batches_by_state ON swarm_batches (state, created);
    CREATE INDEX swarm_batches_by_owner ON swarm_batches (project, captain, created);
    CREATE TABLE swarm_items (
        batch TEXT NOT NULL,
        idx INTEGER NOT NULL,
        key TEXT NOT NULL,
        model TEXT,
        brief TEXT NOT NULL,
        state TEXT NOT NULL,
        attempt INTEGER NOT NULL DEFAULT 1,
        machine TEXT,
        thread TEXT,
        briefed INTEGER NOT NULL DEFAULT 0,
        started INTEGER,
        ended INTEGER,
        note TEXT,
        answer TEXT,
        PRIMARY KEY (batch, idx)
    );
    CREATE INDEX swarm_items_at_work ON swarm_items (state) WHERE state IN ('starting', 'running', 'waiting');
    CREATE TABLE swarm_threads (
        thread TEXT PRIMARY KEY,
        batch TEXT NOT NULL,
        idx INTEGER NOT NULL,
        attempt INTEGER NOT NULL,
        retired INTEGER,
        at INTEGER NOT NULL
    );
    CREATE INDEX swarm_threads_retired ON swarm_threads (retired) WHERE retired IS NOT NULL;
    ",
        // 2: the target of an item survives restarts, new attempts and later stages.
        "ALTER TABLE swarm_items ADD COLUMN project TEXT NOT NULL DEFAULT '';
     UPDATE swarm_items SET project = (SELECT project FROM swarm_batches WHERE id = swarm_items.batch);",
    ],
    legacy: &[],
};

/// How long a run left behind (a canceled item's, a try given up) is still stopped if it shows.
pub const STOP_WINDOW_MS: Millis = 10 * 60 * 1000;
/// Settled batches each swarm shows, newest first.
const SHOWN_SETTLED: usize = 3;
/// Settled batches older than this leave the stream (their rows and report stay).
const SHOWN_FOR_MS: Millis = 7 * 24 * 60 * 60 * 1000;
/// The most bytes of an item's final answer kept.
pub const MAX_ANSWER: usize = 16 * 1024;
/// The most bytes of a collected report.
pub const MAX_REPORT: usize = 256 * 1024;
/// How long the driver leaves a step that failed before trying it again.
const BACKOFF: Duration = Duration::from_secs(5);
/// How long the driver sleeps with nothing due.
const IDLE: Duration = Duration::from_secs(30);

fn internal(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

fn bad(message: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::BadRequest, message)
}

fn not_found(batch: &BatchId) -> RpcError {
    RpcError::new(ErrorCode::NotFound, format!("no such batch {batch}"))
}

pub(crate) fn count(value: i64) -> u32 {
    u32::try_from(value).unwrap_or_default()
}

/// `text` cut to at most `max` bytes, on a character boundary, marked when cut.
pub(crate) fn cut(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{} …", &text[..end])
}

/// The first `n` characters of `text`, on one line.
fn preview(text: &str, n: usize) -> String {
    let line = text.trim().replace('\n', " ");
    if line.chars().count() <= n {
        return line;
    }
    let mut out: String = line.chars().take(n).collect();
    out.push('…');
    out
}

// Rows

/// One row of `swarm_batches`.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: BatchId,
    pub project: ProjectId,
    pub owner: Owner,
    pub title: String,
    pub by: String,
    pub placement: Placement,
    pub max_parallel: u32,
    pub retry: Retry,
    pub collect: Collect,
    pub models: Vec<String>,
    pub worktree: bool,
    pub state: BatchState,
    pub created: Millis,
    pub ended: Option<Millis>,
    pub report: bool,
}

const ROW: &str = "SELECT id, project, owner, title, by, placement, max_parallel, attempts, retry_failed, collect, \
                   models, worktree, state, created, ended, report IS NOT NULL, lost_after FROM swarm_batches";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    let json = |i: usize| -> rusqlite::Result<String> { r.get(i) };
    Ok(Row {
        id: BatchId(r.get(0)?),
        project: ProjectId(r.get(1)?),
        owner: serde_json::from_str(&json(2)?).unwrap_or(Owner::Project),
        title: r.get(3)?,
        by: r.get(4)?,
        placement: serde_json::from_str(&json(5)?).unwrap_or_default(),
        max_parallel: count(r.get(6)?).max(1),
        retry: Retry {
            attempts: count(r.get(7)?).max(1),
            failed: r.get::<_, i64>(8)? != 0,
            lost_after_s: count(r.get(16)?).max(1),
        },
        collect: serde_json::from_str(&json(9)?).unwrap_or_default(),
        models: serde_json::from_str(&json(10)?).unwrap_or_default(),
        worktree: r.get::<_, i64>(11)? != 0,
        state: BatchState::parse(&r.get::<_, String>(12)?).unwrap_or(BatchState::Done),
        created: r.get(13)?,
        ended: r.get(14)?,
        report: r.get::<_, i64>(15)? != 0,
    })
}

pub fn load(conn: &rusqlite::Connection, id: &BatchId) -> crate::Result<Option<Row>> {
    Ok(conn
        .query_row(&format!("{ROW} WHERE id = ?1"), [id.as_str()], row)
        .optional()?)
}

/// Every batch still running, oldest first.
pub fn running(conn: &rusqlite::Connection) -> crate::Result<Vec<Row>> {
    let mut statement =
        conn.prepare_cached(&format!("{ROW} WHERE state = 'running' ORDER BY created, id"))?;
    let rows = statement.query_map([], row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// One row of `swarm_items`.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemRow {
    pub project: ProjectId,
    pub batch: BatchId,
    pub idx: u32,
    pub key: String,
    pub model: Option<String>,
    pub brief: String,
    pub state: ItemState,
    pub attempt: u32,
    pub machine: Option<MachineId>,
    pub thread: Option<ThreadId>,
    pub briefed: bool,
    pub started: Option<Millis>,
    pub ended: Option<Millis>,
    pub note: Option<String>,
    pub answer: Option<String>,
}

const ITEM: &str = "SELECT batch, idx, key, model, brief, state, attempt, machine, thread, briefed, started, ended, \
                    note, answer, project FROM swarm_items";

fn item(r: &rusqlite::Row<'_>) -> rusqlite::Result<ItemRow> {
    Ok(ItemRow {
        batch: BatchId(r.get(0)?),
        idx: count(r.get(1)?),
        key: r.get(2)?,
        model: r.get(3)?,
        brief: r.get(4)?,
        state: ItemState::parse(&r.get::<_, String>(5)?).unwrap_or(ItemState::Failed),
        attempt: count(r.get(6)?).max(1),
        machine: r.get::<_, Option<String>>(7)?.map(MachineId),
        thread: r.get::<_, Option<String>>(8)?.map(ThreadId),
        briefed: r.get::<_, i64>(9)? != 0,
        started: r.get(10)?,
        ended: r.get(11)?,
        note: r.get(12)?,
        answer: r.get(13)?,
        project: ProjectId(r.get(14)?),
    })
}

/// `batch`'s items, in order.
pub fn items(conn: &rusqlite::Connection, batch: &BatchId) -> crate::Result<Vec<ItemRow>> {
    let mut statement = conn.prepare_cached(&format!("{ITEM} WHERE batch = ?1 ORDER BY idx"))?;
    let rows = statement.query_map([batch.as_str()], item)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Whether `thread` was made by a batch's item (any try). Its turns reach the batch, not its
/// swarm's inbox one by one.
pub fn is_item(conn: &rusqlite::Connection, thread: &ThreadId) -> crate::Result<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM swarm_threads WHERE thread = ?1",
            [thread.as_str()],
            |r| r.get::<_, i64>(0),
        )
        .optional()?
        .is_some())
}

/// The named swarm a batch belongs to, if it belongs to one.
fn captain_of(owner: &Owner) -> Option<&CaptainId> {
    match owner {
        Owner::Named { captain } => Some(captain),
        Owner::Project => None,
    }
}

// Snapshots

fn wire_item(row: ItemRow) -> Item {
    Item {
        project: row.project,
        key: row.key,
        model: row.model,
        state: row.state,
        attempt: row.attempt,
        machine: row.machine,
        thread: row.thread,
        started_at: row.started,
        ended_at: row.ended,
        note: row.note,
        answer: row.answer.as_deref().map(|a| preview(a, ANSWER_PREVIEW)),
    }
}

/// One batch as clients see it.
pub fn snapshot_one(conn: &rusqlite::Connection, row: Row) -> crate::Result<Batch> {
    let items = items(conn, &row.id)?.into_iter().map(wire_item).collect();
    Ok(Batch {
        id: row.id,
        project: row.project,
        owner: row.owner,
        title: row.title,
        by: row.by,
        state: row.state,
        max_parallel: row.max_parallel,
        retry: row.retry,
        collect: row.collect,
        models: row.models,
        items,
        created_at: row.created,
        ended_at: row.ended,
        report: row.report,
    })
}

/// The batches clients see: every one running, and each swarm's latest settled ones from the
/// last week, newest first.
pub fn snapshot(core: &Core, now: Millis) -> crate::Result<Vec<Batch>> {
    let conn = core.conn();
    let rows: Vec<Row> = {
        let mut statement = conn.prepare_cached(&format!(
            "{ROW} WHERE state = 'running' OR ended >= ?1 ORDER BY created DESC, id DESC"
        ))?;
        let rows = statement.query_map([now - SHOWN_FOR_MS], row)?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut shown: std::collections::HashMap<(ProjectId, Owner), usize> = Default::default();
    let mut batches = Vec::new();
    for row in rows {
        if row.state != BatchState::Running {
            let n = shown.entry((row.project.clone(), row.owner.clone())).or_default();
            if *n >= SHOWN_SETTLED {
                continue;
            }
            *n += 1;
        }
        batches.push(snapshot_one(conn, row)?);
    }
    Ok(batches)
}

// Commands

/// Who launched it, as the batch records it: `user`, a thread's id, or `agent:<name>`.
pub fn launched_by_user() -> String {
    "user".into()
}

/// Checks a launch against what the commander holds: its project, its swarm, its machines.
fn check_launch(core: &Core, launch: &wire::Launch) -> Result<Vec<wire::Planned>, RpcError> {
    let planned = launch.planned().map_err(bad)?;
    if core.project(&launch.project).map_err(internal)?.is_none() {
        return Err(RpcError::new(
            ErrorCode::NotFound,
            format!("no such project {}", launch.project),
        ));
    }
    let mut attached = Vec::new();
    match &launch.owner {
        Owner::Named { captain } => {
            let Some(found) = crate::captain::load(core.conn(), captain).map_err(internal)? else {
                return Err(RpcError::new(
                    ErrorCode::NotFound,
                    format!("no such swarm {captain}"),
                ));
            };
            if found.project != launch.project {
                return Err(bad("the batch owner must match the swarm’s home project"));
            }
            attached = found.repositories;
            if found.archived {
                return Err(RpcError::new(
                    ErrorCode::Conflict,
                    "that swarm is archived; restore it first",
                ));
            }
        }
        Owner::Project => {
            let on = crate::hub::load(core.conn(), &launch.project)
                .map_err(internal)?
                .is_some_and(|hub| hub.enabled);
            if !on {
                return Err(RpcError::new(
                    ErrorCode::Conflict,
                    "this project's swarm is off: start it, or start the batch from a named swarm",
                ));
            }
        }
    }
    let mut checked = std::collections::HashSet::new();
    for item in &planned {
        if !checked.insert(&item.project) {
            continue;
        }
        if item.project != launch.project {
            if !attached.contains(&item.project) {
                return Err(bad(
                    "an item names a repository that is not attached to this swarm",
                ));
            }
            let target = core.project(&item.project).map_err(internal)?;
            if target.is_none_or(|p| p.sidebar.archived || p.sidebar.scratch || p.git == Some(false)) {
                return Err(bad("an attached repository is unavailable for new threads"));
            }
        }
        if let Placement::Machines { machines } = &launch.placement {
            let held = core.checkouts(&item.project).map_err(internal)?;
            if !held.iter().any(|h| machines.contains(&h.machine)) {
                return Err(bad(format!(
                    "no selected machine holds a checkout of {}",
                    item.project
                )));
            }
        }
    }
    Ok(planned)
}

/// Starts a batch under the core's lock. The same launch again changes nothing; another under
/// the same id is refused.
pub fn launch(core: &mut Core, launch: wire::Launch, by: &str, now: Millis) -> Result<(), RpcError> {
    launch_with(core, launch, by, now, |_| Ok(()))
}

/// The owner records its handoff in the same transaction as the new batch.
pub(crate) fn launch_with(
    core: &mut Core,
    launch: wire::Launch,
    by: &str,
    now: Millis,
    assigned: impl FnOnce(&rusqlite::Connection) -> crate::Result<()>,
) -> Result<(), RpcError> {
    wire::check_id(&launch.batch).map_err(bad)?;
    let spec = serde_json::to_string(&launch).map_err(internal)?;
    let kept: Option<String> = core
        .conn()
        .query_row(
            "SELECT spec FROM swarm_batches WHERE id = ?1",
            [launch.batch.as_str()],
            |r| r.get(0),
        )
        .optional()
        .map_err(internal)?;
    if let Some(kept) = kept {
        return if kept == spec {
            Ok(())
        } else {
            Err(RpcError::new(
                ErrorCode::Conflict,
                format!("a batch with id {} exists already", launch.batch),
            ))
        };
    }
    let planned = check_launch(core, &launch)?;
    let event = ftll_protocol::Event::Swarm(wire::Event::Launched {
        batch: launch.batch.clone(),
        project: launch.project.clone(),
        owner: launch.owner.clone(),
        title: launch.title.trim().to_owned(),
        items: planned.len() as u32,
    });
    let owner = serde_json::to_string(&launch.owner).map_err(internal)?;
    let placement = serde_json::to_string(&launch.placement).map_err(internal)?;
    let collect = serde_json::to_string(&launch.collect).map_err(internal)?;
    let models = serde_json::to_string(&launch.models).map_err(internal)?;
    let by = by.to_owned();
    let id = launch.batch.clone();
    core.write(vec![event], move |tx| {
        tx.execute(
            "INSERT INTO swarm_batches (id, project, owner, captain, title, by, spec, placement, max_parallel,
               attempts, retry_failed, collect, models, worktree, state, created, lost_after)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, 'running', ?15, ?16)",
            params![
                launch.batch.as_str(),
                launch.project.as_str(),
                owner,
                captain_of(&launch.owner).map(CaptainId::as_str),
                launch.title.trim(),
                by,
                spec,
                placement,
                launch.max_parallel,
                launch.retry.attempts,
                i64::from(launch.retry.failed),
                collect,
                models,
                i64::from(launch.worktree || planned.iter().any(|item| item.project != launch.project)),
                now,
                launch.retry.lost_after_s
            ],
        )?;
        let mut insert = tx.prepare(
            "INSERT INTO swarm_items (batch, idx, key, model, brief, state, project) VALUES (?1, ?2, ?3, ?4, ?5, 'queued', ?6)",
        )?;
        for (idx, item) in planned.iter().enumerate() {
            insert.execute(params![
                launch.batch.as_str(),
                idx as i64,
                item.key,
                item.model,
                item.brief,
                item.project.as_str()
            ])?;
        }
        assigned(tx)
    })
    .map_err(internal)?;
    tracing::info!(batch = %id, "a batch was launched");
    core.hub_signal().bump();
    Ok(())
}

/// Cancels `batch` under the core's lock: what hasn't settled is canceled (its runs are stopped by
/// the next plan), and the batch settles. A batch already settled is left as it is.
pub fn cancel(core: &mut Core, batch: &BatchId, now: Millis) -> Result<(), RpcError> {
    let Some(found) = load(core.conn(), batch).map_err(internal)? else {
        return Err(not_found(batch));
    };
    if found.state != BatchState::Running {
        return Ok(());
    }
    let id = batch.clone();
    core.write(
        vec![ftll_protocol::Event::Swarm(wire::Event::Canceled {
            batch: batch.clone(),
        })],
        move |tx| {
            // Working threads: their runs are stopped by the plan.
            tx.execute(
                "UPDATE swarm_threads SET retired = ?2
                  WHERE retired IS NULL AND thread IN (
                    SELECT thread FROM swarm_items WHERE batch = ?1 AND thread IS NOT NULL
                      AND state IN ('starting', 'running', 'waiting'))",
                params![id.as_str(), now],
            )?;
            tx.execute(
                "UPDATE swarm_items SET state = 'canceled', ended = ?2, note = coalesce(note, 'canceled')
                  WHERE batch = ?1 AND state NOT IN ('done', 'failed', 'canceled')",
                params![id.as_str(), now],
            )?;
            Ok(())
        },
    )
    .map_err(internal)?;
    plan::settle(core, batch, now).map_err(internal)?;
    core.hub_signal().bump();
    Ok(())
}

/// `batch`'s collected report.
pub fn report(conn: &rusqlite::Connection, batch: &BatchId) -> Result<String, RpcError> {
    let found: Option<(String, Option<String>, String)> = conn
        .query_row(
            "SELECT state, report, collect FROM swarm_batches WHERE id = ?1",
            [batch.as_str()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(internal)?;
    let Some((state, report, collect)) = found else {
        return Err(not_found(batch));
    };
    // Issues agents file (I1): what its threads ran into, on the side of their work.
    let issues = crate::feedback::filed_by_batch(conn, batch.as_str()).map_err(internal)?;
    let filed = match issues.as_slice() {
        [] => String::new(),
        list => format!(
            "\n\nIssues its threads filed: {}.",
            list.iter()
                .map(|seq| format!("#{seq}"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    };
    match report {
        Some(text) => Ok(format!("{text}{filed}")),
        None if state == "running" => Err(RpcError::new(
            ErrorCode::Conflict,
            "this batch is still running: its report is collected when every item settles",
        )),
        None if collect.contains("none") => Err(bad("this batch was launched with collect: none")),
        None => Err(RpcError::new(ErrorCode::NotFound, "this batch has no report")),
    }
}

/// Answers a client's `swarm.*` command.
pub async fn command(
    commander: &Arc<Commander>,
    _id: RequestId,
    command: wire::Command,
) -> Result<Reply, RpcError> {
    match command {
        wire::Command::Launch(spec) => {
            commander
                .with(move |inner| {
                    let now = inner.core.now();
                    launch(&mut inner.core, *spec, &launched_by_user(), now)
                })
                .await?;
            Ok(Reply::Accepted)
        }
        wire::Command::Cancel { batch } => {
            commander
                .with(move |inner| {
                    let now = inner.core.now();
                    cancel(&mut inner.core, &batch, now)
                })
                .await?;
            Ok(Reply::Accepted)
        }
        wire::Command::Report { batch } => {
            let wanted = batch.clone();
            let text = commander.read(move |core| report(core.conn(), &wanted)).await?;
            Ok(Reply::Swarm(wire::Reply::Report { batch, text }))
        }
    }
}

// The driver

#[derive(Default)]
struct Doing {
    running: std::collections::HashSet<String>,
    later: std::collections::HashMap<String, Instant>,
}

/// Runs the batches' plan for as long as the commander lives, on the hub's signal (a mirror
/// batch, a machine coming or going, a change) and the plan's own next time.
pub async fn run(commander: Weak<Commander>) {
    let doing = Arc::new(Mutex::new(Doing::default()));
    let mut changes = match commander.upgrade() {
        Some(commander) => commander.hub_signal().subscribe(),
        None => return,
    };
    loop {
        let Some(strong) = commander.upgrade() else { return };
        let planned = strong
            .with(move |inner| {
                let now = inner.core.now();
                plan::plan(&mut inner.core, now).map(|plan| (plan, now))
            })
            .await;
        let mut sleep = IDLE;
        match planned {
            Ok((plan, now)) => {
                if plan.changed {
                    strong.hub_signal().bump();
                }
                if let Some(next) = plan.next {
                    let wait = u64::try_from((next - now).max(0)).unwrap_or_default();
                    sleep = sleep.min(Duration::from_millis(wait));
                }
                for job in plan.jobs {
                    let key = job.key();
                    {
                        let mut doing = doing.lock().unwrap_or_else(PoisonError::into_inner);
                        if doing.running.contains(&key) {
                            continue;
                        }
                        if let Some(at) = doing.later.get(&key) {
                            if *at > Instant::now() {
                                sleep = sleep.min(*at - Instant::now());
                                continue;
                            }
                            doing.later.remove(&key);
                        }
                        doing.running.insert(key.clone());
                    }
                    let (commander, doing) = (strong.clone(), doing.clone());
                    tokio::spawn(async move {
                        let went = execute(&commander, job).await;
                        {
                            let mut held = doing.lock().unwrap_or_else(PoisonError::into_inner);
                            held.running.remove(&key);
                            if !went {
                                held.later.insert(key, Instant::now() + BACKOFF);
                            }
                        }
                        commander.hub_signal().bump();
                    });
                }
            }
            Err(error) => {
                tracing::error!(%error, "the batches could not plan");
                sleep = BACKOFF;
            }
        }
        drop(strong);
        tokio::select! {
            changed = changes.changed() => if changed.is_err() { return },
            () = tokio::time::sleep(sleep.max(Duration::from_millis(1))) => {}
        }
    }
}

/// Carries out one step and records how it went. Returns whether it went (false: back off).
async fn execute(commander: &Arc<Commander>, job: Job) -> bool {
    // Pause, cancellation or a repository setting may have changed since planning.
    if let Job::Create {
        batch, idx, attempt, ..
    }
    | Job::Brief {
        batch, idx, attempt, ..
    } = &job
    {
        let (batch, idx, attempt) = (batch.clone(), *idx, *attempt);
        let ready = commander
            .read(move |core| {
                Ok::<_, crate::Error>(
                    plan::current(core, &batch, idx, attempt)?.is_some()
                        && crate::feedback::cleanup::may_start(core.conn(), &batch)?,
                )
            })
            .await;
        if !ready.unwrap_or(false) {
            return false;
        }
    }
    let (request, command, delivery) = job.command();
    let outcome = if matches!(
        job,
        Job::Create {
            single_repository: true,
            ..
        }
    ) {
        crate::server::router::batch_thread(commander, request, command, delivery).await
    } else {
        crate::server::router::command(commander, request, command, delivery).await
    };
    if let Err(error) = &outcome {
        tracing::info!(key = job.key(), %error, "a batch's step didn't go yet");
    }
    let online = job.machine().is_none_or(|machine| commander.is_online(machine));
    let recorded = commander
        .with(move |inner| {
            let now = inner.core.now();
            plan::record(&mut inner.core, &job, outcome, online, now)
        })
        .await;
    match recorded {
        Ok(went) => went,
        Err(error) => {
            tracing::error!(%error, "a batch's step couldn't be recorded");
            false
        }
    }
}

/// How the swarm a batch belongs to says where its agents run, when it holds them to machines.
pub(crate) fn held_to(core: &Core, row: &Row) -> crate::Result<Option<Vec<MachineId>>> {
    let requested = match &row.placement {
        Placement::Machines { machines } => Some(machines.clone()),
        Placement::Any => None,
    };
    let Some(captain) = captain_of(&row.owner) else {
        return Ok(requested);
    };
    let Some(found) = crate::captain::load(core.conn(), captain)? else {
        return Ok(requested);
    };
    match found.runs_on {
        RunsOn::Machines { mut machines } => {
            if let Some(requested) = requested {
                machines.retain(|machine| requested.contains(machine));
            }
            Ok(Some(machines))
        }
        RunsOn::Any => Ok(requested),
    }
}

/// The inbox event a settled batch leaves in its swarm's inbox.
pub(crate) fn settled_inbox(
    tx: &rusqlite::Connection,
    row: &Row,
    summary: &str,
    detail: &str,
    now: Millis,
) -> crate::Result<()> {
    let origin = format!("batch:{}", row.id);
    match &row.owner {
        Owner::Named { captain } => {
            if crate::captain::load(tx, captain)?.is_some() {
                crate::captain::inbox::insert(
                    tx,
                    captain,
                    InboxKind::BatchSettled,
                    None,
                    None,
                    summary,
                    detail,
                    &origin,
                    now,
                )?;
            }
        }
        Owner::Project => {
            if crate::hub::load(tx, &row.project)?.is_some() {
                crate::hub::inbox::insert(
                    tx,
                    &row.project,
                    InboxKind::BatchSettled,
                    None,
                    None,
                    summary,
                    detail,
                    &origin,
                    now,
                )?;
            }
        }
    }
    Ok(())
}

/// The rollup of `batch`'s items as they stand.
pub fn rollup(conn: &rusqlite::Connection, batch: &BatchId) -> crate::Result<Rollup> {
    let states: Vec<ItemState> = items(conn, batch)?.into_iter().map(|i| i.state).collect();
    Ok(Rollup::of(states.iter()))
}

// Seams for the simulation and tests, which drive the core with no agents.

/// Every batch's id and state, the inbox events batches left, and each `swarm.settled` in the log.
#[doc(hidden)]
#[derive(Debug, Default)]
pub struct Audit {
    pub batches: Vec<(String, String)>,
    /// Inbox origins `batch:<id>`, hub's and captains' together.
    pub inbox: Vec<String>,
    pub settled_events: Vec<String>,
}

#[doc(hidden)]
pub fn audit(core: &Core) -> crate::Result<Audit> {
    let conn = core.conn();
    let mut statement = conn.prepare("SELECT id, state FROM swarm_batches ORDER BY created, id")?;
    let batches = statement
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut inbox = Vec::new();
    for table in ["hub_inbox", "captain_inbox"] {
        let mut statement = conn.prepare(&format!(
            "SELECT origin FROM {table} WHERE origin LIKE 'batch:%' ORDER BY id"
        ))?;
        let rows = statement.query_map([], |r| r.get::<_, String>(0))?;
        inbox.extend(rows.collect::<rusqlite::Result<Vec<_>>>()?);
    }
    let settled_events = core
        .events()?
        .into_iter()
        .filter_map(|record| match record.event {
            ftll_protocol::Event::Swarm(wire::Event::Settled { batch, .. }) => Some(batch.0),
            _ => None,
        })
        .collect();
    Ok(Audit {
        batches,
        inbox,
        settled_events,
    })
}
