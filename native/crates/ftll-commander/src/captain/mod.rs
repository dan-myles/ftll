//! Captains on the commander (`docs/COMMANDER.md` §3.4, unit H7). The user calls one a named
//! swarm. The shapes clients and agents see are in [`ftll_protocol::captain`].
//!
//! A captain is the hub's machinery scoped to its crew instead of a whole project:
//!
//! - **State** is the `captain` subject's tables: each captain and its orchestrator threads
//!   (`captain_sessions`), its crew (`captain_crew`), its inbox and wakes, how far each mirror has
//!   been fed, its Drive's revisions, and orchestrator threads still to delete.
//! - **Crew.** A thread a captain's thread launches with `ftll_thread` is in its crew from the
//!   launch's own record (`tool_children`), so nothing can launch a thread that misses its crew. A
//!   person adds or releases threads; a release is kept as a row, so the launch record never brings
//!   it back. A thread is in at most one crew.
//! - [`inbox`]: the feeder, a fold over the mirrors like the hub's: a crew turn's end, failure or
//!   wait on the user becomes an inbox event exactly once.
//! - [`wake`]: the hub's wake loop for captains: the same breaker ([`crate::hub::breaker`]), the
//!   same rotation ([`crate::hub::rotation`]), the same wake message, under its own request ids.
//! - [`context`]: the captain's block (planner profile, its goal, its rules, its crew) and each
//!   crew thread's (`CREW.md`), in the same instruction entry as the project's hub block.
//! - [`drive`]: the Drive, revisioned like memory, and the `captain_drive` tool.
//!
//! Every change runs under the core's lock, decided on the rows as they stand.

pub mod context;
pub mod drive;
pub mod inbox;
mod repositories;
pub mod wake;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::{Duration, Instant};

use ftll_protocol::captain::{self as wire, Captain, CaptainId, RunsOn};
use ftll_protocol::hub::{self, Alert, HubState, InboxKind, Settings, WakeState, Worker};
use ftll_protocol::placement::Place;
use ftll_protocol::{
    ErrorCode, MachineId, Millis, ProjectId, Reply, RequestId, RpcError, ThreadId, ThreadStatus,
};
use ftll_store::Subject;
use rusqlite::{OptionalExtension, params};

use crate::core::Core;
use crate::hub::{Placing, busy, mirrored, turns};
use crate::server::Commander;

pub use wake::{Action, Plan};

/// The captains' tables. A step on main never changes.
pub const CAPTAIN: Subject = Subject {
    name: "captain",
    steps: &[
        // 1: each captain with its orchestrator now (as `hubs` holds a PM); every orchestrator
        // thread it had; its crew, releases kept; its inbox and wakes, as the hub's; how far each
        // mirror has been fed; every revision of its Drive's files with their text; what each
        // request id did; and orchestrator threads a delete still has to remove.
        "
    CREATE TABLE captains (
        id TEXT PRIMARY KEY,
        project TEXT NOT NULL,
        name TEXT NOT NULL,
        settings TEXT NOT NULL DEFAULT '{}',
        runs_on TEXT NOT NULL,
        archived INTEGER NOT NULL DEFAULT 0,
        thread TEXT,
        machine TEXT,
        model TEXT,
        session_started INTEGER NOT NULL DEFAULT 0,
        sessions INTEGER NOT NULL DEFAULT 0,
        placing TEXT,
        failures INTEGER NOT NULL DEFAULT 0,
        pm_failures INTEGER NOT NULL DEFAULT 0,
        alert TEXT,
        spec TEXT NOT NULL,
        created INTEGER NOT NULL,
        updated INTEGER NOT NULL
    );
    CREATE TABLE captain_sessions (
        thread TEXT PRIMARY KEY,
        captain TEXT NOT NULL,
        machine TEXT,
        model TEXT,
        reason TEXT NOT NULL,
        at INTEGER NOT NULL
    );
    CREATE INDEX captain_sessions_by_captain ON captain_sessions (captain, at);
    CREATE TABLE captain_crew (
        thread TEXT PRIMARY KEY,
        captain TEXT NOT NULL,
        member INTEGER NOT NULL,
        at INTEGER NOT NULL
    );
    CREATE INDEX captain_crew_by_captain ON captain_crew (captain, member, at);
    CREATE TABLE captain_inbox (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        captain TEXT NOT NULL,
        kind TEXT NOT NULL,
        thread TEXT,
        machine TEXT,
        summary TEXT NOT NULL,
        detail TEXT NOT NULL DEFAULT '',
        origin TEXT UNIQUE,
        at INTEGER NOT NULL,
        wake INTEGER
    );
    CREATE INDEX captain_inbox_pending ON captain_inbox (captain, wake, id);
    CREATE TABLE captain_wakes (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        captain TEXT NOT NULL,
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
    CREATE INDEX captain_wakes_by_captain ON captain_wakes (captain, id);
    CREATE TABLE captain_feeds (log TEXT PRIMARY KEY, fed INTEGER NOT NULL);
    CREATE TABLE captain_drive (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        captain TEXT NOT NULL,
        path TEXT NOT NULL,
        revision INTEGER NOT NULL,
        actor TEXT NOT NULL,
        thread TEXT,
        text TEXT NOT NULL,
        at INTEGER NOT NULL,
        UNIQUE (captain, path, revision)
    );
    CREATE TABLE captain_receipts (request TEXT PRIMARY KEY, outcome TEXT NOT NULL, at INTEGER NOT NULL);
    CREATE INDEX captain_receipts_by_age ON captain_receipts (at);
    CREATE TABLE captain_deleting (
        thread TEXT PRIMARY KEY,
        captain TEXT NOT NULL,
        at INTEGER NOT NULL
    );
    ",
        // 2: repositories a person explicitly attached to this named swarm.
        "ALTER TABLE captains ADD COLUMN repositories TEXT NOT NULL DEFAULT '[]';
     ALTER TABLE captains ADD COLUMN repository_revision INTEGER NOT NULL DEFAULT 0;",
    ],
    legacy: &[],
};

/// The most pending events, wakes and crew threads a snapshot carries.
const SHOWN_PENDING: usize = 50;
const SHOWN_WAKES: usize = 20;
const SHOWN_CREW: usize = 50;
/// How long the driver leaves an action that failed before trying it again.
const BACKOFF: Duration = Duration::from_secs(5);
/// How long the driver sleeps with nothing due.
const IDLE: Duration = Duration::from_secs(30);

/// One row of `captains`.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: CaptainId,
    pub repositories: Vec<ProjectId>,
    pub repository_revision: u64,
    pub project: ProjectId,
    pub name: String,
    pub settings: Settings,
    pub runs_on: RunsOn,
    pub archived: bool,
    pub thread: Option<ThreadId>,
    pub machine: Option<MachineId>,
    pub model: Option<String>,
    pub session_started: Millis,
    pub sessions: u32,
    pub placing: Option<Placing>,
    pub failures: u32,
    pub pm_failures: u32,
    pub alert: Option<Alert>,
    pub created: Millis,
}

fn json_col<T: serde::de::DeserializeOwned>(text: Option<String>) -> Option<T> {
    text.and_then(|text| serde_json::from_str(&text).ok())
}

pub(crate) fn count(value: i64) -> u32 {
    u32::try_from(value).unwrap_or_default()
}

const ROW: &str = "SELECT id, project, name, settings, runs_on, archived, thread, machine, model, session_started, \
                   sessions, placing, failures, pm_failures, alert, created, repositories, repository_revision FROM captains";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    Ok(Row {
        id: CaptainId(r.get(0)?),
        project: ProjectId(r.get(1)?),
        name: r.get(2)?,
        settings: json_col(Some(r.get(3)?)).unwrap_or_default(),
        runs_on: json_col(Some(r.get(4)?)).unwrap_or_default(),
        archived: r.get::<_, i64>(5)? != 0,
        thread: r.get::<_, Option<String>>(6)?.map(ThreadId),
        machine: r.get::<_, Option<String>>(7)?.map(MachineId),
        model: r.get(8)?,
        session_started: r.get(9)?,
        sessions: count(r.get(10)?),
        placing: json_col(r.get(11)?),
        failures: count(r.get(12)?),
        pm_failures: count(r.get(13)?),
        alert: json_col(r.get(14)?),
        created: r.get(15)?,
        repositories: json_col(Some(r.get(16)?)).unwrap_or_default(),
        repository_revision: r.get(17)?,
    })
}

/// Every captain, by project and name.
pub fn rows(conn: &rusqlite::Connection) -> crate::Result<Vec<Row>> {
    let mut statement = conn.prepare(&format!("{ROW} ORDER BY project, name, id"))?;
    let rows = statement.query_map([], row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn load(conn: &rusqlite::Connection, id: &CaptainId) -> crate::Result<Option<Row>> {
    Ok(conn
        .query_row(&format!("{ROW} WHERE id = ?1"), [id.as_str()], row)
        .optional()?)
}

/// Every orchestrator thread `captain` has had, oldest first.
pub fn sessions(conn: &rusqlite::Connection, captain: &CaptainId) -> crate::Result<Vec<ThreadId>> {
    let mut statement =
        conn.prepare("SELECT thread FROM captain_sessions WHERE captain = ?1 ORDER BY at, thread")?;
    let rows = statement.query_map([captain.as_str()], |r| Ok(ThreadId(r.get(0)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The captain `thread` is (or was) the orchestrator of.
pub fn captain_of(conn: &rusqlite::Connection, thread: &ThreadId) -> crate::Result<Option<CaptainId>> {
    Ok(conn
        .query_row(
            "SELECT captain FROM captain_sessions WHERE thread = ?1",
            [thread.as_str()],
            |r| Ok(CaptainId(r.get(0)?)),
        )
        .optional()?)
}

/// The captain whose crew `thread` is in: added by a person, or launched by one of the captain's
/// threads and not released since.
pub fn crew_of(conn: &rusqlite::Connection, thread: &ThreadId) -> crate::Result<Option<CaptainId>> {
    let explicit: Option<(String, i64)> = conn
        .query_row(
            "SELECT captain, member FROM captain_crew WHERE thread = ?1",
            [thread.as_str()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((captain, member)) = explicit {
        return Ok((member != 0).then_some(CaptainId(captain)));
    }
    Ok(conn
        .query_row(
            "SELECT s.captain FROM tool_children c JOIN captain_sessions s ON s.thread = c.parent
              WHERE c.thread = ?1",
            [thread.as_str()],
            |r| Ok(CaptainId(r.get(0)?)),
        )
        .optional()?)
}

/// A question stays in the user's Inbox after an interruption. Show it on the crew only
/// while the same run is still going on the owning satellite.
fn awaiting_answer(core: &Core, thread: &ThreadId) -> crate::Result<bool> {
    let Some(store) = core.thread_store(thread)? else {
        return Ok(false);
    };
    let mut questions = core.conn().prepare_cached(
        "SELECT DISTINCT run FROM questions WHERE thread = ?1 AND answered = 0 AND run IS NOT NULL",
    )?;
    let mut runs = questions.query([thread.as_str()])?;
    while let Some(row) = runs.next()? {
        let run: String = row.get(0)?;
        let live: bool = store
            .conn()
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM runs WHERE id = ?1 AND thread = ?2 AND status = 'running')",
            )?
            .query_row(params![run, thread.as_str()], |r| r.get(0))?;
        if live {
            return Ok(true);
        }
    }
    Ok(false)
}

/// `captain`'s crew, newest first, including questions the commander handles itself.
pub fn crew(core: &Core, captain: &CaptainId, limit: usize) -> crate::Result<Vec<Worker>> {
    let ids: Vec<String> = {
        let mut statement = core.conn().prepare(
            "SELECT thread, at FROM captain_crew WHERE captain = ?1 AND member = 1
             UNION
             SELECT c.thread, c.at FROM tool_children c JOIN captain_sessions s ON s.thread = c.parent
              WHERE s.captain = ?1 AND NOT EXISTS (SELECT 1 FROM captain_crew k WHERE k.thread = c.thread)
             ORDER BY 2 DESC, 1 LIMIT ?2",
        )?;
        let rows = statement.query_map(params![captain.as_str(), limit as i64], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    ids.into_iter()
        .filter_map(|id| mirrored(core, &ThreadId(id)))
        .map(|thread| {
            let status = if thread.status == ThreadStatus::Running && awaiting_answer(core, &thread.id)? {
                ThreadStatus::NeedsInput
            } else {
                thread.status
            };
            Ok(Worker {
                thread: thread.id,
                title: thread.title,
                machine: thread.machine,
                status,
            })
        })
        .collect()
}

/// Current crew plus every orchestrator session. Ask the authoritative mirror for each
/// link, including threads on other machines. Never match a PR number across projects.
pub fn linked_pulls(core: &Core, project: &ProjectId, captain: &CaptainId) -> Result<HashSet<u64>, RpcError> {
    let conn = core.conn();
    if !load(conn, captain)
        .map_err(RpcError::internal)?
        .is_some_and(|row| row.project == *project)
    {
        return Err(RpcError::bad_request("Choose a swarm in this project."));
    }
    let mut query = conn
        .prepare(
            "SELECT thread FROM captain_sessions WHERE captain=?1
         UNION SELECT thread FROM captain_crew WHERE captain=?1 AND member=1
         UNION SELECT c.thread FROM tool_children c JOIN captain_sessions s ON s.thread=c.parent
            WHERE s.captain=?1 AND NOT EXISTS (SELECT 1 FROM captain_crew k WHERE k.thread=c.thread)
         LIMIT 4097",
        )
        .map_err(RpcError::internal)?;
    let ids = query
        .query_map([captain.as_str()], |r| Ok(ThreadId(r.get(0)?)))
        .map_err(RpcError::internal)?;
    let mut numbers = HashSet::new();
    for (i, id) in ids.enumerate() {
        if i == 4096 {
            return Err(RpcError::bad_request(
                "This swarm has too many threads to filter its pull requests.",
            ));
        }
        if let Some(thread) = mirrored(core, &id.map_err(RpcError::internal)?)
            && thread.project == *project
            && let Some(pr) = thread.pr
        {
            numbers.insert(pr.number);
        }
    }
    Ok(numbers)
}

/// `captain`'s open issues: Board tasks with its label, not done or cancelled.
fn issues(conn: &rusqlite::Connection, row: &Row) -> crate::Result<u32> {
    let n: i64 = conn.query_row(
        "SELECT count(*) FROM board_labels l JOIN board_tasks t ON t.project = l.project AND t.seq = l.seq
          WHERE l.project = ?1 AND l.label = ?2 AND t.status NOT IN ('done', 'cancelled')",
        params![row.project.as_str(), wire::label(&row.id)],
        |r| r.get(0),
    )?;
    Ok(count(n))
}

/// One captain as clients see it.
pub fn snapshot_one(core: &Core, row: &Row, now: Millis) -> crate::Result<Captain> {
    let conn = core.conn();
    let crew = crew(core, &row.id, SHOWN_CREW)?;
    let wakes = wake::wakes(conn, &row.id, SHOWN_WAKES)?;
    let busy_now = match &row.thread {
        Some(thread) => busy(core, thread)?,
        None => false,
    };
    let alert = row
        .alert
        .clone()
        .filter(|alert| alert.until.is_none_or(|until| until > now) || !alert.kind.stops());
    let stopped = alert.as_ref().is_some_and(|alert| alert.kind.stops());
    let working = busy_now
        || crew.iter().any(|w| w.status.is_running())
        || wakes
            .iter()
            .any(|w| matches!(w.state, WakeState::Sending | WakeState::Sent));
    let state = if row.archived {
        HubState::Off
    } else if stopped {
        HubState::Waiting
    } else if row.thread.is_none() || row.placing.is_some() && row.sessions == 0 {
        HubState::Starting
    } else if working {
        HubState::Working
    } else {
        HubState::Idle
    };
    Ok(Captain {
        repositories: row.repositories.clone(),
        repository_revision: row.repository_revision,
        id: row.id.clone(),
        project: row.project.clone(),
        name: row.name.clone(),
        archived: row.archived,
        state,
        settings: row.settings.clone(),
        runs_on: row.runs_on.clone(),
        thread: row.thread.clone(),
        machine: row.machine.clone(),
        model: row.model.clone(),
        turns: match &row.thread {
            Some(thread) => turns(core, thread)?,
            None => 0,
        },
        session_started_at: row.session_started,
        sessions: sessions(conn, &row.id)?,
        pending: inbox::pending(conn, &row.id, SHOWN_PENDING)?,
        wakes,
        crew,
        alert,
        drive: drive::summary(conn, &row.id)?,
        issues: issues(conn, row)?,
        created_at: row.created,
    })
}

/// Every captain as clients see it now.
pub fn snapshot(core: &Core, now: Millis) -> crate::Result<Vec<Captain>> {
    rows(core.conn())?
        .iter()
        // The Chief of Staff (C1) is a named swarm underneath, shown as Commander, not among them.
        .filter(|row| row.id.as_str() != crate::chief::ID)
        .map(|row| snapshot_one(core, row, now))
        .collect()
}

// Placement

/// Where a thread `caller` launches with no machine named goes, when `caller` is a captain whose
/// crew runs on a set of machines: the least busy online one of them holding a checkout, else the
/// first of them holding one. `None` when placement decides as usual.
pub fn place_crew(
    core: &Core,
    caller: &ThreadId,
    project: &ProjectId,
) -> Result<Option<MachineId>, RpcError> {
    let Some(captain) = captain_of(core.conn(), caller).map_err(RpcError::internal)? else {
        return Ok(None);
    };
    place_for(core, &captain, project)
}

/// Where a thread of named swarm `captain` goes when nothing names a machine: the least busy
/// online one of the machines its agents run on holding a checkout, else the first of them
/// holding one. `None` when its agents run anywhere (placement decides as usual).
pub fn place_for(
    core: &Core,
    captain: &CaptainId,
    project: &ProjectId,
) -> Result<Option<MachineId>, RpcError> {
    let Some(row) = load(core.conn(), captain).map_err(RpcError::internal)? else {
        return Ok(None);
    };
    let RunsOn::Machines { machines } = &row.runs_on else {
        return Ok(None);
    };
    let held = core.checkouts(project).map_err(RpcError::internal)?;
    let allowed: Vec<_> = held.iter().filter(|h| machines.contains(&h.machine)).collect();
    if allowed.is_empty() {
        return Err(RpcError::new(
            ErrorCode::BadRequest,
            format!(
                "none of the machines this swarm's threads run on ({}) holds a checkout of this project",
                machines
                    .iter()
                    .map(MachineId::as_str)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        ));
    }
    let online = allowed
        .iter()
        .filter(|h| h.online)
        .min_by(|a, b| a.running.cmp(&b.running).then_with(|| a.machine.cmp(&b.machine)));
    Ok(Some(online.unwrap_or(&allowed[0]).machine.clone()))
}

/// Where a captain's orchestrator thread goes: its pinned machine, else where placement puts a
/// thread of its project.
fn place_captain(core: &Core, row: &Row) -> Result<MachineId, RpcError> {
    let on = match &row.settings.machine {
        Some(machine) => Place::Machine {
            machine: machine.clone(),
        },
        None => Place::Auto,
    };
    core.place(&row.project, &on)
}

// Commands

fn not_found(id: &CaptainId) -> RpcError {
    RpcError::new(ErrorCode::NotFound, format!("no such swarm {id}"))
}

type Write = Box<dyn FnOnce(&rusqlite::Transaction<'_>) -> crate::Result<()>>;

/// A thread that can't join a crew or become a captain, and why.
fn taken(core: &Core, thread: &ThreadId, captain: &CaptainId) -> Result<(), RpcError> {
    let conn = core.conn();
    if crate::hub::pm_project(conn, thread)
        .map_err(RpcError::internal)?
        .is_some()
    {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "that thread runs its project's swarm",
        ));
    }
    if crate::hub::worker_project(conn, thread)
        .map_err(RpcError::internal)?
        .is_some()
    {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "that thread is one of its project swarm's agents",
        ));
    }
    if let Some(other) = captain_of(conn, thread).map_err(RpcError::internal)?
        && &other != captain
    {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "that thread runs another swarm",
        ));
    }
    Ok(())
}

/// The first captain on: the feeder starts at every mirror's end.
fn first_cursors(core: &Core) -> crate::Result<Vec<(ftll_protocol::LogId, ftll_protocol::Seq)>> {
    let any: Option<i64> = core
        .conn()
        .query_row("SELECT 1 FROM captains WHERE archived = 0 LIMIT 1", [], |r| {
            r.get(0)
        })
        .optional()?;
    Ok(if any.is_some() {
        Vec::new()
    } else {
        core.mirrors
            .iter()
            .map(|(log, mirror)| (log.clone(), mirror.last))
            .collect()
    })
}

/// What a create or promote asked for, kept so the same request again changes nothing and a
/// different one for the same id is refused.
fn spec_json(command: &wire::Command) -> String {
    serde_json::to_string(command).unwrap_or_default()
}

/// Checks and normalises a new captain's name, settings and machines.
fn checked(name: &str, settings: &Settings, runs_on: &RunsOn) -> Result<String, RpcError> {
    let name = wire::check_name(name).map_err(RpcError::bad_request)?;
    settings.check().map_err(RpcError::bad_request)?;
    runs_on.check().map_err(RpcError::bad_request)?;
    Ok(name)
}

/// Applies one `captain.*` change under the core's lock.
pub fn apply(
    core: &mut Core,
    request: &RequestId,
    command: wire::Command,
    now: Millis,
) -> Result<(), RpcError> {
    let id = command.captain().clone();
    wire::check_id(&id).map_err(RpcError::bad_request)?;
    let held = load(core.conn(), &id).map_err(RpcError::internal)?;
    let mut events = Vec::new();
    let write: Write = match command.clone() {
        wire::Command::Create {
            project,
            repositories,
            name,
            settings,
            runs_on,
            ..
        } => {
            let spec = spec_json(&command);
            if let Some(row) = &held {
                return same_spec(core, row, &spec);
            }
            if core.project(&project).map_err(RpcError::internal)?.is_none() {
                return Err(RpcError::new(
                    ErrorCode::NotFound,
                    format!("no such project {project}"),
                ));
            }
            let name = checked(&name, &settings, &runs_on)?;
            events.push(wire::Event::Created {
                captain: id.clone(),
                project: project.clone(),
                name: name.clone(),
                thread: None,
            });
            let projects = repositories::checked(core, &project, repositories)?;
            let revision = u64::from(!projects.is_empty());
            let json = serde_json::to_string(&projects).map_err(RpcError::internal)?;
            if revision > 0 {
                events.push(wire::Event::RepositoriesChanged {
                    captain: id.clone(),
                    projects,
                    revision,
                });
            }
            let ends = first_cursors(core).map_err(RpcError::internal)?;
            let (settings, runs_on) = (
                serde_json::to_string(&settings).map_err(RpcError::internal)?,
                serde_json::to_string(&runs_on).map_err(RpcError::internal)?,
            );
            let id = id.clone();
            Box::new(move |tx| {
                tx.execute(
                    "INSERT INTO captains (id, project, name, settings, runs_on, spec, created, updated, repositories, repository_revision)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?8, ?9)",
                    params![id.as_str(), project.as_str(), name, settings, runs_on, spec, now, json, revision],
                )?;
                inbox::start_cursors(tx, &ends)?;
                Ok(())
            })
        }
        wire::Command::Promote {
            thread,
            name,
            settings,
            runs_on,
            ..
        } => {
            let spec = spec_json(&command);
            if let Some(row) = &held {
                return same_spec(core, row, &spec);
            }
            let Some(found) = mirrored(core, &thread) else {
                return Err(RpcError::new(
                    ErrorCode::NotFound,
                    format!("no such thread {thread}"),
                ));
            };
            taken(core, &thread, &id)?;
            if captain_of(core.conn(), &thread)
                .map_err(RpcError::internal)?
                .is_some()
            {
                return Err(RpcError::new(
                    ErrorCode::Conflict,
                    "that thread already runs a swarm",
                ));
            }
            let name = checked(&name, &settings, &runs_on)?;
            let was_crew = crew_of(core.conn(), &thread).map_err(RpcError::internal)?;
            events.push(wire::Event::Created {
                captain: id.clone(),
                project: found.project.clone(),
                name: name.clone(),
                thread: Some(thread.clone()),
            });
            if let Some(old) = &was_crew {
                events.push(wire::Event::CrewReleased {
                    captain: old.clone(),
                    thread: thread.clone(),
                });
            }
            let ends = first_cursors(core).map_err(RpcError::internal)?;
            let (settings, runs_on) = (
                serde_json::to_string(&settings).map_err(RpcError::internal)?,
                serde_json::to_string(&runs_on).map_err(RpcError::internal)?,
            );
            let id = id.clone();
            let machine = found.machine.clone();
            let model = found.model.clone();
            Box::new(move |tx| {
                tx.execute(
                    "INSERT INTO captains (id, project, name, settings, runs_on, spec, thread, machine, model,
                       session_started, sessions, created, updated)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 1, ?10, ?10)",
                    params![
                        id.as_str(),
                        found.project.as_str(),
                        name,
                        settings,
                        runs_on,
                        spec,
                        thread.as_str(),
                        machine.as_ref().map(MachineId::as_str),
                        model,
                        now
                    ],
                )?;
                tx.execute(
                    "INSERT INTO captain_sessions (thread, captain, machine, model, reason, at)
                     VALUES (?1, ?2, ?3, ?4, 'promoted', ?5)",
                    params![
                        thread.as_str(),
                        id.as_str(),
                        machine.as_ref().map(MachineId::as_str),
                        model,
                        now
                    ],
                )?;
                // Out of any crew it was in: a captain is in none.
                tx.execute(
                    "INSERT INTO captain_crew (thread, captain, member, at) VALUES (?1, ?2, 0, ?3)
                     ON CONFLICT (thread) DO UPDATE SET member = 0, at = excluded.at",
                    params![
                        thread.as_str(),
                        was_crew.as_ref().map_or(id.as_str(), CaptainId::as_str),
                        now
                    ],
                )?;
                inbox::start_cursors(tx, &ends)?;
                Ok(())
            })
        }
        wire::Command::Repositories {
            projects,
            expected_revision,
            ..
        } => {
            return repositories::replace(
                core,
                request,
                &held.ok_or_else(|| not_found(&id))?,
                projects,
                expected_revision,
                now,
            );
        }
        wire::Command::Configure {
            name,
            settings: change,
            runs_on,
            ..
        } => {
            let row = held.ok_or_else(|| not_found(&id))?;
            let name = match name {
                Some(name) => wire::check_name(&name).map_err(RpcError::bad_request)?,
                None => row.name.clone(),
            };
            change.check().map_err(RpcError::bad_request)?;
            if let Some(runs_on) = &runs_on {
                runs_on.check().map_err(RpcError::bad_request)?;
            }
            let settings = row.settings.merged(&change);
            let runs_on = runs_on.unwrap_or_else(|| row.runs_on.clone());
            if name == row.name && settings == row.settings && runs_on == row.runs_on {
                return Ok(());
            }
            events.push(wire::Event::Configured {
                captain: id.clone(),
                name: name.clone(),
                settings: settings.clone(),
                runs_on: runs_on.clone(),
            });
            let (settings, runs_on) = (
                serde_json::to_string(&settings).map_err(RpcError::internal)?,
                serde_json::to_string(&runs_on).map_err(RpcError::internal)?,
            );
            let id = id.clone();
            Box::new(move |tx| {
                tx.execute(
                    "UPDATE captains SET name = ?2, settings = ?3, runs_on = ?4, updated = ?5 WHERE id = ?1",
                    params![id.as_str(), name, settings, runs_on, now],
                )?;
                Ok(())
            })
        }
        wire::Command::Archive { .. } | wire::Command::Restore { .. } => {
            let row = held.ok_or_else(|| not_found(&id))?;
            let archive = matches!(command, wire::Command::Archive { .. });
            if row.archived == archive {
                return Ok(());
            }
            if archive {
                repositories::check_detach(core, &row, &[])?;
            }
            let ends = if archive {
                Vec::new()
            } else {
                first_cursors(core).map_err(RpcError::internal)?
            };
            events.push(if archive {
                wire::Event::Archived { captain: id.clone() }
            } else {
                wire::Event::Restored { captain: id.clone() }
            });
            let id = id.clone();
            Box::new(move |tx| {
                tx.execute(
                    "UPDATE captains SET archived = ?2, updated = ?3 WHERE id = ?1",
                    params![id.as_str(), i64::from(archive), now],
                )?;
                inbox::start_cursors(tx, &ends)?;
                Ok(())
            })
        }
        wire::Command::Demote { .. } | wire::Command::Delete { .. } => {
            let Some(row) = held else {
                // Gone already: a resend, or someone else's delete.
                return Ok(());
            };
            repositories::check_detach(core, &row, &[])?;
            let delete = matches!(command, wire::Command::Delete { .. });
            let threads = sessions(core.conn(), &id).map_err(RpcError::internal)?;
            events.push(if delete {
                wire::Event::Deleted { captain: id.clone() }
            } else {
                wire::Event::Demoted {
                    captain: id.clone(),
                    thread: row.thread.clone(),
                }
            });
            let id = id.clone();
            let dir = core.dir().to_owned();
            Box::new(move |tx| {
                if delete {
                    for thread in &threads {
                        tx.execute(
                            "INSERT OR IGNORE INTO captain_deleting (thread, captain, at) VALUES (?1, ?2, ?3)",
                            params![thread.as_str(), id.as_str(), now],
                        )?;
                    }
                }
                remove(tx, &id)?;
                // The Drive's copy on disk goes with its rows. A commit that fails after it leaves
                // rows the next start writes back; a folder whose rows are gone is swept then.
                drive::disk::remove(&dir, &id);
                Ok(())
            })
        }
        wire::Command::CrewAdd { thread, .. } => {
            let row = held.ok_or_else(|| not_found(&id))?;
            let Some(found) = mirrored(core, &thread) else {
                return Err(RpcError::new(
                    ErrorCode::NotFound,
                    format!("no such thread {thread}"),
                ));
            };
            if found.project != row.project {
                return Err(RpcError::bad_request("a swarm's threads are in its own project"));
            }
            taken(core, &thread, &id)?;
            if captain_of(core.conn(), &thread)
                .map_err(RpcError::internal)?
                .is_some()
            {
                return Err(RpcError::new(ErrorCode::Conflict, "that thread runs a swarm"));
            }
            let before = crew_of(core.conn(), &thread).map_err(RpcError::internal)?;
            if before.as_ref() == Some(&id) {
                return Ok(());
            }
            if let Some(old) = before {
                events.push(wire::Event::CrewReleased {
                    captain: old,
                    thread: thread.clone(),
                });
            }
            events.push(wire::Event::CrewJoined {
                captain: id.clone(),
                thread: thread.clone(),
            });
            let id = id.clone();
            Box::new(move |tx| {
                tx.execute(
                    "INSERT INTO captain_crew (thread, captain, member, at) VALUES (?1, ?2, 1, ?3)
                     ON CONFLICT (thread) DO UPDATE SET captain = excluded.captain, member = 1, at = excluded.at",
                    params![thread.as_str(), id.as_str(), now],
                )?;
                Ok(())
            })
        }
        wire::Command::CrewRelease { thread, .. } => {
            held.ok_or_else(|| not_found(&id))?;
            if crew_of(core.conn(), &thread)
                .map_err(RpcError::internal)?
                .as_ref()
                != Some(&id)
            {
                return Ok(());
            }
            events.push(wire::Event::CrewReleased {
                captain: id.clone(),
                thread: thread.clone(),
            });
            let id = id.clone();
            Box::new(move |tx| {
                tx.execute(
                    "INSERT INTO captain_crew (thread, captain, member, at) VALUES (?1, ?2, 0, ?3)
                     ON CONFLICT (thread) DO UPDATE SET member = 0, at = excluded.at",
                    params![thread.as_str(), id.as_str(), now],
                )?;
                Ok(())
            })
        }
        wire::Command::Wake { .. } => {
            let row = held.ok_or_else(|| not_found(&id))?;
            if row.archived {
                return Err(RpcError::new(ErrorCode::Conflict, "this swarm is archived"));
            }
            let (id, origin) = (id.clone(), format!("request:{request}"));
            Box::new(move |tx| {
                inbox::insert(
                    tx,
                    &id,
                    InboxKind::ManualWake,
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
        wire::Command::Reset { .. } => {
            let row = held.ok_or_else(|| not_found(&id))?;
            if row.alert.is_none() && row.failures == 0 {
                return Ok(());
            }
            events.push(wire::Event::Reset { captain: id.clone() });
            let id = id.clone();
            Box::new(move |tx| {
                tx.execute(
                    "UPDATE captains SET alert = NULL, failures = 0, updated = ?2 WHERE id = ?1",
                    params![id.as_str(), now],
                )?;
                Ok(())
            })
        }
        wire::Command::DriveList { .. }
        | wire::Command::DriveRead { .. }
        | wire::Command::DriveHistory { .. }
        | wire::Command::DriveWrite { .. } => {
            return Err(RpcError::bad_request("a Drive command answers on its own"));
        }
    };
    let events = events.into_iter().map(ftll_protocol::Event::Captain).collect();
    core.write(events, write).map_err(RpcError::internal)?;
    core.hub_signal().bump();
    Ok(())
}

/// A create or promote for an id already taken: the same one again changes nothing.
fn same_spec(core: &Core, row: &Row, spec: &str) -> Result<(), RpcError> {
    let kept: String = core
        .conn()
        .query_row(
            "SELECT spec FROM captains WHERE id = ?1",
            [row.id.as_str()],
            |r| r.get(0),
        )
        .map_err(RpcError::internal)?;
    if kept == spec {
        Ok(())
    } else {
        Err(RpcError::new(
            ErrorCode::Conflict,
            format!("a swarm with id {} exists already", row.id),
        ))
    }
}

/// Removes `captain`'s rows: itself, its threads' roles, its crew, inbox, wakes and Drive.
fn remove(tx: &rusqlite::Connection, captain: &CaptainId) -> crate::Result<()> {
    for sql in [
        "DELETE FROM captains WHERE id = ?1",
        "DELETE FROM captain_sessions WHERE captain = ?1",
        "DELETE FROM captain_crew WHERE captain = ?1",
        "DELETE FROM captain_inbox WHERE captain = ?1",
        "DELETE FROM captain_wakes WHERE captain = ?1",
        "DELETE FROM captain_drive WHERE captain = ?1",
    ] {
        tx.execute(sql, [captain.as_str()])?;
    }
    Ok(())
}

/// Answers a client's `captain.*` command.
pub async fn command(
    commander: &Arc<Commander>,
    id: RequestId,
    command: wire::Command,
) -> Result<Reply, RpcError> {
    match command {
        wire::Command::DriveList { .. }
        | wire::Command::DriveRead { .. }
        | wire::Command::DriveHistory { .. }
        | wire::Command::DriveWrite { .. } => drive::command(commander, id, command).await,
        command => {
            commander
                .with(move |inner| apply(&mut inner.core, &id, command, ftll_store::now()))
                .await?;
            Ok(Reply::Accepted)
        }
    }
}

// The driver

#[derive(Default)]
struct Doing {
    running: HashSet<String>,
    later: HashMap<String, Instant>,
}

/// Runs the captains' wake loop for as long as the commander lives, as [`crate::hub::run`] does
/// the hubs'.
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
                        let ok = wake::execute(&commander, action).await;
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
                tracing::error!(%error, "the captains' wake loop could not plan");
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

/// What a thread's agent may see of a captain's state, for `ftll_thread` and the tools: whether
/// `thread` is a captain's or a crew thread, and which.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Captain(CaptainId),
    Crew(CaptainId),
}

pub fn part(conn: &rusqlite::Connection, thread: &ThreadId) -> crate::Result<Option<Part>> {
    if let Some(captain) = captain_of(conn, thread)? {
        return Ok(Some(Part::Captain(captain)));
    }
    Ok(crew_of(conn, thread)?.map(Part::Crew))
}

/// The Board label of the named swarm `thread` runs or works in, for the tasks it creates.
pub async fn label_for(commander: &Arc<Commander>, thread: &ThreadId) -> Option<String> {
    let thread = thread.clone();
    commander
        .read(move |core| part(core.conn(), &thread))
        .await
        .ok()
        .flatten()
        .map(|part| match part {
            Part::Captain(id) | Part::Crew(id) => wire::label(&id),
        })
}

/// Startup: the Drive's disk copy back to its rows.
pub fn reconcile(core: &Core) -> crate::Result<()> {
    drive::reconcile(core)
}

#[doc(hidden)]
pub fn hub_kind(kind: &str) -> hub::InboxKind {
    hub::InboxKind::parse(kind).unwrap_or(hub::InboxKind::ThreadCompleted)
}

// Seams for the simulation, which drives the core with no agents.

/// Every inbox event (its origin and the wake that took it) and every wake (its id and state).
#[doc(hidden)]
#[derive(Debug, Default)]
pub struct Audit {
    pub inbox: Vec<(Option<String>, Option<i64>)>,
    pub wakes: Vec<(i64, String)>,
}

#[doc(hidden)]
pub fn audit(core: &Core) -> crate::Result<Audit> {
    let conn = core.conn();
    let mut statement = conn.prepare("SELECT origin, wake FROM captain_inbox ORDER BY id")?;
    let inbox = statement
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut statement = conn.prepare("SELECT id, state FROM captain_wakes ORDER BY id")?;
    let wakes = statement
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(Audit { inbox, wakes })
}
