//! The project hub, on the commander (`docs/COMMANDER.md` §3.3). The user calls it a swarm.
//!
//! Turning a project's hub on makes its **PM** (project manager): an OpenCode thread on a
//! satellite, under the planner profile (`ftll-captain`), whose durable state lives here.
//!
//! - [`inbox`]: the feeders, folds over the mirrors run as each batch is mirrored, so a thread the
//!   PM launched finishing on any satellite becomes an inbox event exactly once (a cursor per
//!   mirror, `hub_feeds`, survives restarts and crashes between the mirror's commit and the feed).
//! - [`wake`]: the wake loop. Events gather for `coalesce_ms`, then one message wakes the PM once
//!   it is idle. A wake is claimed in SQLite with its text before anything is sent, and sent under
//!   an id derived from it, so a commander restart mid-wake sends it again and the satellite's
//!   receipts make it land once.
//! - [`breaker`]: the circuit breaker, checked before each wake.
//! - [`rotation`]: a fresh PM session after 40 turns or a day, or on the fallback model after
//!   repeated failures.
//! - [`context`]: the block each thread of a hub project gets on its session, asked for by its
//!   satellite before every turn (`hub.context`).
//! - [`memory`]: the swarm's memory files, their revisions, requests and habits (H2).
//! - [`dream`]: dreams, the runs that consolidate that memory while the user is away (H8).
//! - H11: [`federation`] (`list_hubs`, `message_project`), [`bootstrap`] (`bootstrap_project`),
//!   [`grooming`] (`groom_board`) and [`usage`] (spending by role, the overview's numbers).
//!
//! The loop runs on the commander only ([`run`]): [`wake::plan`] decides under the core's lock
//! what to do now, and the driver does it through the router, recording each outcome. Every
//! decision and record is a plain function of the core and a clock, which the simulation drives.
//! Clients follow every hub with `subscribe_hub` ([`subscribe`]) and change them with `hub.*`
//! commands ([`command`]).

// Board
pub mod board;
pub mod breaker;
pub mod context;
// Dreaming (H8)
pub mod dream;
pub mod inbox;
// Memory (H2)
pub mod memory;
// Artifacts (H5)
pub mod artifact;
// Outbox and the decision queue
pub mod outbox;
pub mod rotation;
pub mod wake;
// Hub finish (H11)
pub mod bootstrap;
pub mod federation;
pub mod grooming;
pub mod usage;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use ftll_link::{IncomingRequest, Link, Payload};
use ftll_protocol::hub::{self, Alert, Hub, HubState, Hubs, InboxEvent, Settings, Wake, WakeState, Worker};
use ftll_protocol::placement::{self, Delivery, Place};
use ftll_protocol::{
    Command, ErrorCode, MachineId, Millis, Notification, ProjectId, Reply, RequestId, RpcError, StreamItem,
    Thread, ThreadId, ThreadStatus,
};
use ftll_store::Subject;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;
use tokio::task::AbortHandle;

use crate::core::Core;
use crate::server::Commander;
use crate::server::router;

pub use wake::{Action, Plan};

/// The hub's tables, migrated after the commander's own. A step on main never changes.
pub const HUB: Subject = Subject {
    name: "hub",
    steps: &[
        // 1: each project's hub and its PM; every PM thread it had; its inbox, each event fed
        // from a mirror named by its origin so a refeed adds nothing; its wakes, claimed with
        // their text before they are sent; and how far each mirror has been fed.
        "
    CREATE TABLE hubs (
        project TEXT PRIMARY KEY,
        enabled INTEGER NOT NULL DEFAULT 1,
        settings TEXT NOT NULL DEFAULT '{}',
        pm TEXT,
        machine TEXT,
        model TEXT,
        session_started INTEGER NOT NULL DEFAULT 0,
        sessions INTEGER NOT NULL DEFAULT 0,
        placing TEXT,
        failures INTEGER NOT NULL DEFAULT 0,
        pm_failures INTEGER NOT NULL DEFAULT 0,
        alert TEXT,
        updated INTEGER NOT NULL
    );
    CREATE TABLE hub_sessions (
        thread TEXT PRIMARY KEY,
        project TEXT NOT NULL,
        machine TEXT NOT NULL,
        model TEXT,
        reason TEXT NOT NULL,
        at INTEGER NOT NULL
    );
    CREATE INDEX hub_sessions_by_project ON hub_sessions (project, at);
    CREATE TABLE hub_inbox (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        project TEXT NOT NULL,
        kind TEXT NOT NULL,
        thread TEXT,
        machine TEXT,
        summary TEXT NOT NULL,
        detail TEXT NOT NULL DEFAULT '',
        origin TEXT UNIQUE,
        at INTEGER NOT NULL,
        wake INTEGER
    );
    CREATE INDEX hub_inbox_pending ON hub_inbox (project, wake, id);
    CREATE TABLE hub_wakes (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        project TEXT NOT NULL,
        pm TEXT,
        at INTEGER NOT NULL,
        sources TEXT NOT NULL,
        events INTEGER NOT NULL,
        churn INTEGER NOT NULL,
        text TEXT NOT NULL,
        rotation INTEGER NOT NULL DEFAULT 0,
        attempt INTEGER NOT NULL DEFAULT 0,
        state TEXT NOT NULL,
        run TEXT
    );
    CREATE INDEX hub_wakes_by_project ON hub_wakes (project, id);
    CREATE INDEX hub_wakes_open ON hub_wakes (state, project);
    CREATE TABLE hub_feeds (log TEXT PRIMARY KEY, fed INTEGER NOT NULL);
    ",
        // 2 (H11): each hub's place in the sidebar; messages between projects' orchestrators,
        // once per sender, target and key, with their hop; bootstraps, claimed under their key
        // before any seed, with the result once finished; what each run of a swarm's threads
        // spent, by role; and the inbox by time, for the overview's day.
        "
    ALTER TABLE hubs ADD COLUMN rank INTEGER;
    CREATE TABLE hub_messages (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        sender TEXT NOT NULL,
        target TEXT NOT NULL,
        key TEXT NOT NULL,
        hop INTEGER NOT NULL,
        inbox INTEGER NOT NULL,
        at INTEGER NOT NULL,
        UNIQUE (sender, target, key)
    );
    CREATE INDEX hub_messages_by_inbox ON hub_messages (inbox);
    CREATE TABLE hub_bootstraps (
        project TEXT PRIMARY KEY,
        key TEXT NOT NULL,
        caller TEXT NOT NULL,
        result TEXT,
        at INTEGER NOT NULL
    );
    CREATE TABLE hub_usage (
        run TEXT PRIMARY KEY,
        project TEXT NOT NULL,
        role TEXT NOT NULL,
        input INTEGER NOT NULL,
        output INTEGER NOT NULL,
        cost REAL NOT NULL,
        at INTEGER NOT NULL
    );
    CREATE INDEX hub_usage_by_project ON hub_usage (project, role);
    CREATE INDEX hub_inbox_by_time ON hub_inbox (project, at);
    ",
        // 3 (Q2): every client's hub snapshot reads each hub's overview, so its numbers are found
        // without reading history: usage totals by project and role, kept by a trigger as runs are
        // recorded (a run is recorded once and never removed); wakes by time, for the day's; the
        // inbox by time with its kind, so the day's finished and failed are counted from the index;
        // and the inbox by id with its kind and time, for the events since a dream's cursor.
        "
    CREATE TABLE hub_usage_totals (
        project TEXT NOT NULL,
        role TEXT NOT NULL,
        runs INTEGER NOT NULL,
        input INTEGER NOT NULL,
        output INTEGER NOT NULL,
        cost REAL NOT NULL,
        PRIMARY KEY (project, role)
    );
    INSERT INTO hub_usage_totals (project, role, runs, input, output, cost)
        SELECT project, role, count(*), sum(input), sum(output), sum(cost) FROM hub_usage GROUP BY project, role;
    CREATE TRIGGER hub_usage_totals_add AFTER INSERT ON hub_usage BEGIN
        INSERT INTO hub_usage_totals (project, role, runs, input, output, cost)
            VALUES (NEW.project, NEW.role, 1, NEW.input, NEW.output, NEW.cost)
        ON CONFLICT (project, role) DO UPDATE SET
            runs = runs + 1, input = input + NEW.input, output = output + NEW.output, cost = cost + NEW.cost;
    END;
    CREATE INDEX hub_wakes_by_time ON hub_wakes (project, at);
    DROP INDEX hub_inbox_by_time;
    CREATE INDEX hub_inbox_by_time ON hub_inbox (project, at, kind);
    CREATE INDEX hub_inbox_by_project ON hub_inbox (project, id, kind, at);
    ",
        // 4: pause dispatch without losing the inbox, settings or cleanup approval.
        "ALTER TABLE hubs ADD COLUMN paused INTEGER NOT NULL DEFAULT 0;
         ALTER TABLE hubs ADD COLUMN pause_revision INTEGER NOT NULL DEFAULT 0;
         CREATE TABLE hub_pause_receipts(request TEXT PRIMARY KEY, at INTEGER NOT NULL);
         CREATE INDEX hub_pause_receipts_by_age ON hub_pause_receipts(at);",
    ],
    legacy: &[],
};

/// The most pending events, wakes and workers a hub's snapshot carries.
const SHOWN_PENDING: usize = 50;
const SHOWN_WAKES: usize = 20;
const SHOWN_WORKERS: usize = 50;
/// How long the driver leaves an action that failed before trying it again.
const BACKOFF: Duration = Duration::from_secs(5);
/// How long the driver sleeps with nothing due, as a heartbeat.
const IDLE: Duration = Duration::from_secs(30);
/// How often a subscriber's hubs are read again with no signal, for what moves silently.
const RECHECK: Duration = Duration::from_secs(5);

/// Bumped whenever a hub may look different: a command, a recorded outcome, or a mirrored event
/// about a hub's thread. The driver and subscribers wait on it.
#[derive(Clone)]
pub struct Signal(Arc<watch::Sender<u64>>);

impl Default for Signal {
    fn default() -> Self {
        Self(Arc::new(watch::channel(0).0))
    }
}

impl Signal {
    pub fn bump(&self) {
        self.0.send_modify(|n| *n = n.wrapping_add(1));
    }

    /// How many times it has been bumped.
    pub fn value(&self) -> u64 {
        *self.0.borrow()
    }

    pub fn subscribe(&self) -> watch::Receiver<u64> {
        self.0.subscribe()
    }
}

/// The hubs as the last snapshot read them, shared by every client watching hubs (Q2): each reads
/// them again after every change and every `RECHECK`, under the commander's lock, so one read per
/// change serves them all instead of one each. A snapshot is kept for the signal's value it was
/// read at, and for at most `RECHECK`, so what moves silently (an alert running out, the day's
/// counts) is read again as often as before.
#[derive(Default)]
pub struct Shared {
    last: tokio::sync::Mutex<Option<(u64, std::time::Instant, Arc<Hubs>)>>,
    reads: std::sync::atomic::AtomicU64,
}

impl Shared {
    /// How many snapshots it has read.
    pub fn reads(&self) -> u64 {
        self.reads.load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// A PM thread on its way: where, under which request id, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placing {
    pub request: RequestId,
    pub machine: MachineId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub reason: String,
}

/// One row of `hubs`.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub project: ProjectId,
    pub enabled: bool,
    pub paused: bool,
    pub pause_revision: u64,
    pub settings: Settings,
    pub pm: Option<ThreadId>,
    pub machine: Option<MachineId>,
    pub model: Option<String>,
    pub session_started: Millis,
    pub sessions: u32,
    pub placing: Option<Placing>,
    pub failures: u32,
    pub pm_failures: u32,
    pub alert: Option<Alert>,
    // Hub finish (H11)
    pub rank: Option<u32>,
}

fn json_col<T: serde::de::DeserializeOwned>(text: Option<String>) -> Option<T> {
    text.and_then(|text| serde_json::from_str(&text).ok())
}

fn count(value: i64) -> u32 {
    u32::try_from(value).unwrap_or_default()
}

const ROW: &str = "SELECT project, enabled, settings, pm, machine, model, session_started, sessions, placing, \
                   failures, pm_failures, alert, rank, paused, pause_revision FROM hubs";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    Ok(Row {
        project: ProjectId(r.get(0)?),
        enabled: r.get::<_, i64>(1)? != 0,
        paused: r.get(13)?,
        pause_revision: r.get(14)?,
        settings: json_col(Some(r.get(2)?)).unwrap_or_default(),
        pm: r.get::<_, Option<String>>(3)?.map(ThreadId),
        machine: r.get::<_, Option<String>>(4)?.map(MachineId),
        model: r.get(5)?,
        session_started: r.get(6)?,
        sessions: count(r.get(7)?),
        placing: json_col(r.get(8)?),
        failures: count(r.get(9)?),
        pm_failures: count(r.get(10)?),
        alert: json_col(r.get(11)?),
        rank: r.get::<_, Option<i64>>(12)?.and_then(|n| u32::try_from(n).ok()),
    })
}

/// Every hub, on or off, by project.
pub fn rows(conn: &rusqlite::Connection) -> crate::Result<Vec<Row>> {
    let mut statement = conn.prepare(&format!("{ROW} ORDER BY project"))?;
    let rows = statement.query_map([], row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// `project`'s hub, if it ever had one.
pub fn load(conn: &rusqlite::Connection, project: &ProjectId) -> crate::Result<Option<Row>> {
    Ok(conn
        .query_row(&format!("{ROW} WHERE project = ?1"), [project.as_str()], row)
        .optional()?)
}

/// Every PM thread `project`'s hub has had, oldest first.
pub fn sessions(conn: &rusqlite::Connection, project: &ProjectId) -> crate::Result<Vec<ThreadId>> {
    let mut statement =
        conn.prepare("SELECT thread FROM hub_sessions WHERE project = ?1 ORDER BY at, thread")?;
    let rows = statement.query_map([project.as_str()], |r| Ok(ThreadId(r.get(0)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The project whose hub `thread` is (or was) the PM of.
pub fn pm_project(conn: &rusqlite::Connection, thread: &ThreadId) -> crate::Result<Option<ProjectId>> {
    Ok(conn
        .query_row(
            "SELECT project FROM hub_sessions WHERE thread = ?1",
            [thread.as_str()],
            |r| Ok(ProjectId(r.get(0)?)),
        )
        .optional()?)
}

/// The project whose hub's PM launched `thread`, when that hub is on.
pub fn worker_project(conn: &rusqlite::Connection, thread: &ThreadId) -> crate::Result<Option<ProjectId>> {
    Ok(conn
        .query_row(
            "SELECT s.project FROM tool_children c
               JOIN hub_sessions s ON s.thread = c.parent
               JOIN hubs h ON h.project = s.project AND h.enabled = 1
              WHERE c.thread = ?1",
            [thread.as_str()],
            |r| Ok(ProjectId(r.get(0)?)),
        )
        .optional()?)
}

/// `thread` as its mirror has it now, with its machine.
pub fn mirrored(core: &Core, thread: &ThreadId) -> Option<Thread> {
    let log = core.thread_log(thread)?;
    let mut found = core.mirror_store(log)?.thread(thread).ok()??;
    core.decorate_thread(log, &mut found);
    Some(found)
}

/// Runs `thread` has had, in its mirror.
pub fn turns(core: &Core, thread: &ThreadId) -> crate::Result<u32> {
    let Some(store) = core.thread_store(thread)? else {
        return Ok(0);
    };
    let n: i64 = store.conn().query_row(
        "SELECT count(*) FROM runs WHERE thread = ?1",
        [thread.as_str()],
        |r| r.get(0),
    )?;
    Ok(count(n))
}

/// Whether `thread`'s agent is working, or waiting on the user mid-turn.
pub fn busy(core: &Core, thread: &ThreadId) -> crate::Result<bool> {
    let Some(store) = core.thread_store(thread)? else {
        return Ok(false);
    };
    let running: Option<i64> = store
        .conn()
        .query_row(
            "SELECT 1 FROM runs WHERE thread = ?1 AND status = 'running' LIMIT 1",
            [thread.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    let status = store.thread(thread)?.map(|t| t.status);
    Ok(running.is_some()
        || matches!(
            status,
            Some(ThreadStatus::Running | ThreadStatus::NeedsApproval | ThreadStatus::NeedsInput)
        ))
}

/// The status of `run` in `thread`'s mirror: `None` while it runs or isn't mirrored yet.
pub fn run_outcome(core: &Core, thread: &ThreadId, run: &str) -> crate::Result<Option<String>> {
    let Some(store) = core.thread_store(thread)? else {
        return Ok(None);
    };
    let status: Option<String> = store
        .conn()
        .query_row("SELECT status FROM runs WHERE id = ?1", [run], |r| r.get(0))
        .optional()?;
    Ok(status.filter(|status| status != "running"))
}

/// The threads `project`'s PMs launched, newest first, as their mirrors have them.
pub fn workers(core: &Core, project: &ProjectId, limit: usize) -> crate::Result<Vec<Worker>> {
    let ids: Vec<String> = {
        let mut statement = core.conn().prepare(
            "SELECT c.thread FROM tool_children c JOIN hub_sessions s ON s.thread = c.parent
              WHERE s.project = ?1 ORDER BY c.at DESC, c.thread LIMIT ?2",
        )?;
        let rows = statement.query_map(params![project.as_str(), limit as i64], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    Ok(ids
        .into_iter()
        .filter_map(|id| mirrored(core, &ThreadId(id)))
        .map(|thread| Worker {
            thread: thread.id,
            title: thread.title,
            machine: thread.machine,
            status: thread.status,
        })
        .collect())
}

/// How a thread's status reads in text an agent gets.
pub fn status_word(status: ThreadStatus) -> &'static str {
    match status {
        ThreadStatus::Idle => "idle",
        ThreadStatus::Running => "running",
        ThreadStatus::NeedsApproval => "waiting for the user's approval",
        ThreadStatus::NeedsInput => "waiting for the user's answer",
        ThreadStatus::Failed => "failed",
        ThreadStatus::Interrupted => "interrupted",
    }
}

fn wake_state(text: &str) -> WakeState {
    match text {
        "sending" => WakeState::Sending,
        "sent" => WakeState::Sent,
        "failed" => WakeState::Failed,
        _ => WakeState::Done,
    }
}

fn inbox_kind(text: &str) -> hub::InboxKind {
    // Board: every kind by its name.
    hub::InboxKind::parse(text).unwrap_or(hub::InboxKind::ThreadCompleted)
}

/// `project`'s events waiting to wake its PM, oldest first.
pub fn pending(
    conn: &rusqlite::Connection,
    project: &ProjectId,
    limit: usize,
) -> crate::Result<Vec<InboxEvent>> {
    let mut statement = conn.prepare(
        "SELECT id, kind, thread, machine, summary, at FROM hub_inbox
          WHERE project = ?1 AND wake IS NULL ORDER BY id LIMIT ?2",
    )?;
    let rows = statement.query_map(params![project.as_str(), limit as i64], |r| {
        Ok(InboxEvent {
            id: u64::try_from(r.get::<_, i64>(0)?).unwrap_or_default(),
            kind: inbox_kind(&r.get::<_, String>(1)?),
            thread: r.get::<_, Option<String>>(2)?.map(ThreadId),
            machine: r.get::<_, Option<String>>(3)?.map(MachineId),
            summary: r.get(4)?,
            at: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// `project`'s latest wakes, newest first.
pub fn wakes(conn: &rusqlite::Connection, project: &ProjectId, limit: usize) -> crate::Result<Vec<Wake>> {
    let mut statement = conn.prepare(
        "SELECT id, at, pm, events, sources, state, rotation FROM hub_wakes
          WHERE project = ?1 ORDER BY id DESC LIMIT ?2",
    )?;
    let rows = statement.query_map(params![project.as_str(), limit as i64], |r| {
        Ok(Wake {
            id: u64::try_from(r.get::<_, i64>(0)?).unwrap_or_default(),
            at: r.get(1)?,
            thread: ThreadId(r.get::<_, Option<String>>(2)?.unwrap_or_default()),
            events: count(r.get(3)?),
            sources: serde_json::from_str(&r.get::<_, String>(4)?).unwrap_or_default(),
            state: wake_state(&r.get::<_, String>(5)?),
            rotation: r.get::<_, i64>(6)? != 0,
            summaries: Vec::new(),
        })
    })?;
    let mut wakes: Vec<Wake> = rows.collect::<rusqlite::Result<_>>()?;
    // A wake takes only its own project's events (`pending`), so naming the project lets the
    // inbox's (project, wake, id) index find them: by `wake` alone, every shown wake of every swarm
    // read the whole inbox (Q2: 2.2 s a snapshot over 20 swarms of 10,000 events each).
    let mut statement = conn.prepare_cached(
        "SELECT summary FROM hub_inbox WHERE project = ?1 AND wake = ?2 ORDER BY id LIMIT 5",
    )?;
    for wake in &mut wakes {
        let rows = statement.query_map(params![project.as_str(), wake.id as i64], |r| r.get(0))?;
        wake.summaries = rows.collect::<rusqlite::Result<_>>()?;
    }
    Ok(wakes)
}

/// One hub as clients see it.
pub fn snapshot_one(core: &Core, row: &Row, now: Millis) -> crate::Result<Hub> {
    let conn = core.conn();
    let workers = workers(core, &row.project, SHOWN_WORKERS)?;
    let wakes = wakes(conn, &row.project, SHOWN_WAKES)?;
    let pm_busy = match &row.pm {
        Some(pm) => busy(core, pm)?,
        None => false,
    };
    let alert = row
        .alert
        .clone()
        .filter(|alert| alert.until.is_none_or(|until| until > now) || !alert.kind.stops());
    let stopped = alert.as_ref().is_some_and(|alert| alert.kind.stops());
    let working = pm_busy
        || workers.iter().any(|w| w.status.is_running())
        || wakes
            .iter()
            .any(|w| matches!(w.state, WakeState::Sending | WakeState::Sent));
    let state = if !row.enabled {
        HubState::Off
    } else if stopped {
        HubState::Waiting
    } else if row.pm.is_none() || row.placing.is_some() && row.sessions == 0 {
        HubState::Starting
    } else if working {
        HubState::Working
    } else {
        HubState::Idle
    };
    Ok(Hub {
        project: row.project.clone(),
        enabled: row.enabled,
        paused: row.paused,
        pause_revision: row.pause_revision,
        state,
        settings: row.settings.clone(),
        pm: row.pm.clone(),
        machine: row.machine.clone(),
        model: row.model.clone(),
        turns: match &row.pm {
            Some(pm) => turns(core, pm)?,
            None => 0,
        },
        session_started_at: row.session_started,
        sessions: sessions(conn, &row.project)?,
        pending: pending(conn, &row.project, SHOWN_PENDING)?,
        wakes,
        workers,
        alert,
        // Memory (H2)
        memory: memory::summary(conn, &row.project)?,
        // Board
        board: board::waiting(conn, &row.project)?,
        // Artifacts (H5)
        artifacts: artifact::summary(conn, &row.project)?,
        // Dreaming (H8)
        dream: dream::summary(conn, &row.project)?,
        // Hub finish (H11)
        rank: row.rank,
        metrics: usage::metrics(conn, &row.project, now)?,
    })
}

/// Every hub as clients see it now.
pub fn snapshot(core: &Core, now: Millis) -> crate::Result<Hubs> {
    let hubs = rows(core.conn())?
        .iter()
        .map(|row| snapshot_one(core, row, now))
        .collect::<crate::Result<_>>()?;
    // Named swarms (H7): captains ride the same stream.
    let captains = crate::captain::snapshot(core, now)?;
    // Batches (H10): ride the same stream.
    let batches = crate::swarm::snapshot(core, now)?;
    Ok(Hubs {
        // Autopilot (AP1)
        autopilot: crate::autopilot::snapshot(core)?,
        chief: crate::chief::presence(core)?,
        hubs,
        captains,
        batches,
    })
}

// Commands

fn internal(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

/// A command's rows, written in the transaction that appends its events.
type Write = Box<dyn FnOnce(&rusqlite::Transaction<'_>) -> crate::Result<()>>;

/// Applies one `hub.*` command under the core's lock. `request` makes a repeated wake land once.
pub fn apply(
    core: &mut Core,
    request: &RequestId,
    command: hub::Command,
    now: Millis,
) -> Result<(), RpcError> {
    apply_inner(core, request, command, now, false)
}

/// The first cleanup batch establishes the project swarm. Until a person wakes or configures
/// it, the batch handles its own work without starting an extra orchestrator turn.
pub(crate) fn enable_cleanup(
    core: &mut Core,
    project: &ProjectId,
    goal: &str,
    now: Millis,
) -> Result<(), RpcError> {
    apply_inner(
        core,
        &RequestId(format!("cleanup/{project}")),
        hub::Command::Enable {
            project: project.clone(),
            goal: Some(goal.to_owned()),
            machine: None,
        },
        now,
        true,
    )
}

fn remember_pause(tx: &rusqlite::Connection, request: &RequestId, now: Millis) -> crate::Result<()> {
    tx.execute(
        "INSERT INTO hub_pause_receipts VALUES (?1, ?2)",
        params![request.as_str(), now],
    )?;
    tx.execute(
        "DELETE FROM hub_pause_receipts WHERE at < ?1",
        [now - 7 * 86_400_000],
    )?;
    Ok(())
}

fn apply_inner(
    core: &mut Core,
    request: &RequestId,
    command: hub::Command,
    now: Millis,
    cleanup: bool,
) -> Result<(), RpcError> {
    // Hub finish (H11): one order over several hubs.
    let project = match command.project() {
        Some(project) => project.clone(),
        None => {
            let hub::Command::Reorder { projects } = command else {
                return Ok(());
            };
            return reorder(core, projects, now);
        }
    };
    if core.project(&project).map_err(internal)?.is_none() {
        return Err(RpcError::new(
            ErrorCode::NotFound,
            format!("no such project {project}"),
        ));
    }
    let held = load(core.conn(), &project).map_err(internal)?;
    let activate = !cleanup
        && matches!(
            command,
            hub::Command::Enable { .. } | hub::Command::Wake { .. } | hub::Command::Configure { .. }
        )
        && crate::feedback::cleanup::quiet(core.conn(), &project).map_err(internal)?;
    let refused = |message: &str| RpcError::new(ErrorCode::BadRequest, message.to_owned());
    let mut events = Vec::new();
    let write: Write = match command {
        hub::Command::Enable { goal, machine, .. } => {
            let change = Settings {
                goal: goal.map(|g| g.trim().to_owned()).filter(|g| !g.is_empty()),
                machine,
                ..Settings::default()
            };
            change.check().map_err(|e| refused(&e))?;
            let before = held.as_ref().map(|row| row.settings.clone()).unwrap_or_default();
            let settings = before.merged(&change);
            if held.as_ref().is_none_or(|row| !row.enabled) {
                events.push(hub::Event::Enabled {
                    project: project.clone(),
                });
            }
            if settings != before {
                events.push(hub::Event::Configured {
                    project: project.clone(),
                    settings: settings.clone(),
                });
            }
            if events.is_empty() && !activate {
                return Ok(());
            }
            let json = serde_json::to_string(&settings).map_err(internal)?;
            let project = project.clone();
            // The first hub on: the feeders start at every mirror's end.
            let none_on = rows(core.conn())
                .map_err(internal)?
                .iter()
                .all(|row| !row.enabled);
            let ends: Vec<(ftll_protocol::LogId, ftll_protocol::Seq)> = if none_on {
                core.mirrors
                    .iter()
                    .map(|(log, mirror)| (log.clone(), mirror.last))
                    .collect()
            } else {
                Vec::new()
            };
            Box::new(move |tx| {
                tx.execute(
                    "INSERT INTO hubs (project, enabled, settings, updated) VALUES (?1, 1, ?2, ?3)
                     ON CONFLICT (project) DO UPDATE SET enabled = 1, settings = excluded.settings,
                       updated = excluded.updated",
                    params![project.as_str(), json, now],
                )?;
                inbox::start_cursors(tx, &ends)?;
                Ok(())
            })
        }
        hub::Command::Pause {
            paused,
            expected_revision,
            ..
        } => {
            if core
                .conn()
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM hub_pause_receipts WHERE request = ?1)",
                    [request.as_str()],
                    |r| r.get::<_, bool>(0),
                )
                .map_err(internal)?
            {
                return Ok(());
            }
            let Some(row) = held.filter(|row| row.enabled) else {
                return Err(refused("Start this project's swarm first."));
            };
            let request = request.clone();
            if row.paused == paused {
                return core
                    .write(Vec::new(), |tx| remember_pause(tx, &request, now))
                    .map(|_| ())
                    .map_err(internal);
            }
            if row.pause_revision != expected_revision {
                return Err(RpcError::new(
                    ErrorCode::Conflict,
                    "This swarm changed. Check its status and try again.",
                ));
            }
            let revision = row.pause_revision + 1;
            events.push(hub::Event::PauseChanged {
                project: project.clone(),
                paused,
                revision,
            });
            let project = project.clone();
            Box::new(move |tx| {
                tx.execute(
                    "UPDATE hubs SET paused = ?2, pause_revision = ?3, updated = ?4 WHERE project = ?1",
                    params![project.as_str(), paused, revision, now],
                )?;
                remember_pause(tx, &request, now)
            })
        }
        hub::Command::Disable { .. } => {
            let Some(row) = held else {
                return Err(RpcError::new(
                    ErrorCode::NotFound,
                    "this project's swarm was never started",
                ));
            };
            if !row.enabled {
                return Ok(());
            }
            events.push(hub::Event::Disabled {
                project: project.clone(),
            });
            let project = project.clone();
            Box::new(move |tx| {
                tx.execute(
                    "DELETE FROM cleanup_activation WHERE repo IN (SELECT repo FROM issues WHERE owner = ?1)",
                    [project.as_str()],
                )?;
                tx.execute(
                    "UPDATE hubs SET enabled = 0, paused = 0, pause_revision = pause_revision + 1,
                     updated = ?2 WHERE project = ?1",
                    params![project.as_str(), now],
                )?;
                Ok(())
            })
        }
        hub::Command::Configure { settings: change, .. } => {
            let Some(row) = held else {
                return Err(RpcError::new(
                    ErrorCode::NotFound,
                    "start this project's swarm first",
                ));
            };
            change.check().map_err(|e| refused(&e))?;
            let settings = row.settings.merged(&change);
            if settings == row.settings {
                return Ok(());
            }
            events.push(hub::Event::Configured {
                project: project.clone(),
                settings: settings.clone(),
            });
            let json = serde_json::to_string(&settings).map_err(internal)?;
            let project = project.clone();
            // Hub finish (H11): a model picked for the orchestrator is its session's from now on,
            // so a fresh session after rotation starts on it too.
            let picked = change
                .model
                .clone()
                .filter(|model| row.settings.model.as_ref() != Some(model));
            Box::new(move |tx| {
                tx.execute(
                    "UPDATE hubs SET settings = ?2, updated = ?3 WHERE project = ?1",
                    params![project.as_str(), json, now],
                )?;
                if let Some(model) = picked {
                    tx.execute(
                        "UPDATE hubs SET model = ?2 WHERE project = ?1 AND pm IS NOT NULL",
                        params![project.as_str(), model],
                    )?;
                }
                Ok(())
            })
        }
        hub::Command::Wake { .. } => {
            if !held.as_ref().is_some_and(|row| row.enabled) {
                return Err(RpcError::new(ErrorCode::Conflict, "this project's swarm is off"));
            }
            let (project, origin) = (project.clone(), format!("request:{request}"));
            Box::new(move |tx| {
                inbox::insert(
                    tx,
                    &project,
                    hub::InboxKind::ManualWake,
                    None,
                    None,
                    "The user asked you to look now.",
                    "",
                    &origin,
                    now,
                )?;
                Ok(())
            })
        }
        hub::Command::Reorder { .. } => return Ok(()),
        hub::Command::Reset { .. } => {
            let Some(row) = held else {
                return Err(RpcError::new(
                    ErrorCode::NotFound,
                    "this project's swarm was never started",
                ));
            };
            if row.alert.is_none() && row.failures == 0 {
                return Ok(());
            }
            events.push(hub::Event::Reset {
                project: project.clone(),
            });
            let project = project.clone();
            Box::new(move |tx| {
                tx.execute(
                    "UPDATE hubs SET alert = NULL, failures = 0, updated = ?2 WHERE project = ?1",
                    params![project.as_str(), now],
                )?;
                Ok(())
            })
        }
    };
    let events = events.into_iter().map(ftll_protocol::Event::Hub).collect();
    core.write(events, |tx| {
        write(tx)?;
        if cleanup {
            tx.execute(
                "INSERT OR IGNORE INTO cleanup_hubs VALUES (?1)",
                [project.as_str()],
            )?;
        } else if activate {
            tx.execute("DELETE FROM cleanup_hubs WHERE project = ?1", [project.as_str()])?;
        }
        Ok(())
    })
    .map_err(internal)?;
    core.hub_signal().bump();
    Ok(())
}

// Hub finish (H11)
/// `hub.reorder`: the named hubs take places 0, 1, 2… in that order, and hubs left out follow
/// them, keeping their order among themselves.
fn reorder(core: &mut Core, projects: Vec<ProjectId>, now: Millis) -> Result<(), RpcError> {
    if projects.len() > hub::MAX_REORDER {
        return Err(RpcError::new(
            ErrorCode::BadRequest,
            format!("at most {} swarms at once", hub::MAX_REORDER),
        ));
    }
    let held = rows(core.conn()).map_err(internal)?;
    let mut order: Vec<ProjectId> = Vec::new();
    for project in &projects {
        if held.iter().any(|row| &row.project == project) && !order.contains(project) {
            order.push(project.clone());
        }
    }
    let mut rest: Vec<&Row> = held.iter().filter(|row| !order.contains(&row.project)).collect();
    rest.sort_by_key(|row| (row.rank.is_none(), row.rank));
    order.extend(rest.into_iter().map(|row| row.project.clone()));
    let unchanged = order.iter().enumerate().all(|(i, project)| {
        held.iter()
            .any(|row| &row.project == project && row.rank == u32::try_from(i).ok())
    });
    if unchanged {
        return Ok(());
    }
    let events = vec![ftll_protocol::Event::Hub(hub::Event::Reordered {
        projects: order.clone(),
    })];
    core.write(events, move |tx| {
        for (i, project) in order.iter().enumerate() {
            tx.execute(
                "UPDATE hubs SET rank = ?2, updated = ?3 WHERE project = ?1",
                params![project.as_str(), i as i64, now],
            )?;
        }
        Ok(())
    })
    .map_err(internal)?;
    core.hub_signal().bump();
    Ok(())
}

/// Answers a client's `hub.*` command.
pub async fn command(
    commander: &Arc<Commander>,
    id: RequestId,
    command: hub::Command,
) -> Result<Reply, RpcError> {
    commander
        .with(move |inner| apply(&mut inner.core, &id, command, ftll_store::now()))
        .await?;
    Ok(Reply::Accepted)
}

// subscribe_hub

fn payload(id: &RequestId, hubs: Hubs) -> Result<Payload, RpcError> {
    Payload::json(&Notification::Stream {
        subscription: id.clone(),
        item: StreamItem::Hub(Box::new(hubs)),
    })
    .map_err(internal)
}

/// The hubs now, read once per change and shared by every client watching them ([`Shared`]).
pub async fn read_hubs(commander: &Commander) -> Result<Hubs, RpcError> {
    let shared = commander.hub_shared();
    // The signal's value before the read: a snapshot is never older than its key.
    let version = commander.hub_signal().value();
    let mut last = shared.last.lock().await;
    if let Some((at, read, hubs)) = last.as_ref()
        && *at == version
        && read.elapsed() < RECHECK
    {
        return Ok((**hubs).clone());
    }
    let hubs = commander
        .read(|core| snapshot(core, ftll_store::now()))
        .await
        .map_err(internal)?;
    shared.reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    *last = Some((version, std::time::Instant::now(), Arc::new(hubs.clone())));
    Ok(hubs)
}

/// `subscribe_hub`: every hub now, then again whenever they differ from what this client last
/// got.
pub async fn subscribe(
    commander: &Arc<Commander>,
    incoming: IncomingRequest,
    link: &Link,
    id: &RequestId,
) -> Option<AbortHandle> {
    // Subscribed to the signal before the first read, so a change between them is not missed.
    let mut changes = commander.hub_signal().subscribe();
    let first = match read_hubs(commander).await {
        Ok(hubs) => hubs,
        Err(error) => {
            let _ = incoming.fail(error);
            return None;
        }
    };
    let initial = match payload(id, first.clone()) {
        Ok(initial) => initial,
        Err(error) => {
            let _ = incoming.fail(error);
            return None;
        }
    };
    incoming.reply(&Reply::Subscribed).ok()?;
    let (commander, link, id) = (commander.clone(), link.clone(), id.clone());
    let task = tokio::spawn(async move {
        if !crate::server::send_stream(&link, initial).await {
            return;
        }
        let mut last = first;
        loop {
            tokio::select! {
                changed = changes.changed() => if changed.is_err() { return },
                () = tokio::time::sleep(RECHECK) => {}
            }
            let Ok(hubs) = read_hubs(&commander).await else {
                continue;
            };
            if hubs == last {
                continue;
            }
            let Ok(next) = payload(&id, hubs.clone()) else {
                continue;
            };
            if !crate::server::send_stream(&link, next).await {
                return;
            }
            last = hubs;
        }
    });
    Some(task.abort_handle())
}

// The driver

/// What the driver is doing and when it may try a failed action again.
#[derive(Default)]
struct Doing {
    running: HashSet<String>,
    later: HashMap<String, Instant>,
}

/// Runs the wake loop for as long as the commander lives: plans under the lock, does what the
/// plan says through the router, and records each outcome.
pub async fn run(commander: Weak<Commander>) {
    let doing = Arc::new(Mutex::new(Doing::default()));
    let mut changes = match commander.upgrade() {
        Some(commander) => commander.hub_signal().subscribe(),
        None => return,
    };
    loop {
        let Some(strong) = commander.upgrade() else { return };
        let now = ftll_store::now();
        let planned = strong.with(move |inner| wake::plan(&mut inner.core, now)).await;
        let mut sleep = IDLE;
        match planned {
            Ok(plan) => {
                if plan.changed {
                    strong.hub_signal().bump();
                }
                if let Some(next) = plan.next {
                    let wait = u64::try_from((next - now).max(0)).unwrap_or_default();
                    sleep = sleep.min(Duration::from_millis(wait));
                }
                for action in plan.actions {
                    let key = action.key();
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
                        let ok = execute(&commander, action).await;
                        let mut held = doing.lock().unwrap_or_else(PoisonError::into_inner);
                        held.running.remove(&key);
                        if !ok {
                            held.later.insert(key, Instant::now() + BACKOFF);
                        }
                        drop(held);
                        commander.hub_signal().bump();
                    });
                }
            }
            Err(error) => {
                tracing::error!(%error, "the hub's wake loop could not plan");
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

/// Does one planned action and records how it went. Returns whether it went (false: back off).
async fn execute(commander: &Arc<Commander>, action: Action) -> bool {
    // A person may have paused the project since this action was planned.
    let project = match &action {
        Action::CreatePm { project, .. } | Action::Send { project, .. } => project.clone(),
    };
    if !commander
        .read(move |core| {
            load(core.conn(), &project).is_ok_and(|row| row.is_some_and(|h| h.enabled && !h.paused))
        })
        .await
    {
        return false;
    }
    match action {
        Action::CreatePm {
            project,
            placing,
            title,
        } => {
            let create = Command::Placement(placement::Command::ThreadCreate {
                project: project.clone(),
                title: Some(title),
                model: placing.model.clone(),
                workspace: Default::default(),
                on: Place::Machine {
                    machine: placing.machine.clone(),
                },
            });
            let outcome = router::command(commander, placing.request.clone(), create, Delivery::Now).await;
            let online = commander.is_online(&placing.machine);
            let ok = matches!(outcome, Ok(Reply::Thread { .. }));
            if let Err(error) = &outcome {
                tracing::warn!(%project, machine = %placing.machine, %error, "could not make the swarm's PM thread yet");
            }
            let recorded = commander
                .with(move |inner| {
                    wake::pm_outcome(
                        &mut inner.core,
                        &project,
                        &placing,
                        outcome,
                        online,
                        ftll_store::now(),
                    )
                })
                .await;
            if let Err(error) = recorded {
                tracing::error!(%error, "could not record the PM thread");
                return false;
            }
            ok
        }
        Action::Send {
            wake,
            attempt,
            thread,
            request,
            text,
            ..
        } => {
            let send = Command::MessageSend {
                thread,
                text,
                attachments: Vec::new(),
                delivery: ftll_protocol::composer::Delivery::Queue,
            };
            let delivery = Delivery::WhenOnline {
                ttl: crate::tools::thread::AGENT_TTL,
            };
            let outcome = router::command(commander, request, send, delivery).await;
            if let Err(error) = &outcome {
                tracing::info!(wake, %error, "a wake didn't reach the PM yet");
            }
            let recorded = commander
                .with(move |inner| wake::sent(&mut inner.core, wake, attempt, outcome, ftll_store::now()))
                .await;
            match recorded {
                Ok(went) => went,
                Err(error) => {
                    tracing::error!(%error, "could not record a wake");
                    false
                }
            }
        }
    }
}

// Seams for the simulation, which drives the core with no agents.

/// Records `thread` as launched by `parent`, as `ftll_thread launch` does.
#[doc(hidden)]
pub fn adopt(
    core: &Core,
    thread: &ThreadId,
    parent: &ThreadId,
    project: &ProjectId,
    machine: &MachineId,
) -> crate::Result<()> {
    core.conn().execute(
        "INSERT OR IGNORE INTO tool_children (thread, parent, project, machine, request, at)
         VALUES (?1, ?2, ?3, ?4, ?1, 0)",
        params![
            thread.as_str(),
            parent.as_str(),
            project.as_str(),
            machine.as_str()
        ],
    )?;
    Ok(())
}

/// Every inbox event (its origin and the wake that took it) and every wake (its id, state, time,
/// sources and whether it was churn), for checks.
#[doc(hidden)]
#[derive(Debug, Default)]
pub struct Audit {
    pub inbox: Vec<(Option<String>, Option<i64>)>,
    pub wakes: Vec<(i64, String, Millis, Vec<ThreadId>, bool)>,
}

#[doc(hidden)]
pub fn audit(core: &Core) -> crate::Result<Audit> {
    let conn = core.conn();
    let mut statement = conn.prepare("SELECT origin, wake FROM hub_inbox ORDER BY id")?;
    let inbox = statement
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut statement = conn.prepare("SELECT id, state, at, sources, churn FROM hub_wakes ORDER BY id")?;
    let wakes = statement
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default(),
                r.get::<_, i64>(4)? != 0,
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Audit { inbox, wakes })
}
