//! The Board (`docs/COMMANDER.md` §3.3), on the commander: a project's tasks, leases, review
//! state and posts. Agents reach it with `project_board` ([`tool`]); people with `board.*`
//! commands and `subscribe_board` ([`view`]).
//!
//! **One writer.** Every change runs through [`apply`] under the core's lock, so changes to a
//! task are serialized, and each one is decided on the rows as they stand and committed in one
//! transaction: a claim is a check and a write with nothing between them, and of two workers on
//! two satellites racing for a task exactly one gets it.
//!
//! **Once per request id.** [`apply`] keeps its outcome (refusals too) under the request id in the
//! same transaction as the change, so a resend replays the first outcome. A different id for the
//! same intent doesn't double-act either: a claim of a task the caller already holds renews it, a
//! completion of a task already in review changes nothing.
//!
//! **The commander's clock.** Leases run out by [`Core::now`], the clock a simulation sets.
//! [`expire`] runs first in every [`apply`] and in the driver ([`run`]), which sleeps until the
//! next lease ends: an expired lease frees its task, emits `board.lease_expired`, and wakes the
//! swarm's orchestrator.
//!
//! **Effects ride the change.** What a change sets off is written in its transaction: the hub's
//! inbox events (only for a hub that is on, never for the orchestrator's own moves), the notices
//! to threads a post mentions (an outbox the driver delivers under ids made from the notice), and
//! the fires of `task_changed` automations.

// Outbox and the decision queue (H4): what waits on a person, as queue entries.
pub mod queue;
pub mod tool;
pub mod view;

use std::sync::{Arc, Weak};
use std::time::Duration;

use ftll_protocol::hub::InboxKind;
use ftll_protocol::hub::board::{
    self as wire, Actor, GENERAL, LEASE_MS, Lease, MAX_BODY, MAX_CHANNEL, MAX_DEPS, MAX_LABEL, MAX_LABELS,
    MAX_LEASE_MS, MAX_TASKS, MAX_TITLE, MIN_LEASE_MS, PostKind, REVIEW_CAP, Review, Task, TaskStatus,
};
use ftll_protocol::placement::Delivery;
use ftll_protocol::{
    Command, ErrorCode, Event, MachineId, Millis, ProjectId, Reply, RequestId, RpcError, ThreadId,
};
use ftll_store::Subject;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::core::Core;
use crate::server::{Commander, router};

/// The Board's tables, migrated after the commander's own. A step on main never changes.
pub const BOARD: Subject = Subject {
    name: "board",
    steps: &[
        // 1: tasks by project and `#seq`, with their lease and review state; their labels and
        // dependencies; each project's next `#seq`; posts; the outcomes of changes by request id;
        // and the notices to threads a post mentioned, an outbox the driver delivers.
        "
    CREATE TABLE board_tasks (
        project TEXT NOT NULL,
        seq INTEGER NOT NULL,
        title TEXT NOT NULL,
        body TEXT NOT NULL DEFAULT '',
        status TEXT NOT NULL,
        priority INTEGER NOT NULL DEFAULT 2,
        creator TEXT NOT NULL,
        result TEXT,
        lease_thread TEXT,
        lease_machine TEXT,
        lease_title TEXT,
        lease_until INTEGER,
        branch TEXT,
        head TEXT,
        pr TEXT,
        round INTEGER NOT NULL DEFAULT 0,
        cap INTEGER NOT NULL DEFAULT 2,
        review_waiting INTEGER NOT NULL DEFAULT 0,
        created INTEGER NOT NULL,
        updated INTEGER NOT NULL,
        PRIMARY KEY (project, seq)
    );
    CREATE INDEX board_tasks_by_status ON board_tasks (project, status, priority, seq);
    CREATE INDEX board_tasks_by_updated ON board_tasks (project, updated);
    CREATE INDEX board_tasks_leases ON board_tasks (lease_until) WHERE lease_until IS NOT NULL;
    CREATE INDEX board_tasks_by_holder ON board_tasks (lease_thread) WHERE lease_thread IS NOT NULL;
    CREATE TABLE board_labels (
        project TEXT NOT NULL,
        seq INTEGER NOT NULL,
        label TEXT NOT NULL,
        PRIMARY KEY (project, seq, label)
    );
    CREATE INDEX board_labels_by_label ON board_labels (project, label, seq);
    CREATE TABLE board_deps (
        project TEXT NOT NULL,
        seq INTEGER NOT NULL,
        on_seq INTEGER NOT NULL,
        PRIMARY KEY (project, seq, on_seq)
    );
    CREATE INDEX board_deps_by_target ON board_deps (project, on_seq);
    CREATE TABLE board_next (project TEXT PRIMARY KEY, seq INTEGER NOT NULL);
    CREATE TABLE board_posts (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        project TEXT NOT NULL,
        channel TEXT NOT NULL,
        kind TEXT NOT NULL,
        thread TEXT,
        author TEXT NOT NULL,
        body TEXT NOT NULL,
        task INTEGER,
        mentions TEXT NOT NULL DEFAULT '[]',
        waiting INTEGER NOT NULL DEFAULT 0,
        at INTEGER NOT NULL
    );
    CREATE INDEX board_posts_by_channel ON board_posts (project, channel, id);
    CREATE INDEX board_posts_waiting ON board_posts (project, waiting) WHERE waiting = 1;
    CREATE TABLE board_receipts (request TEXT PRIMARY KEY, outcome TEXT NOT NULL, at INTEGER NOT NULL);
    CREATE INDEX board_receipts_by_age ON board_receipts (at);
    CREATE TABLE board_notices (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        project TEXT NOT NULL,
        thread TEXT NOT NULL,
        sender TEXT,
        text TEXT NOT NULL,
        state TEXT NOT NULL,
        at INTEGER NOT NULL
    );
    CREATE INDEX board_notices_pending ON board_notices (state, id);
    CREATE INDEX board_notices_by_sender ON board_notices (sender, at);
    ",
        // 2 (Q2): the tasks whose review waits on a person, found without reading every task:
        // every Board page counts them.
        "
    CREATE INDEX board_tasks_review_waiting ON board_tasks (project) WHERE review_waiting = 1;
    ",
        // 3 (S5): the artifacts each task links, by slug, and the tasks linking each artifact.
        "
    CREATE TABLE board_task_artifacts (
        project TEXT NOT NULL,
        seq INTEGER NOT NULL,
        slug TEXT NOT NULL,
        PRIMARY KEY (project, seq, slug)
    );
    CREATE INDEX board_task_artifacts_by_slug ON board_task_artifacts (project, slug, seq);
    ",
        // 4: two asks can have the same cap after a person requests changes or declines.
        "ALTER TABLE board_tasks ADD COLUMN review_ask INTEGER NOT NULL DEFAULT 0;",
    ],
    legacy: &[],
};

/// How long receipts are kept: far longer than any client or satellite resends for.
const KEEP: Millis = 7 * 24 * 60 * 60 * 1000;
/// Notices one thread's posts may send an hour; mentions past it are not delivered.
pub const NOTICES_PER_HOUR: i64 = 20;
/// The most posts a project's Board holds.
pub const MAX_POSTS: i64 = 100_000;
/// The most labels a view filters by.
pub const MAX_LABELS_FILTER: usize = 10;
/// The most threads one post mentions.
pub const MAX_MENTIONS: usize = 10;
/// How long the driver leaves a notice that didn't go before trying again.
const BACKOFF: Duration = Duration::from_secs(5);
/// How long the driver sleeps with nothing due, as a heartbeat.
const IDLE: Duration = Duration::from_secs(30);

/// Who asks for a change: a person, or an agent's thread as its link named it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Who {
    User,
    Commander,
    Agent {
        thread: ThreadId,
        machine: MachineId,
        title: String,
    },
}

impl Who {
    fn actor(&self) -> Actor {
        match self {
            Who::User => Actor::User,
            Who::Commander => Actor::System,
            Who::Agent { thread, machine, .. } => Actor::Agent {
                thread: thread.clone(),
                machine: machine.clone(),
            },
        }
    }

    fn thread(&self) -> Option<&ThreadId> {
        match self {
            Who::User | Who::Commander => None,
            Who::Agent { thread, .. } => Some(thread),
        }
    }

    /// How a person reads who it was.
    fn name(&self) -> String {
        match self {
            Who::User => "You".into(),
            Who::Commander => "Construct".into(),
            Who::Agent { title, thread, .. } if title.trim().is_empty() => format!("Thread {thread}"),
            Who::Agent { title, .. } => title.clone(),
        }
    }
}

/// What to change.
#[derive(Debug, Clone, PartialEq)]
pub enum Op {
    Create {
        title: String,
        body: String,
        priority: Option<u8>,
        labels: Vec<String>,
        depends_on: Vec<u64>,
        /// Artifacts it links, by slug (S5).
        artifacts: Vec<String>,
    },
    /// Edit what a task says or needs. `None` keeps a field.
    Update {
        seq: u64,
        title: Option<String>,
        body: Option<String>,
        priority: Option<u8>,
        labels: Option<Vec<String>>,
        depends_on: Option<Vec<u64>>,
        /// Replaces the artifacts it links (S5).
        artifacts: Option<Vec<String>>,
    },
    /// Cancel, reopen, or (a person, or landing a reviewed task) mark done.
    SetStatus {
        seq: u64,
        status: TaskStatus,
    },
    /// Claim `seq`, or the most urgent task that is ready.
    Claim {
        seq: Option<u64>,
        lease_ms: Option<i64>,
    },
    Renew {
        seq: u64,
        lease_ms: Option<i64>,
    },
    Release {
        seq: u64,
    },
    /// Finish the work: into review when a branch, head or pull request names it, else done.
    Complete {
        seq: u64,
        summary: Option<String>,
        branch: Option<String>,
        head: Option<String>,
        pr: Option<String>,
    },
    /// Land a task in review: done.
    Land {
        seq: u64,
        summary: Option<String>,
    },
    /// Send a task in review back for changes: to do again, its next review a new round.
    Reopen {
        seq: u64,
        summary: Option<String>,
    },
    /// Give the work up: to do again, with why.
    Fail {
        seq: u64,
        summary: String,
    },
    /// A review comment and its disposition, committed together.
    ReviewChanges {
        seq: u64,
        expected_round: u32,
        expected_ask: u64,
        expected_updated: Millis,
        body: String,
    },
    /// One more review round past the cap. A person's only.
    Grant {
        seq: u64,
        ask: u64,
    },
    /// No more review rounds: the ask stops waiting. A person's only.
    Decline {
        seq: u64,
    },
    /// A waiting post stops waiting, unanswered. A person's only.
    Settle {
        post: u64,
    },
    Post {
        channel: Option<String>,
        kind: PostKind,
        body: String,
        task: Option<u64>,
        mentions: Vec<ThreadId>,
        answers: Option<u64>,
    },
}

/// What a change came to, kept under its request id.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Outcome {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<Task>,
    /// Tasks it made ready to claim.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unblocked: Vec<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub post: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

type Answer = Result<Outcome, RpcError>;

fn conflict(message: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::Conflict, message.into())
}

fn missing(seq: u64) -> RpcError {
    RpcError::new(
        ErrorCode::NotFound,
        format!("there is no task #{seq} on this Board"),
    )
}

// Rows

/// One row of `board_tasks`, as the rules need it.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub seq: u64,
    pub title: String,
    pub body: String,
    pub status: TaskStatus,
    pub priority: u8,
    pub creator: String,
    pub result: Option<String>,
    pub lease: Option<Lease>,
    pub review: Review,
    pub created: Millis,
    pub updated: Millis,
}

pub(crate) const ROW: &str = "SELECT seq, title, body, status, priority, creator, result, lease_thread, lease_machine, \
                   lease_title, lease_until, branch, head, pr, round, cap, review_waiting, created, updated, review_ask \
                   FROM board_tasks";

pub(crate) fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    let lease = match (
        r.get::<_, Option<String>>(7)?,
        r.get::<_, Option<String>>(8)?,
        r.get::<_, Option<i64>>(10)?,
    ) {
        (Some(thread), Some(machine), Some(until)) => Some(Lease {
            thread: ThreadId(thread),
            machine: MachineId(machine),
            title: r.get::<_, Option<String>>(9)?.unwrap_or_default(),
            until,
        }),
        _ => None,
    };
    Ok(Row {
        seq: seq_of(r.get(0)?),
        title: r.get(1)?,
        body: r.get(2)?,
        status: TaskStatus::parse(&r.get::<_, String>(3)?).unwrap_or(TaskStatus::Todo),
        priority: u8::try_from(r.get::<_, i64>(4)?).unwrap_or(2),
        creator: r.get(5)?,
        result: r.get(6)?,
        lease,
        review: Review {
            branch: r.get(11)?,
            head: r.get(12)?,
            pr: r.get(13)?,
            round: u32::try_from(r.get::<_, i64>(14)?).unwrap_or_default(),
            cap: u32::try_from(r.get::<_, i64>(15)?).unwrap_or(REVIEW_CAP),
            waiting: r.get::<_, i64>(16)? != 0,
            ask: r.get(19)?,
        },
        created: r.get(17)?,
        updated: r.get(18)?,
    })
}

fn seq_of(value: i64) -> u64 {
    u64::try_from(value).unwrap_or_default()
}

fn int(seq: u64) -> i64 {
    i64::try_from(seq).unwrap_or(i64::MAX)
}

pub fn load(conn: &rusqlite::Connection, project: &ProjectId, seq: u64) -> crate::Result<Option<Row>> {
    // Prepared once per connection: a page loads 50 tasks, and preparing each read cost more
    // than the read.
    Ok(conn
        .prepare_cached(&format!("{ROW} WHERE project = ?1 AND seq = ?2"))?
        .query_row(params![project.as_str(), int(seq)], row)
        .optional()?)
}

pub fn labels(conn: &rusqlite::Connection, project: &ProjectId, seq: u64) -> crate::Result<Vec<String>> {
    let mut statement =
        conn.prepare_cached("SELECT label FROM board_labels WHERE project = ?1 AND seq = ?2 ORDER BY label")?;
    let rows = statement.query_map(params![project.as_str(), int(seq)], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn deps(conn: &rusqlite::Connection, project: &ProjectId, seq: u64) -> crate::Result<Vec<u64>> {
    let mut statement =
        conn.prepare_cached("SELECT on_seq FROM board_deps WHERE project = ?1 AND seq = ?2 ORDER BY on_seq")?;
    let rows = statement.query_map(params![project.as_str(), int(seq)], |r| Ok(seq_of(r.get(0)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

// S5: tasks link artifacts
/// The artifacts task `seq` links, by slug.
pub fn artifacts(conn: &rusqlite::Connection, project: &ProjectId, seq: u64) -> crate::Result<Vec<String>> {
    let mut statement = conn.prepare_cached(
        "SELECT slug FROM board_task_artifacts WHERE project = ?1 AND seq = ?2 ORDER BY slug",
    )?;
    let rows = statement.query_map(params![project.as_str(), int(seq)], |r| r.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The tasks that link artifact `slug`, by `#seq`.
pub fn linking(
    conn: &rusqlite::Connection,
    project: &ProjectId,
    slug: &str,
) -> crate::Result<Vec<wire::TaskRef>> {
    let mut statement = conn.prepare_cached(
        "SELECT b.seq, b.title, b.status FROM board_task_artifacts l
           JOIN board_tasks b ON b.project = l.project AND b.seq = l.seq
          WHERE l.project = ?1 AND l.slug = ?2 ORDER BY b.seq LIMIT 50",
    )?;
    let rows = statement.query_map(params![project.as_str(), slug], |r| {
        Ok((seq_of(r.get(0)?), r.get::<_, String>(1)?, r.get::<_, String>(2)?))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (seq, title, status) = row?;
        out.push(wire::TaskRef {
            seq,
            title,
            status: TaskStatus::parse(&status).unwrap_or(TaskStatus::Todo),
        });
    }
    Ok(out)
}

/// The tasks waiting on `seq`.
pub fn dependents(conn: &rusqlite::Connection, project: &ProjectId, seq: u64) -> crate::Result<Vec<u64>> {
    let mut statement =
        conn.prepare_cached("SELECT seq FROM board_deps WHERE project = ?1 AND on_seq = ?2 ORDER BY seq")?;
    let rows = statement.query_map(params![project.as_str(), int(seq)], |r| Ok(seq_of(r.get(0)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// `seq`'s dependencies that aren't settled, leaving out `except` (one settling now).
pub fn open_blockers(
    conn: &rusqlite::Connection,
    project: &ProjectId,
    seq: u64,
    except: Option<u64>,
) -> crate::Result<u32> {
    let n: i64 = conn
        .prepare_cached(
            "SELECT count(*) FROM board_deps d JOIN board_tasks b ON b.project = d.project AND b.seq = d.on_seq
              WHERE d.project = ?1 AND d.seq = ?2 AND b.status NOT IN ('done', 'cancelled') AND d.on_seq != ?3",
        )?
        .query_row(params![project.as_str(), int(seq), except.map_or(-1, int)], |r| r.get(0))?;
    Ok(u32::try_from(n).unwrap_or_default())
}

/// `row` as clients and agents see it.
pub fn task(conn: &rusqlite::Connection, project: &ProjectId, row: &Row) -> crate::Result<Task> {
    let blocked = !row.status.settled() && open_blockers(conn, project, row.seq, None)? > 0;
    Ok(Task {
        seq: row.seq,
        title: row.title.clone(),
        status: row.status,
        priority: row.priority,
        labels: labels(conn, project, row.seq)?,
        depends_on: deps(conn, project, row.seq)?,
        blocked,
        lease: row.lease.clone(),
        review: (row.review.round > 0 || row.review.waiting || row.status == TaskStatus::InReview)
            .then(|| row.review.clone()),
        created_at: row.created,
        updated_at: row.updated,
        artifacts: artifacts(conn, project, row.seq)?,
    })
}

// Checks

fn check_title(title: &str) -> Result<String, RpcError> {
    let title = title.trim();
    if title.is_empty() {
        return Err(RpcError::bad_request("a task needs a title"));
    }
    if title.chars().count() > MAX_TITLE {
        return Err(RpcError::bad_request(format!(
            "a title is at most {MAX_TITLE} characters"
        )));
    }
    Ok(title.to_owned())
}

fn check_body(what: &str, body: &str) -> Result<(), RpcError> {
    if body.len() > MAX_BODY {
        return Err(RpcError::bad_request(format!(
            "the {what} is {} bytes; the most is {MAX_BODY}",
            body.len()
        )));
    }
    Ok(())
}

fn check_labels(labels: &[String]) -> Result<Vec<String>, RpcError> {
    let mut out: Vec<String> = labels
        .iter()
        .map(|l| l.trim().to_lowercase())
        .filter(|l| !l.is_empty())
        .collect();
    out.sort();
    out.dedup();
    if out.len() > MAX_LABELS {
        return Err(RpcError::bad_request(format!(
            "a task has at most {MAX_LABELS} labels"
        )));
    }
    if let Some(long) = out.iter().find(|l| l.chars().count() > MAX_LABEL) {
        return Err(RpcError::bad_request(format!(
            "label {long:?} is longer than {MAX_LABEL} characters"
        )));
    }
    Ok(out)
}

fn check_artifacts(slugs: &[String]) -> Result<Vec<String>, RpcError> {
    let mut out: Vec<String> = slugs
        .iter()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect();
    out.sort();
    out.dedup();
    if out.len() > wire::MAX_TASK_ARTIFACTS {
        return Err(RpcError::bad_request(format!(
            "a task links at most {} artifacts",
            wire::MAX_TASK_ARTIFACTS
        )));
    }
    for slug in &out {
        ftll_protocol::hub::artifact::check_slug(slug).map_err(RpcError::bad_request)?;
    }
    Ok(out)
}

fn check_priority(priority: Option<u8>) -> Result<Option<u8>, RpcError> {
    match priority {
        Some(p) if p > 3 => Err(RpcError::bad_request("priority is 0 (urgent) to 3 (low)")),
        other => Ok(other),
    }
}

fn lease_ms(asked: Option<i64>) -> i64 {
    asked.unwrap_or(LEASE_MS).clamp(MIN_LEASE_MS, MAX_LEASE_MS)
}

/// `depends_on` for task `seq` (`None`: a new task): each exists, none twice, no cycle.
fn check_deps(
    conn: &rusqlite::Connection,
    project: &ProjectId,
    seq: Option<u64>,
    depends_on: &[u64],
) -> Result<Vec<u64>, RpcError> {
    let mut out = depends_on.to_vec();
    out.sort_unstable();
    out.dedup();
    if out.len() > MAX_DEPS {
        return Err(RpcError::bad_request(format!(
            "a task depends on at most {MAX_DEPS} others"
        )));
    }
    for on in &out {
        if Some(*on) == seq {
            return Err(RpcError::bad_request("a task can't depend on itself"));
        }
        if load(conn, project, *on).map_err(RpcError::internal)?.is_none() {
            return Err(missing(*on));
        }
    }
    // A new task has no dependents, so it closes no cycle. An edited one does if it can reach
    // itself through what it would depend on.
    if let Some(seq) = seq {
        let mut seen = std::collections::HashSet::new();
        let mut stack = out.clone();
        while let Some(at) = stack.pop() {
            if at == seq {
                return Err(RpcError::bad_request(format!(
                    "that would make #{seq} depend on itself through others"
                )));
            }
            if seen.insert(at) {
                stack.extend(deps(conn, project, at).map_err(RpcError::internal)?);
            }
        }
    }
    Ok(out)
}

fn check_channel(channel: Option<&str>) -> Result<String, RpcError> {
    let name = channel.map(|c| c.trim().trim_start_matches('#').to_lowercase());
    let name = name
        .filter(|c| !c.is_empty())
        .unwrap_or_else(|| GENERAL.to_owned());
    if name.chars().count() > MAX_CHANNEL
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(RpcError::bad_request(format!(
            "a channel is a short name of letters, digits, - and _ (at most {MAX_CHANNEL})"
        )));
    }
    Ok(name)
}

// Effects

/// What a change sets off, written in its transaction.
#[derive(Default)]
struct Effects {
    events: Vec<wire::Event>,
    /// Inbox events: kind, summary, detail, origin suffix. Kept only for a hub that is on.
    inbox: Vec<(InboxKind, String, String, String)>,
    /// Threads told of something: thread, text.
    notices: Vec<(ThreadId, String)>,
    /// Automation triggers: state, task, why.
    moves: Vec<(String, u64, String)>,
}

impl Effects {
    fn moved(&mut self, project: &ProjectId, row: &Row, to: TaskStatus, by: &Who) {
        if row.status == to {
            return;
        }
        self.events.push(wire::Event::TaskMoved {
            project: project.clone(),
            seq: row.seq,
            from: row.status,
            to,
            by: by.actor(),
        });
        self.moves.push((
            to.name().to_owned(),
            row.seq,
            format!("#{} {} is {}", row.seq, row.title, to.words().to_lowercase()),
        ));
    }

    fn inbox(&mut self, kind: InboxKind, summary: String, detail: String) {
        self.inbox.push((kind, summary, detail, String::new()));
    }
}

/// The tasks `seq` settling makes ready: those to do whose last open dependency it was.
fn unblocking(
    conn: &rusqlite::Connection,
    project: &ProjectId,
    seq: u64,
    effects: &mut Effects,
) -> crate::Result<Vec<u64>> {
    let mut ready = Vec::new();
    for dependent in dependents(conn, project, seq)? {
        let Some(row) = load(conn, project, dependent)? else {
            continue;
        };
        if row.status != TaskStatus::Todo || open_blockers(conn, project, dependent, Some(seq))? > 0 {
            continue;
        }
        effects.events.push(wire::Event::TaskUnblocked {
            project: project.clone(),
            seq: dependent,
        });
        effects.inbox(
            InboxKind::TaskReady,
            format!("#{dependent} {} is ready", row.title),
            format!("task #{dependent}; its dependencies are done"),
        );
        effects.moves.push((
            "unblocked".into(),
            dependent,
            format!("#{dependent} {} is ready", row.title),
        ));
        ready.push(dependent);
    }
    Ok(ready)
}

/// A post that waits on a person: until the decision queue (H4) takes these, the orchestrator
/// hears of it and the Board shows it waiting. The one place a Board ask reaches a person.
fn needs_person(effects: &mut Effects, author: &str, kind: PostKind, body: &str, post_origin: &str) {
    let first: String = body
        .lines()
        .next()
        .unwrap_or_default()
        .chars()
        .take(120)
        .collect();
    effects.inbox.push((
        InboxKind::BoardMention,
        format!("{author} asked on the Board: {first}"),
        format!("a {} post waiting on the user", kind.name()),
        post_origin.to_owned(),
    ));
}

// Applying

/// A change's rows, written in the transaction that commits it.
type RowWrite = Box<dyn FnOnce(&rusqlite::Transaction<'_>) -> crate::Result<()>>;

/// A change decided: its rows' write, its effects, and its answer (which may be a refusal even
/// with a write, as a review round past the cap is).
struct Decided {
    write: Option<RowWrite>,
    effects: Effects,
    answer: Answer,
}

impl Decided {
    fn refused(error: RpcError) -> Self {
        Self {
            write: None,
            effects: Effects::default(),
            answer: Err(error),
        }
    }
}

/// The outcome kept for `request`, if any.
pub fn receipt(conn: &rusqlite::Connection, request: &RequestId) -> crate::Result<Option<Answer>> {
    let kept: Option<String> = conn
        .query_row(
            "SELECT outcome FROM board_receipts WHERE request = ?1",
            [request.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    Ok(kept.map(|json| serde_json::from_str(&json)).transpose()?)
}

/// Applies `op` to `project`'s Board for `who`, once per `request`, on the commander's clock.
pub fn apply(core: &mut Core, request: &RequestId, who: &Who, project: &ProjectId, op: Op) -> Answer {
    let now = core.now();
    if let Some(kept) = receipt(core.conn(), request).map_err(RpcError::internal)? {
        return kept;
    }
    if core.project(project).map_err(RpcError::internal)?.is_none() {
        return Err(RpcError::new(
            ErrorCode::NotFound,
            format!("no such project {project}"),
        ));
    }
    expire(core, now).map_err(RpcError::internal)?;
    let decided = decide(core, who, project, op, now).map_err(RpcError::internal)?;
    commit(core, request, who, project, decided, now)
}

/// Link the task in the same commit as its creation, including the Board's normal effects.
pub(crate) fn issue_task(
    core: &mut Core,
    issue: u64,
    project: &ProjectId,
    op: Op,
    automatic: bool,
) -> Result<u64, RpcError> {
    let request = RequestId(format!("feedback-task/{issue}"));
    // A commander upgraded between I1's separate writes can already have the Board receipt.
    if let Some(kept) = receipt(core.conn(), &request).map_err(RpcError::internal)? {
        let task = kept?
            .task
            .ok_or_else(|| conflict("the Board didn't make the task"))?
            .seq;
        core.write(Vec::new(), |tx| {
            tx.execute(
                "UPDATE issues SET task_project = ?2, task_seq = ?3, route = 'manual' WHERE seq = ?1",
                params![issue, project.as_str(), task],
            )?;
            Ok(())
        })
        .map_err(RpcError::internal)?;
        return Ok(task);
    }
    let now = core.now();
    let who = if automatic { Who::Commander } else { Who::User };
    let mut decided = decide(core, &who, project, op, now).map_err(RpcError::internal)?;
    let task = decided
        .answer
        .as_ref()
        .map_err(Clone::clone)?
        .task
        .as_ref()
        .ok_or_else(|| conflict("the Board didn't make the task"))?
        .seq;
    let write = decided.write.take();
    let p = project.clone();
    decided.write = Some(Box::new(move |tx| {
        if let Some(write) = write {
            write(tx)?;
        }
        tx.execute(
            "UPDATE issues SET task_project = ?2, task_seq = ?3, updated = ?4,
            route = CASE WHEN ?5 THEN 'assigned' ELSE 'manual' END WHERE seq = ?1",
            params![issue, p.as_str(), task, now, automatic],
        )?;
        Ok(())
    }));
    commit(core, &request, &who, project, decided, now)?;
    Ok(task)
}

/// Writes a decided change, its effects and its receipt in one transaction.
fn commit(
    core: &mut Core,
    request: &RequestId,
    who: &Who,
    project: &ProjectId,
    decided: Decided,
    now: Millis,
) -> Answer {
    let Decided {
        write,
        effects,
        answer,
    } = decided;
    let conn = core.conn();
    let hub = crate::hub::load(conn, project)
        .map_err(RpcError::internal)?
        .filter(|row| row.enabled);
    // The orchestrator's own moves don't wake it.
    let by_pm = hub.as_ref().zip(who.thread()).is_some_and(|(hub, thread)| {
        crate::hub::pm_project(conn, thread).ok().flatten().as_ref() == Some(&hub.project)
    });
    let inbox = if hub.is_some() && !by_pm {
        effects.inbox
    } else {
        Vec::new()
    };
    let actor = who.thread().cloned();
    let fires = crate::scheduler::fire::board(conn, project, actor.as_ref(), &effects.moves, request, now)
        .map_err(RpcError::internal)?;
    let mut events: Vec<Event> = effects.events.into_iter().map(Event::Board).collect();
    events.extend(fires.events);
    let notices = effects.notices;
    let kept = serde_json::to_string(&answer).map_err(RpcError::internal)?;
    let (project_w, request_w) = (project.clone(), request.clone());
    let fired = !fires.inserts.is_empty();
    let sender = actor.clone();
    core.write(events, move |tx| {
        if let Some(write) = write {
            write(tx)?;
        }
        for (n, (kind, summary, detail, origin)) in inbox.into_iter().enumerate() {
            let origin = if origin.is_empty() {
                format!("board:{request_w}:{n}")
            } else {
                origin
            };
            crate::hub::inbox::insert(tx, &project_w, kind, actor.as_ref(), None, &summary, &detail, &origin, now)?;
        }
        for (thread, text) in notices {
            let text = format!("{}\n{text}\n{}", wire::NOTICE_OPEN, wire::NOTICE_CLOSE);
            tx.execute(
                "INSERT INTO board_notices (project, thread, sender, text, state, at) VALUES (?1, ?2, ?3, ?4, 'pending', ?5)",
                params![project_w.as_str(), thread.as_str(), sender.as_ref().map(ThreadId::as_str), text, now],
            )?;
        }
        crate::scheduler::fire::insert_board(tx, fires.inserts, now)?;
        tx.execute(
            "INSERT OR IGNORE INTO board_receipts (request, outcome, at) VALUES (?1, ?2, ?3)",
            params![request_w.as_str(), kept, now],
        )?;
        tx.execute("DELETE FROM board_receipts WHERE at < ?1", [now - KEEP])?;
        tx.execute("DELETE FROM board_notices WHERE state != 'pending' AND at < ?1", [now - KEEP])?;
        Ok(())
    })
    .map_err(RpcError::internal)?;
    core.board_signal().bump();
    // The hub's snapshot and the decision queue carry what on its Board waits on the user.
    core.hub_signal().bump();
    core.queue_signal().bump();
    if fired {
        core.scheduler_signal().bump();
    }
    answer
}

/// Decides `op` on the Board as it stands.
fn decide(core: &Core, who: &Who, project: &ProjectId, op: Op, now: Millis) -> crate::Result<Decided> {
    let conn = core.conn();
    let p = project.clone();
    let mut effects = Effects::default();
    // The task an op names, or its refusal.
    macro_rules! task_or_refuse {
        ($seq:expr) => {
            match load(conn, project, $seq)? {
                Some(row) => row,
                None => return Ok(Decided::refused(missing($seq))),
            }
        };
    }
    macro_rules! refuse {
        ($e:expr) => {
            return Ok(Decided::refused($e))
        };
    }
    // The answer naming `seq` as it will be once written: read back in the answer.
    let after =
        |row: Row, labels: Vec<String>, depends_on: Vec<u64>, artifacts: Vec<String>, blocked: bool| Task {
            seq: row.seq,
            title: row.title.clone(),
            status: row.status,
            priority: row.priority,
            labels,
            depends_on,
            blocked,
            lease: row.lease.clone(),
            review: (row.review.round > 0 || row.review.waiting || row.status == TaskStatus::InReview)
                .then(|| row.review.clone()),
            created_at: row.created,
            updated_at: now,
            artifacts,
        };
    let holder_only = |row: &Row| -> Result<(), RpcError> {
        match (&row.lease, who.thread()) {
            (Some(lease), Some(thread))
                if &lease.thread == thread && row.status == TaskStatus::InProgress =>
            {
                Ok(())
            }
            (Some(lease), _) if row.status == TaskStatus::InProgress => Err(conflict(format!(
                "#{} is claimed by {} (thread {}), not you",
                row.seq,
                if lease.title.is_empty() {
                    "another worker"
                } else {
                    &lease.title
                },
                lease.thread
            ))),
            _ => Err(conflict(format!(
                "#{} is {}, not claimed by you: claim it first",
                row.seq,
                row.status.words().to_lowercase()
            ))),
        }
    };
    let decided = match op {
        Op::Create {
            title,
            body,
            priority,
            labels,
            depends_on,
            artifacts,
        } => {
            let title = match check_title(&title) {
                Ok(t) => t,
                Err(e) => refuse!(e),
            };
            if let Err(e) = check_body("body", &body) {
                refuse!(e);
            }
            let labels = match check_labels(&labels) {
                Ok(l) => l,
                Err(e) => refuse!(e),
            };
            let priority = match check_priority(priority) {
                Ok(p) => p.unwrap_or(2),
                Err(e) => refuse!(e),
            };
            let depends_on = match check_deps(conn, project, None, &depends_on) {
                Ok(d) => d,
                Err(e) => refuse!(e),
            };
            let artifacts = match check_artifacts(&artifacts) {
                Ok(a) => a,
                Err(e) => refuse!(e),
            };
            let next: Option<i64> = conn
                .query_row(
                    "SELECT seq FROM board_next WHERE project = ?1",
                    [project.as_str()],
                    |r| r.get(0),
                )
                .optional()?;
            let seq = seq_of(next.unwrap_or(1));
            if seq > MAX_TASKS {
                refuse!(conflict(format!("this Board holds its most tasks ({MAX_TASKS})")));
            }
            let mut blocked = false;
            for on in &depends_on {
                if let Some(dep) = load(conn, project, *on)? {
                    blocked |= !dep.status.settled();
                }
            }
            let row = Row {
                seq,
                title: title.clone(),
                body: body.clone(),
                status: TaskStatus::Todo,
                priority,
                creator: who.name(),
                result: None,
                lease: None,
                review: Review {
                    cap: REVIEW_CAP,
                    ..Review::default()
                },
                created: now,
                updated: now,
            };
            effects.events.push(wire::Event::TaskCreated {
                project: p.clone(),
                seq,
                by: who.actor(),
            });
            effects
                .moves
                .push(("todo".into(), seq, format!("#{seq} {title} was added")));
            let task = after(
                row.clone(),
                labels.clone(),
                depends_on.clone(),
                artifacts.clone(),
                blocked,
            );
            Decided {
                write: Some(Box::new(move |tx| {
                    tx.execute(
                        "INSERT INTO board_tasks (project, seq, title, body, status, priority, creator, cap, created, updated)
                         VALUES (?1, ?2, ?3, ?4, 'todo', ?5, ?6, ?7, ?8, ?8)",
                        params![p.as_str(), int(seq), row.title, row.body, row.priority, row.creator, REVIEW_CAP, now],
                    )?;
                    tx.execute(
                        "INSERT INTO board_next (project, seq) VALUES (?1, ?2)
                         ON CONFLICT (project) DO UPDATE SET seq = excluded.seq",
                        params![p.as_str(), int(seq + 1)],
                    )?;
                    write_labels(tx, &p, seq, &labels)?;
                    write_deps(tx, &p, seq, &depends_on)?;
                    write_artifacts(tx, &p, seq, &artifacts)?;
                    Ok(())
                })),
                effects,
                answer: Ok(Outcome {
                    task: Some(task),
                    ..Outcome::default()
                }),
            }
        }
        Op::Update {
            seq,
            title,
            body,
            priority,
            labels,
            depends_on,
            artifacts: linked,
        } => {
            let mut row = task_or_refuse!(seq);
            if let Some(title) = title {
                row.title = match check_title(&title) {
                    Ok(t) => t,
                    Err(e) => refuse!(e),
                };
            }
            if let Some(body) = body {
                if let Err(e) = check_body("body", &body) {
                    refuse!(e);
                }
                row.body = body;
            }
            if priority.is_some() {
                row.priority = match check_priority(priority) {
                    Ok(p) => p.unwrap_or(row.priority),
                    Err(e) => refuse!(e),
                };
            }
            let labels = match labels.map(|l| check_labels(&l)).transpose() {
                Ok(Some(l)) => Some(l),
                Ok(None) => None,
                Err(e) => refuse!(e),
            };
            let depends_on = match depends_on
                .map(|d| check_deps(conn, project, Some(seq), &d))
                .transpose()
            {
                Ok(d) => d,
                Err(e) => refuse!(e),
            };
            if depends_on.is_some() && row.status != TaskStatus::Todo {
                refuse!(conflict(format!(
                    "#{seq} is {}: only a task to do takes new dependencies",
                    row.status.words().to_lowercase()
                )));
            }
            let shown_labels = match &labels {
                Some(l) => l.clone(),
                None => self::labels(conn, project, seq)?,
            };
            let shown_deps = match &depends_on {
                Some(d) => d.clone(),
                None => deps(conn, project, seq)?,
            };
            let linked = match linked.map(|a| check_artifacts(&a)).transpose() {
                Ok(a) => a,
                Err(e) => refuse!(e),
            };
            let shown_artifacts = match &linked {
                Some(a) => a.clone(),
                None => artifacts(conn, project, seq)?,
            };
            let mut blocked = false;
            for on in &shown_deps {
                if let Some(dep) = load(conn, project, *on)? {
                    blocked |= !dep.status.settled();
                }
            }
            let task = after(
                row.clone(),
                shown_labels,
                shown_deps,
                shown_artifacts,
                blocked && !row.status.settled(),
            );
            Decided {
                write: Some(Box::new(move |tx| {
                    tx.execute(
                        "UPDATE board_tasks SET title = ?3, body = ?4, priority = ?5, updated = ?6
                          WHERE project = ?1 AND seq = ?2",
                        params![p.as_str(), int(seq), row.title, row.body, row.priority, now],
                    )?;
                    if let Some(labels) = labels {
                        write_labels(tx, &p, seq, &labels)?;
                    }
                    if let Some(deps) = depends_on {
                        write_deps(tx, &p, seq, &deps)?;
                    }
                    if let Some(linked) = linked {
                        write_artifacts(tx, &p, seq, &linked)?;
                    }
                    Ok(())
                })),
                effects,
                answer: Ok(Outcome {
                    task: Some(task),
                    ..Outcome::default()
                }),
            }
        }
        Op::SetStatus { seq, status } => {
            let row = task_or_refuse!(seq);
            if row.status == status {
                let task = task(conn, project, &row)?;
                return Ok(Decided {
                    write: None,
                    effects,
                    answer: Ok(Outcome {
                        task: Some(task),
                        note: Some(format!("#{seq} is {} already", status.words().to_lowercase())),
                        ..Outcome::default()
                    }),
                });
            }
            match status {
                TaskStatus::Cancelled => {}
                TaskStatus::Todo if row.status.settled() || who == &Who::User => {}
                TaskStatus::Done if who == &Who::User || row.status == TaskStatus::InReview => {}
                _ => refuse!(conflict(format!(
                    "#{seq} can't go from {} to {} that way: claim, complete, land or reopen it",
                    row.status.words().to_lowercase(),
                    status.words().to_lowercase()
                ))),
            }
            if status == TaskStatus::Done && open_blockers(conn, project, seq, None)? > 0 {
                refuse!(conflict(format!("#{seq} waits on dependencies that aren't done")));
            }
            // Reopening a settled task would block work already built on it.
            if row.status.settled() && !status.settled() {
                for dependent in dependents(conn, project, seq)? {
                    if load(conn, project, dependent)?
                        .is_some_and(|d| !matches!(d.status, TaskStatus::Todo | TaskStatus::Cancelled))
                    {
                        refuse!(conflict(format!(
                            "#{dependent} builds on #{seq} and has started; reopen it as a new task instead"
                        )));
                    }
                }
            }
            settle(conn, project, row, status, None, who, now, &mut effects)?
        }
        Op::Claim { seq, lease_ms: asked } => {
            let row = match seq {
                Some(seq) => task_or_refuse!(seq),
                None => match next_ready(conn, project)? {
                    Some(row) => row,
                    None => refuse!(RpcError::new(ErrorCode::NotFound, "no task is ready to claim")),
                },
            };
            let Who::Agent {
                thread,
                machine,
                title,
            } = who
            else {
                refuse!(RpcError::bad_request("only an agent claims tasks"));
            };
            let reserved: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM issues WHERE task_project = ?1 AND task_seq = ?2
                    AND route IN ('pending','assigned','queued','active','waiting') AND worker IS NOT ?3)",
                params![p.as_str(), row.seq, thread.as_str()],
                |r| r.get(0),
            )?;
            if reserved {
                refuse!(conflict("The project swarm already has a worker for this issue."));
            }
            let until = now + lease_ms(asked);
            let seq = row.seq;
            match (&row.status, &row.lease) {
                (TaskStatus::InProgress, Some(lease)) if &lease.thread == thread => {
                    // Already this worker's: a claim under a new id renews it.
                }
                (TaskStatus::InProgress, Some(lease)) => refuse!(conflict(format!(
                    "#{seq} is claimed by {} (thread {}) until {}",
                    if lease.title.is_empty() {
                        "another worker"
                    } else {
                        &lease.title
                    },
                    lease.thread,
                    lease.until
                ))),
                (TaskStatus::Todo, _) => {
                    if open_blockers(conn, project, seq, None)? > 0 {
                        refuse!(conflict(format!("#{seq} waits on dependencies that aren't done")));
                    }
                }
                (status, _) => refuse!(conflict(format!(
                    "#{seq} is {}: only a task to do can be claimed",
                    status.words().to_lowercase()
                ))),
            }
            let lease = Lease {
                thread: thread.clone(),
                machine: machine.clone(),
                title: title.clone(),
                until,
            };
            effects.moved(project, &row, TaskStatus::InProgress, who);
            let mut shown = row.clone();
            shown.status = TaskStatus::InProgress;
            shown.lease = Some(lease.clone());
            let task = after(
                shown,
                labels(conn, project, seq)?,
                deps(conn, project, seq)?,
                artifacts(conn, project, seq)?,
                false,
            );
            Decided {
                write: Some(Box::new(move |tx| {
                    tx.execute(
                        "UPDATE board_tasks SET status = 'in_progress', lease_thread = ?3, lease_machine = ?4,
                           lease_title = ?5, lease_until = ?6, updated = ?7 WHERE project = ?1 AND seq = ?2",
                        params![
                            p.as_str(),
                            int(seq),
                            lease.thread.as_str(),
                            lease.machine.as_str(),
                            lease.title,
                            lease.until,
                            now
                        ],
                    )?;
                    Ok(())
                })),
                effects,
                answer: Ok(Outcome {
                    task: Some(task),
                    note: Some(format!(
                        "#{seq} is yours until {until}. Renew before then, complete it, or release it."
                    )),
                    ..Outcome::default()
                }),
            }
        }
        Op::Renew { seq, lease_ms: asked } => {
            let row = task_or_refuse!(seq);
            if let Err(e) = holder_only(&row) {
                refuse!(e);
            }
            let until = now + lease_ms(asked);
            let mut shown = row.clone();
            if let Some(lease) = shown.lease.as_mut() {
                lease.until = until;
            }
            let task = after(
                shown,
                labels(conn, project, seq)?,
                deps(conn, project, seq)?,
                artifacts(conn, project, seq)?,
                false,
            );
            Decided {
                write: Some(Box::new(move |tx| {
                    tx.execute(
                        "UPDATE board_tasks SET lease_until = ?3, updated = ?4 WHERE project = ?1 AND seq = ?2",
                        params![p.as_str(), int(seq), until, now],
                    )?;
                    Ok(())
                })),
                effects,
                answer: Ok(Outcome {
                    task: Some(task),
                    ..Outcome::default()
                }),
            }
        }
        Op::Release { seq } => {
            let row = task_or_refuse!(seq);
            if row.status == TaskStatus::Todo {
                // Released already (or expired): nothing to do.
                return Ok(Decided {
                    write: None,
                    effects,
                    answer: Ok(Outcome {
                        task: Some(task(conn, project, &row)?),
                        note: Some(format!("#{seq} isn't held")),
                        ..Outcome::default()
                    }),
                });
            }
            if let Err(e) = holder_only(&row) {
                refuse!(e);
            }
            back_to_todo(conn, project, row, None, who, now, &mut effects)?
        }
        Op::Fail { seq, summary } => {
            let row = task_or_refuse!(seq);
            if let Err(e) = check_body("summary", &summary) {
                refuse!(e);
            }
            if let Err(e) = holder_only(&row) {
                refuse!(e);
            }
            effects.inbox(
                InboxKind::TaskFailed,
                format!("#{seq} {} failed", row.title),
                format!("task #{seq}; {}", short(&summary)),
            );
            back_to_todo(conn, project, row, Some(summary), who, now, &mut effects)?
        }
        Op::Complete {
            seq,
            summary,
            branch,
            head,
            pr,
        } => {
            let row = task_or_refuse!(seq);
            if let Some(s) = &summary
                && let Err(e) = check_body("summary", s)
            {
                refuse!(e);
            }
            for (what, text) in [("branch", &branch), ("head", &head), ("pr", &pr)] {
                if text.as_ref().is_some_and(|t| t.len() > 500) {
                    refuse!(RpcError::bad_request(format!("the {what} is too long")));
                }
            }
            let reviewed = branch.is_some() || head.is_some() || pr.is_some();
            // A completion repeated under a new id: already where it would go.
            if (reviewed && row.status == TaskStatus::InReview && (head.is_none() || head == row.review.head))
                || (!reviewed && row.status == TaskStatus::Done)
            {
                return Ok(Decided {
                    write: None,
                    effects,
                    answer: Ok(Outcome {
                        task: Some(task(conn, project, &row)?),
                        note: Some(format!("#{seq} is {} already", row.status.words().to_lowercase())),
                        ..Outcome::default()
                    }),
                });
            }
            if let Err(e) = holder_only(&row) {
                refuse!(e);
            }
            if !reviewed {
                if open_blockers(conn, project, seq, None)? > 0 {
                    refuse!(conflict(format!("#{seq} waits on dependencies that aren't done")));
                }
                settle(
                    conn,
                    project,
                    row,
                    TaskStatus::Done,
                    summary,
                    who,
                    now,
                    &mut effects,
                )?
            } else {
                let round = row.review.round + 1;
                if round > row.review.cap {
                    // Past the cap: only a person grants another round. The ask is kept, so the
                    // Board shows it waiting on them.
                    let first = !row.review.waiting;
                    if first {
                        needs_person(
                            &mut effects,
                            &who.name(),
                            PostKind::Review,
                            &format!("#{seq} {} wants review round {round}", row.title),
                            &format!("board:review:{project}:{seq}:{round}:{}", row.review.ask + 1),
                        );
                    }
                    let message = format!(
                        "#{seq} has had {} review rounds, its cap. A person must grant another before it goes \
                         to review again; they have been asked. Keep the lease and wait, or release it.",
                        row.review.round
                    );
                    Decided {
                        write: first.then(|| -> RowWrite {
                            Box::new(move |tx| {
                                tx.execute(
                                    "UPDATE board_tasks SET review_waiting = 1, review_ask = review_ask + 1,
                                     updated = max(updated + 1, ?3) WHERE project = ?1 AND seq = ?2",
                                    params![p.as_str(), int(seq), now],
                                )?;
                                Ok(())
                            })
                        }),
                        effects,
                        answer: Err(conflict(message)),
                    }
                } else {
                    let review = Review {
                        branch: branch.or(row.review.branch.clone()),
                        head: head.or(row.review.head.clone()),
                        pr: pr.or(row.review.pr.clone()),
                        round,
                        cap: row.review.cap,
                        waiting: false,
                        ask: row.review.ask,
                    };
                    effects.moved(project, &row, TaskStatus::InReview, who);
                    effects.inbox(
                        InboxKind::TaskInReview,
                        format!("#{seq} {} is in review", row.title),
                        format!(
                            "task #{seq}, round {round}{}{}",
                            review.pr.as_ref().map(|p| format!(", {p}")).unwrap_or_default(),
                            review
                                .head
                                .as_ref()
                                .map(|h| format!(", head {h}"))
                                .unwrap_or_default()
                        ),
                    );
                    let mut shown = row.clone();
                    shown.status = TaskStatus::InReview;
                    shown.lease = None;
                    shown.review = review.clone();
                    let task = after(
                        shown,
                        labels(conn, project, seq)?,
                        deps(conn, project, seq)?,
                        artifacts(conn, project, seq)?,
                        false,
                    );
                    Decided {
                        write: Some(Box::new(move |tx| {
                            tx.execute(
                                "UPDATE board_tasks SET status = 'in_review', lease_thread = NULL, lease_machine = NULL,
                                   lease_title = NULL, lease_until = NULL, branch = ?3, head = ?4, pr = ?5, round = ?6,
                                   review_waiting = 0, result = coalesce(?7, result), updated = ?8
                                 WHERE project = ?1 AND seq = ?2",
                                params![
                                    p.as_str(),
                                    int(seq),
                                    review.branch,
                                    review.head,
                                    review.pr,
                                    review.round,
                                    summary,
                                    now
                                ],
                            )?;
                            Ok(())
                        })),
                        effects,
                        answer: Ok(Outcome {
                            task: Some(task),
                            note: Some(format!(
                                "#{seq} is in review (round {round} of {}).",
                                row.review.cap
                            )),
                            ..Outcome::default()
                        }),
                    }
                }
            }
        }
        Op::Land { seq, summary } => {
            let row = task_or_refuse!(seq);
            if row.status == TaskStatus::Done {
                return Ok(Decided {
                    write: None,
                    effects,
                    answer: Ok(Outcome {
                        task: Some(task(conn, project, &row)?),
                        note: Some(format!("#{seq} is done already")),
                        ..Outcome::default()
                    }),
                });
            }
            if row.status != TaskStatus::InReview {
                refuse!(conflict(format!("#{seq} isn't in review")));
            }
            if open_blockers(conn, project, seq, None)? > 0 {
                refuse!(conflict(format!("#{seq} waits on dependencies that aren't done")));
            }
            settle(
                conn,
                project,
                row,
                TaskStatus::Done,
                summary,
                who,
                now,
                &mut effects,
            )?
        }
        Op::Reopen { seq, summary } => {
            let row = task_or_refuse!(seq);
            if row.status != TaskStatus::InReview {
                refuse!(conflict(format!("#{seq} isn't in review")));
            }
            back_to_todo(conn, project, row, summary, who, now, &mut effects)?
        }
        Op::ReviewChanges {
            seq,
            expected_round,
            expected_ask,
            expected_updated,
            body,
        } => {
            if who != &Who::User {
                refuse!(RpcError::new(
                    ErrorCode::Forbidden,
                    "Only a person can request changes here."
                ));
            }
            let row = task_or_refuse!(seq);
            let in_review = row.status == TaskStatus::InReview;
            if row.review.round != expected_round
                || row.review.ask != expected_ask
                || row.updated != expected_updated
                || !(in_review || row.review.waiting && !row.status.settled())
            {
                refuse!(conflict(format!(
                    "Review #{seq} changed. Check the latest version before sending."
                )));
            }
            return request_changes(core, project, row, body, now);
        }
        Op::Grant { seq, ask } => {
            if who != &Who::User {
                refuse!(RpcError::new(
                    ErrorCode::Forbidden,
                    "only a person can grant another review round"
                ));
            }
            let row = task_or_refuse!(seq);
            if !row.review.waiting || row.review.ask != ask {
                refuse!(conflict("This review request changed. Check the Board."));
            }
            let cap = row.review.cap.max(row.review.round) + 1;
            effects.events.push(wire::Event::ReviewGranted {
                project: p.clone(),
                seq,
                cap,
            });
            effects.inbox(
                InboxKind::BoardAnswer,
                format!("You granted #{seq} {} another review round", row.title),
                format!("task #{seq} may go to review {cap} times"),
            );
            if let Some(lease) = &row.lease {
                effects.notices.push((
                    lease.thread.clone(),
                    format!(
                        "The user granted task #{seq} another review round. Complete it again to send it to review."
                    ),
                ));
            }
            let mut shown = row.clone();
            shown.review.cap = cap;
            shown.review.waiting = false;
            let blocked = open_blockers(conn, project, seq, None)? > 0 && !row.status.settled();
            let task = after(
                shown,
                labels(conn, project, seq)?,
                deps(conn, project, seq)?,
                artifacts(conn, project, seq)?,
                blocked,
            );
            Decided {
                write: Some(Box::new(move |tx| {
                    tx.execute(
                        "UPDATE board_tasks SET cap = ?3, review_waiting = 0, updated = ?4 WHERE project = ?1 AND seq = ?2",
                        params![p.as_str(), int(seq), cap, now],
                    )?;
                    Ok(())
                })),
                effects,
                answer: Ok(Outcome {
                    task: Some(task),
                    ..Outcome::default()
                }),
            }
        }
        Op::Decline { seq } => {
            if who != &Who::User {
                refuse!(RpcError::new(
                    ErrorCode::Forbidden,
                    "only a person decides review rounds"
                ));
            }
            let row = task_or_refuse!(seq);
            if !row.review.waiting {
                return Ok(Decided {
                    write: None,
                    effects,
                    answer: Ok(Outcome::default()),
                });
            }
            effects.inbox(
                InboxKind::BoardAnswer,
                format!(
                    "You kept #{seq} {} at {} review rounds",
                    row.title, row.review.round
                ),
                format!("task #{seq} gets no more review rounds"),
            );
            if let Some(lease) = &row.lease {
                effects.notices.push((
                    lease.thread.clone(),
                    format!(
                        "The user didn't grant task #{seq} another review round. Release it, or ask the orchestrator what next."
                    ),
                ));
            }
            Decided {
                write: Some(Box::new(move |tx| {
                    tx.execute(
                        "UPDATE board_tasks SET review_waiting = 0, updated = ?3 WHERE project = ?1 AND seq = ?2",
                        params![p.as_str(), int(seq), now],
                    )?;
                    Ok(())
                })),
                effects,
                answer: Ok(Outcome::default()),
            }
        }
        Op::Settle { post } => {
            if who != &Who::User {
                refuse!(RpcError::new(
                    ErrorCode::Forbidden,
                    "only a person settles a waiting post"
                ));
            }
            Decided {
                write: Some(Box::new(move |tx| {
                    tx.execute(
                        "UPDATE board_posts SET waiting = 0 WHERE project = ?1 AND id = ?2",
                        params![p.as_str(), int(post)],
                    )?;
                    Ok(())
                })),
                effects,
                answer: Ok(Outcome {
                    post: Some(post),
                    ..Outcome::default()
                }),
            }
        }
        Op::Post {
            channel,
            kind,
            body,
            task: about,
            mentions,
            answers,
        } => {
            let channel = match check_channel(channel.as_deref()) {
                Ok(c) => c,
                Err(e) => refuse!(e),
            };
            if body.trim().is_empty() {
                refuse!(RpcError::bad_request("a post needs a body"));
            }
            let posts: i64 = conn.query_row(
                "SELECT count(*) FROM board_posts WHERE project = ?1",
                [project.as_str()],
                |r| r.get(0),
            )?;
            if posts >= MAX_POSTS {
                refuse!(conflict(format!("this Board holds its most posts ({MAX_POSTS})")));
            }
            if let Err(e) = check_body("body", &body) {
                refuse!(e);
            }
            if let Some(seq) = about
                && load(conn, project, seq)?.is_none()
            {
                refuse!(missing(seq));
            }
            let mut named: Vec<ThreadId> = mentions;
            named.sort();
            named.dedup();
            if named.len() > MAX_MENTIONS {
                refuse!(RpcError::bad_request(format!(
                    "a post mentions at most {MAX_MENTIONS} threads"
                )));
            }
            for thread in &named {
                let known = crate::hub::mirrored(core, thread).is_some_and(|t| &t.project == project);
                if !known {
                    refuse!(RpcError::bad_request(format!(
                        "there is no thread {thread} in this project to mention"
                    )));
                }
            }
            let pm = crate::hub::load(conn, project)?
                .filter(|h| h.enabled)
                .and_then(|h| h.pm);
            let author = who.name();
            let next_id: i64 =
                conn.query_row("SELECT coalesce(max(id), 0) + 1 FROM board_posts", [], |r| {
                    r.get(0)
                })?;
            let post_id = seq_of(next_id);
            let origin = format!("board:post:{post_id}");
            let first: String = body
                .lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(160)
                .collect();
            // Mentions: the orchestrator hears through its inbox, other threads get a notice,
            // within the sender's hourly allowance.
            let sent: i64 = match who.thread() {
                Some(sender) => conn.query_row(
                    "SELECT count(*) FROM board_notices WHERE sender = ?1 AND at > ?2",
                    params![sender.as_str(), now - 3_600_000],
                    |r| r.get(0),
                )?,
                None => 0,
            };
            let mut allowance = if who.thread().is_some() {
                (NOTICES_PER_HOUR - sent).max(0)
            } else {
                i64::MAX
            };
            // Peer notices (N3/S5): an agent's post is one hop past the work it is doing, and its
            // notices carry that hop as an agent's message does, so mentions back and forth stop
            // where messages would. A person's post starts afresh.
            let (hop, header) = match &who {
                Who::Agent { thread, title, .. } => {
                    let hop = crate::tools::talk::hop_of_thread(core, thread)? + 1;
                    (hop, crate::tools::talk::board_attribution(title, thread, hop))
                }
                Who::User | Who::Commander => (0, String::new()),
            };
            let too_far = hop > crate::tools::talk::MAX_HOPS;
            let mut skipped = Vec::new();
            let mut unhopped = Vec::new();
            for thread in &named {
                if Some(thread) == who.thread() {
                    continue;
                }
                if Some(thread) == pm.as_ref() {
                    effects.inbox.push((
                        InboxKind::BoardMention,
                        format!("{author} mentioned you on the Board: {first}"),
                        format!("post {post_id} in #{channel}"),
                        format!("{origin}:{thread}"),
                    ));
                } else if too_far {
                    unhopped.push(thread.to_string());
                } else if allowance > 0 {
                    allowance -= 1;
                    effects.notices.push((
                        thread.clone(),
                        format!(
                            "{header}{author} mentioned you on the Board in #{channel}{}:\n\n{body}\n\nReply with project_board (post).",
                            about.map(|s| format!(" about task #{s}")).unwrap_or_default()
                        ),
                    ));
                } else {
                    skipped.push(thread.to_string());
                }
            }
            // A question or review request from an agent that names no one waits on a person.
            let waiting = who.thread().is_some()
                && named.is_empty()
                && matches!(kind, PostKind::Question | PostKind::Review);
            if waiting {
                needs_person(&mut effects, &author, kind, &body, &origin);
            }
            // A person's answer: the post it answers waits no longer, and its asker hears.
            let mut answered = None;
            if let Some(answers) = answers {
                let asked: Option<(Option<String>, String)> = conn
                    .query_row(
                        "SELECT thread, body FROM board_posts WHERE id = ?1 AND project = ?2",
                        params![int(answers), project.as_str()],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?;
                let Some((asker, question)) = asked else {
                    refuse!(RpcError::new(
                        ErrorCode::NotFound,
                        format!("no post {answers} to answer")
                    ));
                };
                if let Some(asker) = asker.map(ThreadId).filter(|a| Some(a) != pm.as_ref()) {
                    if too_far {
                        unhopped.push(asker.to_string());
                    } else {
                        effects.notices.push((
                            asker,
                            format!(
                                "{header}{author} answered your Board post \"{}\":\n\n{body}",
                                short(&question)
                            ),
                        ));
                    }
                }
                effects.inbox.push((
                    InboxKind::BoardAnswer,
                    format!("{author} answered on the Board: {first}"),
                    format!("post {post_id} answers post {answers}"),
                    format!("{origin}:answer"),
                ));
                answered = Some(answers);
            }
            effects.events.push(wire::Event::Posted {
                project: p.clone(),
                post: post_id,
                kind,
                by: who.actor(),
            });
            let mentions_json = serde_json::to_string(&named)?;
            let thread = who.thread().cloned();
            Decided {
                write: Some(Box::new(move |tx| {
                    tx.execute(
                        "INSERT INTO board_posts (id, project, channel, kind, thread, author, body, task, mentions, waiting, at)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                        params![
                            next_id,
                            p.as_str(),
                            channel,
                            kind.name(),
                            thread.as_ref().map(ThreadId::as_str),
                            author,
                            body,
                            about.map(int),
                            mentions_json,
                            waiting,
                            now
                        ],
                    )?;
                    if let Some(answers) = answered {
                        tx.execute("UPDATE board_posts SET waiting = 0 WHERE id = ?1", [int(answers)])?;
                    }
                    Ok(())
                })),
                effects,
                answer: Ok(Outcome {
                    post: Some(post_id),
                    note: {
                        let mut notes = Vec::new();
                        if !unhopped.is_empty() {
                            notes.push(format!(
                                "FTLL told no one ({}): this conversation between agents has gone {} hops, \
                                 the most. The post is on the Board for a person to pick up.",
                                unhopped.join(", "),
                                crate::tools::talk::MAX_HOPS
                            ));
                        }
                        if !skipped.is_empty() {
                            notes.push(format!(
                                "You sent {NOTICES_PER_HOUR} notices this hour, the most: {} weren't told.",
                                skipped.join(", ")
                            ));
                        }
                        (!notes.is_empty()).then(|| notes.join(" "))
                    },
                    ..Outcome::default()
                }),
            }
        }
    };
    Ok(decided)
}

/// Reuse posting for its validation, history and receipt. A worker still holding the
/// task gets the note directly. Reviewed work has no lease and returns to the queue.
fn request_changes(
    core: &Core,
    project: &ProjectId,
    row: Row,
    body: String,
    now: Millis,
) -> crate::Result<Decided> {
    let seq = row.seq;
    let now = now.max(row.updated.saturating_add(1));
    let post = Op::Post {
        channel: Some("review".into()),
        kind: PostKind::Review,
        body: body.clone(),
        task: Some(seq),
        mentions: Vec::new(),
        answers: None,
    };
    let mut decided = decide(core, &Who::User, project, post, now)?;
    if decided.answer.is_err() {
        return Ok(decided);
    }
    decided.effects.inbox(
        InboxKind::BoardAnswer,
        format!("Changes requested on #{seq} {}", row.title),
        body.clone(),
    );
    if let Some(lease) = &row.lease {
        decided.effects.notices.push((
            lease.thread.clone(),
            format!("Changes requested on task #{seq}. The review cap is unchanged.\n\n{body}"),
        ));
    }
    let update = if row.status == TaskStatus::InReview {
        let mut reopened = back_to_todo(
            core.conn(),
            project,
            row,
            Some(body),
            &Who::User,
            now,
            &mut decided.effects,
        )?;
        decided.effects = reopened.effects;
        reopened.write.take()
    } else {
        let project = project.clone();
        let write: RowWrite = Box::new(move |tx| {
            tx.execute(
                "UPDATE board_tasks SET review_waiting = 0, updated = ?3 WHERE project = ?1 AND seq = ?2",
                params![project.as_str(), int(seq), now],
            )?;
            Ok(())
        });
        Some(write)
    };
    let post = decided.write.take();
    decided.write = Some(Box::new(move |tx| {
        if let Some(post) = post {
            post(tx)?;
        }
        if let Some(update) = update {
            update(tx)?;
        }
        Ok(())
    }));
    Ok(decided)
}

fn short(text: &str) -> String {
    let line: String = text.trim().replace('\n', " ").chars().take(200).collect();
    line
}

// S5
fn write_artifacts(
    tx: &rusqlite::Connection,
    project: &ProjectId,
    seq: u64,
    slugs: &[String],
) -> crate::Result<()> {
    tx.execute(
        "DELETE FROM board_task_artifacts WHERE project = ?1 AND seq = ?2",
        params![project.as_str(), int(seq)],
    )?;
    for slug in slugs {
        tx.execute(
            "INSERT INTO board_task_artifacts (project, seq, slug) VALUES (?1, ?2, ?3)",
            params![project.as_str(), int(seq), slug],
        )?;
    }
    Ok(())
}

fn write_labels(
    tx: &rusqlite::Connection,
    project: &ProjectId,
    seq: u64,
    labels: &[String],
) -> crate::Result<()> {
    tx.execute(
        "DELETE FROM board_labels WHERE project = ?1 AND seq = ?2",
        params![project.as_str(), int(seq)],
    )?;
    for label in labels {
        tx.execute(
            "INSERT INTO board_labels (project, seq, label) VALUES (?1, ?2, ?3)",
            params![project.as_str(), int(seq), label],
        )?;
    }
    Ok(())
}

fn write_deps(tx: &rusqlite::Connection, project: &ProjectId, seq: u64, deps: &[u64]) -> crate::Result<()> {
    tx.execute(
        "DELETE FROM board_deps WHERE project = ?1 AND seq = ?2",
        params![project.as_str(), int(seq)],
    )?;
    for on in deps {
        tx.execute(
            "INSERT INTO board_deps (project, seq, on_seq) VALUES (?1, ?2, ?3)",
            params![project.as_str(), int(seq), int(*on)],
        )?;
    }
    Ok(())
}

/// The most urgent task to do with nothing open before it and no live lease.
fn next_ready(conn: &rusqlite::Connection, project: &ProjectId) -> crate::Result<Option<Row>> {
    Ok(conn
        .query_row(
            &format!(
                "{ROW} t WHERE project = ?1 AND status = 'todo'
                 AND NOT EXISTS (SELECT 1 FROM issues i WHERE i.task_project = t.project AND i.task_seq = t.seq
                    AND i.route IN ('pending','assigned','queued','active','waiting')) AND NOT EXISTS (
                   SELECT 1 FROM board_deps d JOIN board_tasks b ON b.project = d.project AND b.seq = d.on_seq
                    WHERE d.project = t.project AND d.seq = t.seq AND b.status NOT IN ('done', 'cancelled'))
                 ORDER BY priority, seq LIMIT 1"
            ),
            [project.as_str()],
            row,
        )
        .optional()?)
}

/// `row` settles at `to` (done or cancelled, or done after review): its lease ends, its
/// dependents whose last open dependency it was become ready.
#[expect(
    clippy::too_many_arguments,
    reason = "the task's row, its new status and who moved it, settled in one transaction"
)]
fn settle(
    conn: &rusqlite::Connection,
    project: &ProjectId,
    row: Row,
    to: TaskStatus,
    summary: Option<String>,
    who: &Who,
    now: Millis,
    effects: &mut Effects,
) -> crate::Result<Decided> {
    let seq = row.seq;
    effects.moved(project, &row, to, who);
    if to == TaskStatus::Done {
        effects.inbox(
            InboxKind::TaskCompleted,
            format!("#{seq} {} is done", row.title),
            format!(
                "task #{seq}{}",
                summary
                    .as_ref()
                    .map(|s| format!("; {}", short(s)))
                    .unwrap_or_default()
            ),
        );
    }
    // Reopening a settled task can't unblock anything; settling one can.
    let unblocked = if to.settled() && !row.status.settled() {
        unblocking(conn, project, seq, effects)?
    } else {
        Vec::new()
    };
    let mut shown = row.clone();
    shown.status = to;
    shown.lease = None;
    let mut task = task(conn, project, &shown)?;
    task.updated_at = now;
    task.lease = None;
    let p = project.clone();
    Ok(Decided {
        write: Some(Box::new(move |tx| {
            tx.execute(
                "UPDATE board_tasks SET status = ?3, lease_thread = NULL, lease_machine = NULL, lease_title = NULL,
                   lease_until = NULL, review_waiting = 0, result = coalesce(?4, result), updated = ?5
                 WHERE project = ?1 AND seq = ?2",
                params![p.as_str(), int(seq), to.name(), summary, now],
            )?;
            Ok(())
        })),
        effects: std::mem::take(effects),
        answer: Ok(Outcome {
            task: Some(task),
            unblocked,
            ..Outcome::default()
        }),
    })
}

/// `row` goes back to do: its lease ends, and `summary` says why.
fn back_to_todo(
    conn: &rusqlite::Connection,
    project: &ProjectId,
    row: Row,
    summary: Option<String>,
    who: &Who,
    now: Millis,
    effects: &mut Effects,
) -> crate::Result<Decided> {
    let seq = row.seq;
    effects.moved(project, &row, TaskStatus::Todo, who);
    let mut shown = row.clone();
    shown.status = TaskStatus::Todo;
    shown.lease = None;
    let mut task = task(conn, project, &shown)?;
    task.updated_at = now;
    let p = project.clone();
    Ok(Decided {
        write: Some(Box::new(move |tx| {
            tx.execute(
                "UPDATE board_tasks SET status = 'todo', lease_thread = NULL, lease_machine = NULL, lease_title = NULL,
                   lease_until = NULL, result = coalesce(?3, result), updated = ?4
                 WHERE project = ?1 AND seq = ?2",
                params![p.as_str(), int(seq), summary, now],
            )?;
            Ok(())
        })),
        effects: std::mem::take(effects),
        answer: Ok(Outcome {
            task: Some(task),
            ..Outcome::default()
        }),
    })
}

// Expiry

/// Frees every task whose lease ran out by `now`, each in its own transaction with its effects:
/// `board.lease_expired`, the hub's `lease_expired` inbox event, and `task_changed` fires.
/// Returns when the next lease ends.
pub fn expire(core: &mut Core, now: Millis) -> crate::Result<Option<Millis>> {
    loop {
        let due: Option<(String, i64)> = core
            .conn()
            .query_row(
                "SELECT project, seq FROM board_tasks WHERE lease_until IS NOT NULL AND lease_until <= ?1
                  ORDER BY lease_until, project, seq LIMIT 1",
                [now],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((project, seq)) = due else { break };
        let project = ProjectId(project);
        let seq = seq_of(seq);
        let Some(row) = load(core.conn(), &project, seq)? else {
            continue;
        };
        let Some(lease) = row.lease.clone() else { continue };
        let mut effects = Effects::default();
        effects.events.push(wire::Event::LeaseExpired {
            project: project.clone(),
            seq,
            thread: lease.thread.clone(),
        });
        effects.events.push(wire::Event::TaskMoved {
            project: project.clone(),
            seq,
            from: row.status,
            to: TaskStatus::Todo,
            by: Actor::System,
        });
        let holder = if lease.title.is_empty() {
            format!("thread {}", lease.thread)
        } else {
            lease.title.clone()
        };
        effects.inbox(
            InboxKind::LeaseExpired,
            format!("{holder}'s lease on #{seq} {} ran out", row.title),
            format!(
                "task #{seq} is to do again; it was held by thread {} on {}",
                lease.thread, lease.machine
            ),
        );
        effects.moves.push((
            "lease_expired".into(),
            seq,
            format!("The lease on #{seq} {} ran out", row.title),
        ));
        let p = project.clone();
        let decided = Decided {
            write: Some(Box::new(move |tx| {
                tx.execute(
                    "UPDATE board_tasks SET status = CASE WHEN status = 'in_progress' THEN 'todo' ELSE status END,
                       lease_thread = NULL, lease_machine = NULL, lease_title = NULL, lease_until = NULL, updated = ?3
                     WHERE project = ?1 AND seq = ?2",
                    params![p.as_str(), int(seq), now],
                )?;
                Ok(())
            })),
            effects,
            answer: Ok(Outcome::default()),
        };
        let request = RequestId(format!("board/expire/{project}/{seq}/{}", lease.until));
        commit(core, &request, &Who::User, &project, decided, now)
            .map_err(|e| crate::Error::Io(std::io::Error::other(e.message)))?;
    }
    Ok(core.conn().query_row(
        "SELECT min(lease_until) FROM board_tasks WHERE lease_until IS NOT NULL",
        [],
        |r| r.get(0),
    )?)
}

// Waiting on a person

/// What on `project`'s Board waits on the user, for its hub's snapshot: review rounds past their
/// cap and questions no agent was asked, oldest first. The decision queue (H4) can carry these.
pub fn waiting(conn: &rusqlite::Connection, project: &ProjectId) -> crate::Result<wire::Summary> {
    let mut items: Vec<(Millis, wire::Waiting)> = Vec::new();
    let mut statement = conn.prepare_cached(
        "SELECT seq, title, updated FROM board_tasks WHERE project = ?1 AND review_waiting = 1
          ORDER BY updated, seq LIMIT ?2",
    )?;
    let grants = statement.query_map(params![project.as_str(), wire::SUMMARY_ITEMS as i64], |r| {
        Ok((
            r.get::<_, Millis>(2)?,
            wire::Waiting::Grant {
                seq: seq_of(r.get(0)?),
                title: r.get(1)?,
            },
        ))
    })?;
    for grant in grants {
        items.push(grant?);
    }
    let mut statement = conn.prepare_cached(
        "SELECT id, kind, author, body, at FROM board_posts WHERE project = ?1 AND waiting = 1
          ORDER BY id LIMIT ?2",
    )?;
    let posts = statement.query_map(params![project.as_str(), wire::SUMMARY_ITEMS as i64], |r| {
        Ok((
            r.get::<_, Millis>(4)?,
            wire::Waiting::Post {
                post: seq_of(r.get(0)?),
                kind: PostKind::parse(&r.get::<_, String>(1)?).unwrap_or(PostKind::Question),
                author: r.get(2)?,
                body: short(&r.get::<_, String>(3)?),
            },
        ))
    })?;
    for post in posts {
        items.push(post?);
    }
    items.sort_by_key(|(at, _)| *at);
    items.truncate(wire::SUMMARY_ITEMS);
    let waiting: i64 = conn.query_row(
        "SELECT (SELECT count(*) FROM board_posts WHERE project = ?1 AND waiting = 1)
              + (SELECT count(*) FROM board_tasks WHERE project = ?1 AND review_waiting = 1)",
        [project.as_str()],
        |r| r.get(0),
    )?;
    Ok(wire::Summary {
        waiting: u32::try_from(waiting).unwrap_or_default(),
        items: items.into_iter().map(|(_, item)| item).collect(),
    })
}

// Context

/// The Board's lines in a thread's context block: what waits, and what the thread holds.
pub fn summary(core: &Core, project: &ProjectId, thread: &ThreadId) -> crate::Result<String> {
    let conn = core.conn();
    let counts = view::counts(conn, project)?;
    let total: u32 = counts.iter().map(|(_, n)| n).sum();
    if total == 0 {
        return Ok("Board: no tasks yet; add them with project_board (create_task).\n".into());
    }
    let count = |s: TaskStatus| counts.iter().find(|(k, _)| *k == s).map_or(0, |(_, n)| *n);
    let mut text = format!(
        "Board: {} to do, {} in progress, {} in review, {} done.",
        count(TaskStatus::Todo),
        count(TaskStatus::InProgress),
        count(TaskStatus::InReview),
        count(TaskStatus::Done)
    );
    let mut statement = conn.prepare_cached(
        "SELECT seq, title, lease_until FROM board_tasks WHERE project = ?1 AND lease_thread = ?2 ORDER BY seq LIMIT 5",
    )?;
    let held: Vec<(i64, String, i64)> = statement
        .query_map(params![project.as_str(), thread.as_str()], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for (seq, title, until) in held {
        let left = (until - core.now()).max(0) / 60_000;
        text.push_str(&format!(
            " You hold #{seq} \"{title}\" ({left} min left on its lease)."
        ));
    }
    text.push_str(" Read it with project_board (list_tasks).\n");
    Ok(text)
}

// Clients

/// Answers a person's `board.*` command.
pub async fn command(
    commander: &Arc<Commander>,
    id: RequestId,
    command: wire::Command,
) -> Result<Reply, RpcError> {
    let project = command.project().clone();
    let op = match command {
        wire::Command::TaskCreate {
            title,
            body,
            priority,
            labels,
            depends_on,
            artifacts,
            ..
        } => Op::Create {
            title,
            body,
            priority,
            labels,
            depends_on,
            artifacts,
        },
        wire::Command::TaskSetStatus { seq, status, .. } => Op::SetStatus { seq, status },
        wire::Command::ReviewGrant { seq, ask, .. } => Op::Grant { seq, ask },
        wire::Command::ReviewChanges {
            seq,
            expected_round,
            expected_ask,
            expected_updated,
            body,
            ..
        } => Op::ReviewChanges {
            seq,
            expected_round,
            expected_ask,
            expected_updated,
            body,
        },
        wire::Command::Post {
            channel,
            kind,
            body,
            task,
            answers,
            ..
        } => Op::Post {
            channel,
            kind,
            body,
            task,
            mentions: Vec::new(),
            answers,
        },
    };
    let request = RequestId(format!("user/{id}"));
    commander
        .with(move |inner| apply(&mut inner.core, &request, &Who::User, &project, op))
        .await?;
    Ok(Reply::Accepted)
}

// The driver

/// A notice waiting to go: its id, thread and text.
pub fn pending_notices(conn: &rusqlite::Connection) -> crate::Result<Vec<(i64, ThreadId, String)>> {
    let mut statement = conn
        .prepare("SELECT id, thread, text FROM board_notices WHERE state = 'pending' ORDER BY id LIMIT 50")?;
    let rows = statement.query_map([], |r| Ok((r.get(0)?, ThreadId(r.get(1)?), r.get(2)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Records how notice `id` went: `sent`, or `failed` for good.
pub fn notice_done(core: &Core, id: i64, state: &str) -> crate::Result<()> {
    core.conn().execute(
        "UPDATE board_notices SET state = ?2 WHERE id = ?1",
        params![id, state],
    )?;
    Ok(())
}

/// Runs for as long as the commander lives: frees expired leases on the commander's clock, and
/// delivers notices to the threads posts mentioned, under ids made from each notice, so a restart
/// sends one again and the satellite's receipts make it land once.
pub async fn run(commander: Weak<Commander>) {
    let mut changes = match commander.upgrade() {
        Some(commander) => commander.read(|core| core.board_signal().subscribe()).await,
        None => return,
    };
    let mut later: std::collections::HashMap<i64, std::time::Instant> = Default::default();
    loop {
        let Some(strong) = commander.upgrade() else { return };
        let planned = strong
            .with(|inner| {
                let now = inner.core.now();
                let next = expire(&mut inner.core, now)?;
                Ok::<_, crate::Error>((next, now, pending_notices(inner.core.conn())?))
            })
            .await;
        let mut sleep = IDLE;
        match planned {
            Ok((next, now, notices)) => {
                if let Some(next) = next {
                    sleep = sleep.min(Duration::from_millis(
                        u64::try_from((next - now).max(1)).unwrap_or(1),
                    ));
                }
                for (id, thread, text) in notices {
                    if later.get(&id).is_some_and(|at| *at > std::time::Instant::now()) {
                        sleep = sleep.min(BACKOFF);
                        continue;
                    }
                    let send = Command::MessageSend {
                        thread,
                        text,
                        attachments: Vec::new(),
                        delivery: ftll_protocol::composer::Delivery::Queue,
                    };
                    let delivery = Delivery::WhenOnline {
                        ttl: crate::tools::thread::AGENT_TTL,
                    };
                    let outcome =
                        router::command(&strong, RequestId(format!("board/notice/{id}")), send, delivery)
                            .await;
                    let state = match &outcome {
                        Ok(_) => Some("sent"),
                        Err(e)
                            if matches!(
                                e.code,
                                ErrorCode::NotFound | ErrorCode::BadRequest | ErrorCode::Forbidden
                            ) =>
                        {
                            Some("failed")
                        }
                        Err(_) => None,
                    };
                    match state {
                        Some(state) => {
                            later.remove(&id);
                            let _ = strong
                                .with(move |inner| notice_done(&inner.core, id, state))
                                .await;
                        }
                        None => {
                            later.insert(id, std::time::Instant::now() + BACKOFF);
                            sleep = sleep.min(BACKOFF);
                        }
                    }
                }
            }
            Err(error) => {
                tracing::error!(%error, "the Board's driver could not plan");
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

// Seams for tests and the simulation.

/// Makes the commander's clock say `at` (`None`: the system's again) and wakes the Board's
/// driver: how a test moves leases' time.
#[doc(hidden)]
pub async fn set_clock(commander: &Commander, at: Option<Millis>) {
    commander
        .with(move |inner| {
            inner.core.set_clock(at);
            inner.core.board_signal().bump();
        })
        .await;
}

/// Every task's status, lease and review, and its open blockers, for checks.
#[doc(hidden)]
pub fn audit(core: &Core, project: &ProjectId) -> crate::Result<Vec<(Row, u32)>> {
    let conn = core.conn();
    let mut statement = conn.prepare(&format!("{ROW} WHERE project = ?1 ORDER BY seq"))?;
    let rows: Vec<Row> = statement
        .query_map([project.as_str()], row)?
        .collect::<rusqlite::Result<_>>()?;
    rows.into_iter()
        .map(|r| {
            let open = open_blockers(conn, project, r.seq, None)?;
            Ok((r, open))
        })
        .collect()
}
