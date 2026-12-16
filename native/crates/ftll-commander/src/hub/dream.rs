//! Dreaming on the commander (unit H8, `docs/COMMANDER.md` §3.3). The shapes clients and agents
//! see are in [`ftll_protocol::hub::dream`].
//!
//! - **One run at a time per swarm, claimed in SQLite.** A run is a row of `dream_runs`, claimed
//!   under its trigger's idempotency key (`request`, unique), and a partial unique index allows
//!   one live run per project: two "Dream now" clicks, a click racing the nightly slot, or a
//!   retried command start one dream.
//! - **The worker** is a thread made on a machine with the project's checkout, under the request
//!   id `dream/<run>/create`, then briefed under `dream/<run>/brief`: a commander restart sends
//!   the same ids again and the satellite's receipts make each land once. Its session runs under
//!   the planner profile's denies (no edits, no shell: [`ftll_protocol::hub::Role::Dream`]), so
//!   its one way to change anything is `project_memory`, where it writes as [`Actor::Dream`]:
//!   `facts/`, `topics/` and `MEMORY.md` only, never `INSTRUCTIONS.md` or the journal, and only
//!   while its run is live.
//! - **Coverage.** `dream_inputs` pages the journal's revisions and the swarm's inbox past the
//!   run's cursors; the swarm's coverage moves to them when the run finishes or ends partial, so
//!   the next dream starts where this one stopped, and a failed one is read again.
//! - **Triggers** ([`plan`], run by the scheduler's driver, the commander's one timer): idle
//!   (quiet `idle_minutes`, at least `min_events` new inputs, none started within `idle_minutes`)
//!   and nightly (the latest `nightly_at` slot with no run since it, and something new). A slot
//!   missed while the commander was down fires once when it is back.
//! - **Ends.** `dream_finish` ends it `finished`. The cap, a worker that stops or goes quiet
//!   without finishing, or one that asks the user anything, end it `partial` with its writes kept
//!   (and its run is stopped). A worker that never got going ends it `failed`.
//! - **Revert** puts every file the run wrote back to the revision before its first write, as the
//!   user's revisions noted `revert dream <n>`, refusing the whole revert when any file changed
//!   after the run's last write. The run's own revisions (`memory_revisions` rows signed `dream`
//!   with its thread) are the truth for what it touched; `dream_steps` is the card's view of them.
//!
//! Every decision is a plain function of the core and a clock, as the hub's and the scheduler's
//! are, so tests drive it with their own.

// Code drift (N3/S5)
pub mod drift;
pub mod queue;
pub mod tool;

use ftll_protocol::hub::dream::{
    self as wire, Config, Dreams, ProposedHabit, ProposedTask, Run, RunState, Step, StepState, Trigger,
};
use ftll_protocol::hub::memory::{self as memory_wire, Actor, Section};
use ftll_protocol::hub::{InboxKind, Settings};
use ftll_protocol::placement::{Delivery, Place};
use ftll_protocol::{
    Command, ErrorCode, MachineId, Millis, ProjectId, Reply, RequestId, RpcError, RunId, ThreadId,
    ThreadStatus,
};
use ftll_store::Subject;
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

use super::memory::{self, Refused, Signed};
use crate::chief::dream as chief;
use crate::core::Core;

/// Dreaming's tables. A step on main never changes.
pub const DREAM: Subject = Subject {
    name: "dream",
    steps: &[
        // 1: each swarm's dream config; every run, claimed under its trigger's key with at most
        // one live per project, with its worker, cursors and proposals; the files each run wrote,
        // for its card; and how far each swarm's inputs have been dreamt over.
        "
    CREATE TABLE dream_config (project TEXT PRIMARY KEY, json TEXT NOT NULL, updated INTEGER NOT NULL);
    CREATE TABLE dream_runs (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        project TEXT NOT NULL,
        trigger TEXT NOT NULL,
        state TEXT NOT NULL,
        request TEXT NOT NULL UNIQUE,
        machine TEXT,
        model TEXT,
        thread TEXT,
        sent INTEGER NOT NULL DEFAULT 0,
        started INTEGER NOT NULL,
        cap_at INTEGER NOT NULL,
        touched INTEGER NOT NULL,
        ended INTEGER,
        summary TEXT,
        message TEXT,
        journal_upto INTEGER NOT NULL,
        activity_upto INTEGER NOT NULL,
        inputs INTEGER NOT NULL DEFAULT 0,
        reading TEXT,
        tasks TEXT NOT NULL DEFAULT '[]',
        habits TEXT NOT NULL DEFAULT '[]',
        decided INTEGER NOT NULL DEFAULT 0,
        reverted INTEGER
    );
    CREATE UNIQUE INDEX dream_runs_live ON dream_runs (project) WHERE state IN ('starting', 'running');
    CREATE INDEX dream_runs_by_project ON dream_runs (project, id);
    CREATE INDEX dream_runs_by_thread ON dream_runs (thread) WHERE thread IS NOT NULL;
    CREATE TABLE dream_steps (
        run INTEGER NOT NULL,
        path TEXT NOT NULL,
        before INTEGER NOT NULL,
        after INTEGER NOT NULL,
        writes INTEGER NOT NULL,
        at INTEGER NOT NULL,
        PRIMARY KEY (run, path)
    );
    CREATE TABLE dream_coverage (
        project TEXT PRIMARY KEY,
        journal INTEGER NOT NULL,
        activity INTEGER NOT NULL,
        at INTEGER NOT NULL
    );
    ",
        // 2 (N3/S5): whether a run's code drift was checked, so its worker hears it once.
        "ALTER TABLE dream_runs ADD COLUMN drift_checked INTEGER NOT NULL DEFAULT 0;",
        // 3: a worker may start while a stop is in flight, or reconnect after a restart.
        "CREATE TABLE dream_stops (run INTEGER PRIMARY KEY, thread TEXT NOT NULL, at INTEGER NOT NULL);",
    ],
    legacy: &[],
};

/// A worker idle this long after its last tool call, without finishing, has stopped.
pub const QUIET_MS: Millis = 2 * 60 * 1000;
/// A run with no worker made this long after it was claimed has failed.
pub const START_MS: Millis = 10 * 60 * 1000;
const MINUTE: Millis = 60 * 1000;
const DAY: Millis = 24 * 60 * MINUTE;
/// The title of every dream's worker thread.
pub const TITLE: &str = "Dream";

fn internal(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

fn count(value: i64) -> u32 {
    u32::try_from(value).unwrap_or_default()
}

// Config

/// `project`'s dream config, the defaults when never set.
pub fn config(conn: &rusqlite::Connection, project: &ProjectId) -> crate::Result<Config> {
    let json: Option<String> = conn
        .query_row(
            "SELECT json FROM dream_config WHERE project = ?1",
            [project.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(config) = json.and_then(|j| serde_json::from_str(&j).ok()) {
        return Ok(config);
    }
    Ok(if chief::owns(conn, project)? {
        chief::config()
    } else {
        Config::default()
    })
}

pub fn configure(core: &mut Core, project: &ProjectId, config: &Config, now: Millis) -> Result<(), RpcError> {
    config
        .check()
        .map_err(|e| RpcError::new(ErrorCode::BadRequest, e))?;
    if let Some(zone) = &config.timezone {
        crate::scheduler::schedule::zone(zone).map_err(|e| RpcError::new(ErrorCode::BadRequest, e))?;
    }
    let json = serde_json::to_string(config).map_err(internal)?;
    let project = project.clone();
    core.write(Vec::new(), move |tx| {
        tx.execute(
            "INSERT INTO dream_config (project, json, updated) VALUES (?1, ?2, ?3)
             ON CONFLICT (project) DO UPDATE SET json = excluded.json, updated = excluded.updated",
            params![project.as_str(), json, now],
        )?;
        Ok(())
    })
    .map_err(internal)?;
    Ok(())
}

// Runs

/// One row of `dream_runs`.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: u64,
    pub project: ProjectId,
    pub trigger: Trigger,
    pub state: RunState,
    pub machine: Option<MachineId>,
    pub model: Option<String>,
    pub thread: Option<ThreadId>,
    pub sent: bool,
    pub started: Millis,
    pub cap_at: Millis,
    pub touched: Millis,
    pub ended: Option<Millis>,
    pub summary: Option<String>,
    pub message: Option<String>,
    pub journal_upto: i64,
    pub activity_upto: i64,
    pub inputs: u32,
    pub reading: Option<String>,
    pub tasks: Vec<ProposedTask>,
    pub habits: Vec<ProposedHabit>,
    pub decided: bool,
    pub reverted: Option<Millis>,
}

const ROW: &str = "SELECT id, project, trigger, state, machine, model, thread, sent, started, cap_at, touched, \
                   ended, summary, message, journal_upto, activity_upto, inputs, reading, tasks, habits, \
                   decided, reverted FROM dream_runs";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    Ok(Row {
        id: u64::try_from(r.get::<_, i64>(0)?).unwrap_or_default(),
        project: ProjectId(r.get(1)?),
        trigger: Trigger::parse(&r.get::<_, String>(2)?).unwrap_or(Trigger::Manual),
        state: RunState::parse(&r.get::<_, String>(3)?).unwrap_or(RunState::Failed),
        machine: r.get::<_, Option<String>>(4)?.map(MachineId),
        model: r.get(5)?,
        thread: r.get::<_, Option<String>>(6)?.map(ThreadId),
        sent: r.get::<_, i64>(7)? != 0,
        started: r.get(8)?,
        cap_at: r.get(9)?,
        touched: r.get(10)?,
        ended: r.get(11)?,
        summary: r.get(12)?,
        message: r.get(13)?,
        journal_upto: r.get(14)?,
        activity_upto: r.get(15)?,
        inputs: count(r.get(16)?),
        reading: r.get(17)?,
        tasks: serde_json::from_str(&r.get::<_, String>(18)?).unwrap_or_default(),
        habits: serde_json::from_str(&r.get::<_, String>(19)?).unwrap_or_default(),
        decided: r.get::<_, i64>(20)? != 0,
        reverted: r.get(21)?,
    })
}

pub fn load(conn: &rusqlite::Connection, run: u64) -> crate::Result<Option<Row>> {
    Ok(conn
        .query_row(&format!("{ROW} WHERE id = ?1"), [run as i64], row)
        .optional()?)
}

/// The run `thread` is the worker of, if it is one.
pub fn worker(conn: &rusqlite::Connection, thread: &ThreadId) -> crate::Result<Option<Row>> {
    Ok(conn
        .query_row(&format!("{ROW} WHERE thread = ?1"), [thread.as_str()], row)
        .optional()?)
}

/// `project`'s live run, if one is going.
pub fn live(conn: &rusqlite::Connection, project: &ProjectId) -> crate::Result<Option<Row>> {
    Ok(conn
        .query_row(
            &format!("{ROW} WHERE project = ?1 AND state IN ('starting', 'running')"),
            [project.as_str()],
            row,
        )
        .optional()?)
}

/// `project`'s runs, newest first, at most `limit`.
pub fn runs(conn: &rusqlite::Connection, project: &ProjectId, limit: usize) -> crate::Result<Vec<Row>> {
    let mut statement =
        conn.prepare_cached(&format!("{ROW} WHERE project = ?1 ORDER BY id DESC LIMIT ?2"))?;
    let rows = statement.query_map(params![project.as_str(), limit as i64], row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// What the card shows of `run`: its inputs, each file it wrote in the order it first wrote them,
/// and the file it is reading now.
fn steps(conn: &rusqlite::Connection, run: &Row) -> crate::Result<Vec<Step>> {
    let mut out = Vec::new();
    let mut statement = conn.prepare_cached(
        "SELECT path, before, after, writes FROM dream_steps WHERE run = ?1 ORDER BY at, path",
    )?;
    let written: Vec<Step> = statement
        .query_map([run.id as i64], |r| {
            Ok(Step {
                path: r.get(0)?,
                state: StepState::Done,
                before: u64::try_from(r.get::<_, i64>(1)?).unwrap_or_default(),
                after: u64::try_from(r.get::<_, i64>(2)?).unwrap_or_default(),
                writes: count(r.get(3)?),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    let live = run.state.live();
    if run.inputs > 0 || (live && run.sent) {
        // Its inputs are read once it moved on to the files, or ended.
        let moved_on = !written.is_empty() || run.reading.is_some();
        out.push(Step {
            path: wire::INPUTS.into(),
            state: if !live || moved_on {
                StepState::Done
            } else {
                StepState::Reading
            },
            before: 0,
            after: 0,
            writes: 0,
        });
    }
    let reading = run
        .reading
        .clone()
        .filter(|path| run.state.live() && !written.iter().any(|s| &s.path == path));
    out.extend(written);
    if let Some(path) = reading {
        out.push(Step {
            path,
            state: StepState::Reading,
            before: 0,
            after: 0,
            writes: 0,
        });
    }
    Ok(out)
}

fn wire_run(conn: &rusqlite::Connection, run: Row) -> crate::Result<Run> {
    let steps = steps(conn, &run)?;
    Ok(Run {
        id: run.id,
        project: run.project,
        trigger: run.trigger,
        state: run.state,
        thread: run.thread,
        machine: run.machine,
        model: run.model,
        started: run.started,
        cap_at: run.cap_at,
        ended: run.ended,
        summary: run.summary,
        message: run.message,
        inputs: run.inputs,
        steps,
        tasks: run.tasks,
        habits: run.habits,
        reverted: run.reverted,
    })
}

/// `project`'s runs as clients see them, newest first.
pub fn listed(conn: &rusqlite::Connection, project: &ProjectId, limit: usize) -> crate::Result<Vec<Run>> {
    runs(conn, project, limit)?
        .into_iter()
        .map(|run| wire_run(conn, run))
        .collect()
}

/// `project`'s dreams for its hub's snapshot.
pub fn summary(conn: &rusqlite::Connection, project: &ProjectId) -> crate::Result<Dreams> {
    Ok(Dreams {
        config: config(conn, project)?,
        runs: listed(conn, project, wire::SHOWN)?,
        waiting: waiting(conn, project)?.count,
    })
}

// Inputs and coverage

/// How far `project`'s inputs have been dreamt over: the last journal revision id and inbox id.
pub fn coverage(conn: &rusqlite::Connection, project: &ProjectId) -> crate::Result<(i64, i64)> {
    Ok(conn
        .query_row(
            "SELECT journal, activity FROM dream_coverage WHERE project = ?1",
            [project.as_str()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?
        .unwrap_or((0, 0)))
}

/// [`coverage`], for checks.
#[doc(hidden)]
pub fn covered(core: &Core, project: &ProjectId) -> crate::Result<(i64, i64)> {
    coverage(core.conn(), project)
}

/// Inputs not yet dreamt over.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Waiting {
    pub count: u32,
    /// When the newest came in.
    pub last: Option<Millis>,
}

/// The journal's revisions an agent or person wrote (not a dream), and the inbox's events (not a
/// dream's own end), since `project`'s coverage.
/// The journal is the paths from `episodic/` up to `episodic0` (`0` follows `/`): a range the
/// revisions' index serves.
pub fn waiting(conn: &rusqlite::Connection, project: &ProjectId) -> crate::Result<Waiting> {
    let (journal, activity) = coverage(conn, project)?;
    let (a, a_last): (i64, Option<Millis>) = conn.query_row(
        "SELECT count(*), max(at) FROM memory_revisions
          WHERE project = ?1 AND id > ?2 AND path >= 'episodic/' AND path < 'episodic0' AND actor != 'dream'",
        params![project.as_str(), journal],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let (b, b_last): (i64, Option<Millis>) = conn.query_row(
        "SELECT count(*), max(at) FROM hub_inbox WHERE project = ?1 AND id > ?2 AND kind != 'dream_completed'",
        params![project.as_str(), activity],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(Waiting {
        count: count(a + b),
        last: a_last.max(b_last),
    })
}

/// One page of a run's inputs past its cursors, moving them on. For `dream_inputs`.
pub fn inputs(core: &Core, run: &Row, now: Millis) -> crate::Result<Value> {
    if chief::owns(core.conn(), &run.project)? {
        return chief::inputs(core, run, now);
    }
    input_page(core, run, now, wire::PAGE_JOURNAL, wire::PAGE_ACTIVITY)
}

fn input_page(
    core: &Core,
    run: &Row,
    now: Millis,
    journal_limit: usize,
    activity_limit: usize,
) -> crate::Result<Value> {
    let conn = core.conn();
    let project = &run.project;
    // The journal: revisions past the cursor, each path's new text against its revision before
    // the page (an append reads as what it added).
    let mut statement = conn.prepare_cached(
        "SELECT id, path, revision, text, at FROM memory_revisions
          WHERE project = ?1 AND id > ?2 AND path >= 'episodic/' AND path < 'episodic0' AND actor != 'dream'
          ORDER BY id LIMIT ?3",
    )?;
    let revisions: Vec<(i64, String, i64, String, Millis)> = statement
        .query_map(
            params![project.as_str(), run.journal_upto, journal_limit as i64],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )?
        .collect::<rusqlite::Result<_>>()?;
    let mut journal: Vec<Value> = Vec::new();
    let mut paths: Vec<&str> = Vec::new();
    for (_, path, ..) in &revisions {
        if !paths.contains(&path.as_str()) {
            paths.push(path);
        }
    }
    for path in paths {
        let of: Vec<&(i64, String, i64, String, Millis)> = revisions.iter().filter(|r| r.1 == path).collect();
        let (Some(first), Some(last)) = (of.first(), of.last()) else {
            continue;
        };
        let before: String = conn
            .query_row(
                "SELECT text FROM memory_revisions WHERE project = ?1 AND path = ?2 AND id < ?3
                  ORDER BY id DESC LIMIT 1",
                params![project.as_str(), path, first.0],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or_default();
        let text = last.3.strip_prefix(before.as_str()).unwrap_or(&last.3).trim();
        let mut text: String = text.chars().take(wire::MAX_ENTRY).collect();
        if last.3.chars().count() > wire::MAX_ENTRY {
            text.push_str(&format!("\n… cut: project_memory read path={path} for the rest."));
        }
        journal.push(json!({
            "path": path,
            "revisions": [first.2, last.2],
            "at": last.4,
            "text": text,
        }));
    }
    let mut statement = conn.prepare_cached(
        "SELECT id, kind, summary, detail, thread, at FROM hub_inbox
          WHERE project = ?1 AND id > ?2 AND kind != 'dream_completed' ORDER BY id LIMIT ?3",
    )?;
    let events: Vec<(i64, String, String, String, Option<String>, Millis)> = statement
        .query_map(
            params![project.as_str(), run.activity_upto, activity_limit as i64],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )?
        .collect::<rusqlite::Result<_>>()?;
    let activity: Vec<Value> = events
        .iter()
        .map(|(_, kind, summary, detail, thread, at)| {
            let summary: String = summary.chars().take(wire::MAX_SUMMARY).collect();
            let mut event = json!({ "kind": kind, "summary": summary, "at": at });
            if !detail.trim().is_empty() {
                event["detail"] = json!(detail.chars().take(500).collect::<String>());
            }
            if let Some(thread) = thread {
                event["thread"] = json!(thread);
            }
            event
        })
        .collect();
    // Count encoded bytes before committing either cursor. Long journals can fill
    // the MCP result even before drift is added. Retry with a smaller prefix so
    // the next page still includes every revision we left out.
    let size = serde_json::to_string_pretty(&(&journal, &activity))?.len();
    if size > ftll_protocol::tool::MAX_RESULT - 8192 && (journal_limit > 1 || activity_limit > 1) {
        return input_page(
            core,
            run,
            now,
            (journal_limit / 2).max(1),
            (activity_limit / 2).max(1),
        );
    }
    let more = revisions.len() == journal_limit || events.len() == activity_limit;
    let journal_upto = revisions.last().map_or(run.journal_upto, |r| r.0);
    let activity_upto = events.last().map_or(run.activity_upto, |e| e.0);
    let read = u32::try_from(revisions.len() + events.len()).unwrap_or(u32::MAX);
    conn.execute(
        "UPDATE dream_runs SET journal_upto = ?2, activity_upto = ?3, inputs = inputs + ?4, touched = ?5
          WHERE id = ?1",
        params![run.id as i64, journal_upto, activity_upto, read, now],
    )?;
    let note = if more {
        "More waits: call dream_inputs again."
    } else if journal.is_empty() && activity.is_empty() && run.inputs == 0 {
        "Nothing new since the last dream. Tighten what memory holds, or finish."
    } else {
        "That is everything new. Fold it into memory, then call dream_finish."
    };
    Ok(json!({
        "journal": journal,
        "activity": activity,
        "more": more,
        "note": note,
    }))
}

// Claiming

/// Starts a dream on `project` under `request`: the run it claimed (and `true`), or the one
/// `request` claimed before. Refused while another dream runs, or with the swarm off.
pub fn claim(
    core: &mut Core,
    project: &ProjectId,
    trigger: Trigger,
    request: &str,
    now: Millis,
) -> Result<(u64, bool), RpcError> {
    let conn = core.conn();
    let known: Option<i64> = conn
        .query_row("SELECT id FROM dream_runs WHERE request = ?1", [request], |r| {
            r.get(0)
        })
        .optional()
        .map_err(internal)?;
    if let Some(id) = known {
        return Ok((u64::try_from(id).unwrap_or_default(), false));
    }
    let settings = if chief::owns(conn, project).map_err(internal)? {
        crate::chief::guard::check(core, crate::chief::guard::Launch::Threads(1), now)
            .map_err(|e| RpcError::new(ErrorCode::Conflict, e))?;
        crate::captain::load(conn, &ftll_protocol::captain::CaptainId(crate::chief::ID.into()))
            .map_err(internal)?
            .map(|row| row.settings)
    } else {
        super::load(conn, project)
            .map_err(internal)?
            .filter(|h| h.enabled)
            .map(|h| h.settings)
    };
    let Some(settings) = settings else {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "This project's swarm is off. Start it to dream over its memory.",
        ));
    };
    if live(conn, project).map_err(internal)?.is_some() {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "A dream is running already. It ends by itself; wait for it.",
        ));
    }
    let config = config(conn, project).map_err(internal)?;
    let (journal, activity) = coverage(conn, project).map_err(internal)?;
    let machine = place(core, &settings, project).ok();
    let model = config.model.clone().or(settings.model);
    let cap_at = now + Millis::from(config.cap_minutes) * MINUTE;
    let (project_owned, request_owned) = (project.clone(), request.to_owned());
    let mut id = 0i64;
    core.write(Vec::new(), |tx| {
        tx.execute(
            "INSERT INTO dream_runs (project, trigger, state, request, machine, model, started, cap_at,
                                     touched, journal_upto, activity_upto)
             VALUES (?1, ?2, 'starting', ?3, ?4, ?5, ?6, ?7, ?6, ?8, ?9)",
            params![
                project_owned.as_str(),
                trigger.name(),
                request_owned,
                machine.as_ref().map(MachineId::as_str),
                model,
                now,
                cap_at,
                journal,
                activity
            ],
        )?;
        id = tx.last_insert_rowid();
        if chief::owns(tx, &project_owned)? {
            crate::chief::guard::reserve(
                tx,
                &RequestId(format!("chief/dream/{id}")),
                crate::chief::guard::Launch::Threads(1),
                now,
            )?;
        }
        Ok(())
    })
    .map_err(internal)?;
    tracing::info!(%project, run = id, trigger = trigger.name(), "a swarm started dreaming");
    core.hub_signal().bump();
    core.scheduler_signal().bump();
    Ok((u64::try_from(id).unwrap_or_default(), true))
}

fn place(core: &Core, settings: &Settings, project: &ProjectId) -> Result<MachineId, RpcError> {
    let on = match &settings.machine {
        Some(machine) => Place::Machine {
            machine: machine.clone(),
        },
        None => Place::Auto,
    };
    core.place(project, &on)
}

// The plan

/// One step of a dream for the scheduler's driver, which sends it through the router.
#[derive(Debug, Clone, PartialEq)]
pub enum Job {
    /// Make the run's worker thread.
    Create {
        run: u64,
        project: ProjectId,
        model: Option<String>,
        machine: MachineId,
    },
    /// Send the worker its brief.
    Brief {
        run: u64,
        thread: ThreadId,
        text: String,
    },
    /// Stop the worker's run: the dream ended without it.
    Stop { run: u64, thread: ThreadId, turn: RunId },
}

impl Job {
    /// The key one step of a run runs under at a time.
    pub fn key(&self) -> String {
        match self {
            Job::Create { run, .. } => format!("dream/{run}/create"),
            Job::Brief { run, .. } => format!("dream/{run}/brief"),
            Job::Stop { run, .. } => format!("dream/{run}/stop"),
        }
    }

    pub fn machine(&self) -> Option<&MachineId> {
        match self {
            Job::Create { machine, .. } => Some(machine),
            _ => None,
        }
    }

    /// Its command, under the request id made from its run, and how it is delivered.
    pub fn command(&self) -> (RequestId, Command, Delivery) {
        let request = RequestId(self.key());
        match self {
            Job::Create {
                project,
                model,
                machine,
                ..
            } => (
                request,
                Command::Placement(ftll_protocol::placement::Command::ThreadCreate {
                    project: project.clone(),
                    title: Some(TITLE.into()),
                    model: model.clone(),
                    workspace: Default::default(),
                    on: Place::Machine {
                        machine: machine.clone(),
                    },
                }),
                Delivery::Now,
            ),
            Job::Brief { thread, text, .. } => (
                request,
                Command::MessageSend {
                    thread: thread.clone(),
                    text: text.clone(),
                    attachments: Vec::new(),
                    delivery: ftll_protocol::composer::Delivery::Queue,
                },
                // A delivery queued on a disconnected satellite could outlive the dream.
                // The scheduler retries a live run with the same request id.
                Delivery::Now,
            ),
            Job::Stop { thread, turn, .. } => (
                request,
                Command::RunInterrupt {
                    thread: thread.clone(),
                    run: turn.clone(),
                },
                Delivery::Now,
            ),
        }
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Plan {
    pub jobs: Vec<Job>,
    /// When to plan again with nothing else happening.
    pub next: Option<Millis>,
    pub changed: bool,
}

impl Plan {
    pub(crate) fn at(&mut self, when: Millis) {
        self.next = Some(self.next.map_or(when, |next| next.min(when)));
    }
}

/// What to do now: every live run's next step, and any trigger that is due. Called by the
/// scheduler's driver with the core's clock, and by tests with their own.
pub fn plan(core: &mut Core, now: Millis) -> crate::Result<Plan> {
    let mut plan = Plan::default();
    let going: Vec<Row> = {
        let mut statement = core.conn().prepare_cached(&format!(
            "{ROW} WHERE state IN ('starting', 'running') ORDER BY id"
        ))?;
        let rows = statement.query_map([], row)?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for run in going {
        step(core, run, now, &mut plan)?;
    }
    stopped_workers(core, now, &mut plan)?;
    chief::schedule(core, now, &mut plan)?;
    for hub in super::rows(core.conn())?.into_iter().filter(|h| h.enabled) {
        if live(core.conn(), &hub.project)?.is_some() {
            continue;
        }
        trigger(core, &hub.project, now, &mut plan)?;
    }
    Ok(plan)
}

/// The latest `HH:MM` slot of `config`'s nightly time at or before `now`, and the next after it.
pub(crate) fn nightly_slots(config: &Config, now: Millis) -> (Option<Millis>, Option<Millis>) {
    let schedule = ftll_protocol::automation::Schedule::FixedTime {
        time: config.nightly_at.clone(),
        weekdays: Vec::new(),
        timezone: config
            .timezone
            .clone()
            .unwrap_or_else(|| crate::scheduler::local_zone().to_owned()),
    };
    // A local day may have 23 or 25 hours. A 24-hour lookback can pick
    // yesterday's slot even after today's has passed, or miss it entirely.
    let mut last = None;
    let mut next = crate::scheduler::schedule::next_after(&schedule, now, now - 2 * DAY);
    while let Some(at) = next.filter(|at| *at <= now) {
        last = Some(at);
        next = crate::scheduler::schedule::next_after(&schedule, now, at);
    }
    (last, next)
}

fn trigger(core: &mut Core, project: &ProjectId, now: Millis, plan: &mut Plan) -> crate::Result<()> {
    let conn = core.conn();
    let config = config(conn, project)?;
    if !config.idle && !config.nightly {
        return Ok(());
    }
    let waiting = waiting(conn, project)?;
    let last_started: Option<Millis> = conn.query_row(
        "SELECT max(started) FROM dream_runs WHERE project = ?1",
        [project.as_str()],
        |r| r.get(0),
    )?;
    if config.nightly {
        let (slot, next) = nightly_slots(&config, now);
        if let Some(slot) = slot
            && waiting.count > 0
            && last_started.is_none_or(|started| started < slot)
        {
            claimed(
                core,
                project,
                Trigger::Nightly,
                &format!("dream/nightly/{project}/{slot}"),
                now,
                plan,
            );
            return Ok(());
        }
        if let Some(next) = next {
            plan.at(next);
        }
    }
    if config.idle && waiting.count >= config.min_events {
        let quiet = Millis::from(config.idle_minutes) * MINUTE;
        let due = waiting
            .last
            .unwrap_or(now)
            .saturating_add(quiet)
            .max(last_started.map_or(Millis::MIN, |s| s.saturating_add(quiet)));
        if now >= due {
            let key = format!("dream/idle/{project}/{}", waiting.last.unwrap_or(now));
            claimed(core, project, Trigger::Idle, &key, now, plan);
        } else {
            plan.at(due);
        }
    }
    Ok(())
}

pub(crate) fn claimed(
    core: &mut Core,
    project: &ProjectId,
    trigger: Trigger,
    key: &str,
    now: Millis,
    plan: &mut Plan,
) {
    match claim(core, project, trigger, key, now) {
        Ok((_, true)) => {
            plan.changed = true;
            // Its first step in the next plan, at once.
            plan.at(now);
        }
        // This occasion had its dream already (it failed): the next input makes a new one.
        Ok((_, false)) => {}
        Err(error) => tracing::warn!(%project, %error, "a dream was due but couldn't start"),
    }
}

/// The brief a dream's worker gets.
pub fn brief(run: &Row, config: &Config) -> String {
    format!(
        "<ftll-dream run=\"{run}\">\n\
You are this swarm's dream worker. While the user is away you consolidate its long-term memory. You are \
read-only: you can't edit files or run commands, and you change memory only with ftll_project_memory. \
INSTRUCTIONS.md holds the user's rules, and you can't change it.\n\
1. Call ftll_project_memory with action `dream_inputs` until it says nothing more waits: the journal \
entries and the swarm's activity since the last dream. Its first page may list `drift`: memory files that \
cite missing paths or names. A `path::name` means the file or the name is missing. Check the journal and \
memory. Replace confirmed stale citations with their current paths and names, or remove them if the \
replacement is unknown. Remove the old paths and names entirely from editable memory, including any \
parenthetical history. The journal keeps that history. Keep anything unchecked.\n\
2. Read what memory holds now (`list`, then `read` MEMORY.md and the files under facts/ and topics/).\n\
3. Fold what you learned into facts/ and topics/, and keep MEMORY.md a lean index of them: add what is \
new, merge duplicates, and tighten or remove what no longer holds. Use `edit` or `write` with the \
`expected_revision` you read. Keep every open request's line (R-n) in MEMORY.md.\n\
4. Call `dream_finish` once, with a short `summary` of what you changed. In it you may propose up to {tasks} \
`tasks` (work the swarm should do) and {habits} `habits` (rules its agents should follow) for the user to \
accept. Propose only what the inputs support.\n\
You have {cap} minutes; at the cap the dream ends and keeps what you wrote. Never ask the user anything.\n\
</ftll-dream>",
        run = run.id,
        tasks = wire::MAX_TASKS,
        habits = wire::MAX_HABITS,
        cap = config.cap_minutes,
    )
}

/// The worker's running turn, if it has one.
fn running_turn(core: &Core, thread: &ThreadId) -> crate::Result<Option<RunId>> {
    let Some(store) = core.thread_store(thread)? else {
        return Ok(None);
    };
    Ok(store
        .conn()
        .query_row(
            "SELECT id FROM runs WHERE thread = ?1 AND status = 'running' ORDER BY rowid DESC LIMIT 1",
            [thread.as_str()],
            |r| Ok(RunId(r.get(0)?)),
        )
        .optional()?)
}

/// The status of the worker's last turn, once it ended.
fn last_turn(core: &Core, thread: &ThreadId) -> crate::Result<Option<String>> {
    let Some(store) = core.thread_store(thread)? else {
        return Ok(None);
    };
    Ok(store
        .conn()
        .query_row(
            "SELECT status FROM runs WHERE thread = ?1 ORDER BY rowid DESC LIMIT 1",
            [thread.as_str()],
            |r| r.get(0),
        )
        .optional()?)
}

/// What the worker's waiting approval asks to do, if one waits.
fn asked(core: &Core, thread: &ThreadId) -> crate::Result<Option<String>> {
    let Some(store) = core.thread_store(thread)? else {
        return Ok(None);
    };
    let Some(snapshot) = store.thread_snapshot(thread)? else {
        return Ok(None);
    };
    Ok(snapshot.items.into_iter().rev().find_map(|item| match item.body {
        ftll_protocol::TurnItemBody::ApprovalRequest { action, .. }
            if item.status == ftll_protocol::ItemStatus::Running =>
        {
            Some(action)
        }
        _ => None,
    }))
}

/// Whether `run` wrote anything.
fn wrote(conn: &rusqlite::Connection, run: u64) -> crate::Result<bool> {
    let n: i64 = conn.query_row(
        "SELECT count(*) FROM dream_steps WHERE run = ?1",
        [run as i64],
        |r| r.get(0),
    )?;
    Ok(n > 0)
}

fn step(core: &mut Core, run: Row, now: Millis, plan: &mut Plan) -> crate::Result<()> {
    let config = config(core.conn(), &run.project)?;
    if chief::owns(core.conn(), &run.project)? && crate::chief::guard::paused(core.conn())?.is_some() {
        stop_and_end(core, &run, RunState::Partial, "Construct paused.", now, plan)?;
        return Ok(());
    }
    // The cap: what it wrote is kept, and its worker is stopped.
    if now >= run.cap_at {
        let message = format!(
            "It ran past its {}-minute cap. What it wrote is kept.",
            config.cap_minutes
        );
        stop_and_end(core, &run, RunState::Partial, &message, now, plan)?;
        return Ok(());
    }
    plan.at(run.cap_at);
    let Some(thread) = run.thread.clone() else {
        // Its worker isn't made yet: on the machine chosen, or one chosen now.
        let machine = match run.machine.clone() {
            Some(machine) => Some(machine),
            None => {
                let hub = super::load(core.conn(), &run.project)?;
                let settings = hub.map(|h| h.settings).unwrap_or_default();
                match place(core, &settings, &run.project) {
                    Ok(machine) => {
                        core.conn().execute(
                            "UPDATE dream_runs SET machine = ?2 WHERE id = ?1",
                            params![run.id as i64, machine.as_str()],
                        )?;
                        Some(machine)
                    }
                    Err(_) => None,
                }
            }
        };
        match machine {
            Some(machine) => plan.jobs.push(Job::Create {
                run: run.id,
                project: run.project.clone(),
                model: run.model.clone(),
                machine,
            }),
            None if now - run.started >= START_MS => {
                end(
                    core,
                    &run,
                    RunState::Failed,
                    "No machine with this project's checkout came online to dream on.",
                    now,
                )?;
                plan.changed = true;
            }
            None => plan.at(run.started + START_MS),
        }
        return Ok(());
    };
    if core.thread_log(&thread).is_none() && run.sent {
        end(
            core,
            &run,
            RunState::Failed,
            "Its worker thread was deleted.",
            now,
        )?;
        plan.changed = true;
        return Ok(());
    }
    if !run.sent {
        plan.jobs.push(Job::Brief {
            run: run.id,
            thread,
            text: if chief::owns(core.conn(), &run.project)? {
                format!("<ftll-dream run=\"{}\">\n{}\n</ftll-dream>", run.id, chief::BRIEF)
            } else {
                brief(&run, &config)
            },
        });
        return Ok(());
    }
    // Asking the user anything: a dream never waits on a person.
    let status = super::mirrored(core, &thread).map(|t| t.status);
    if matches!(
        status,
        Some(ThreadStatus::NeedsApproval | ThreadStatus::NeedsInput)
    ) {
        let message = match asked(core, &thread)? {
            Some(action) => {
                format!("It asked to use {action}, and a dream never waits on you. What it wrote is kept.")
            }
            None => "It asked you something, and a dream never waits on you. What it wrote is kept.".into(),
        };
        tracing::info!(project = %run.project, run = run.id, %message, "a dream's worker asked the user");
        stop_and_end(core, &run, RunState::Partial, &message, now, plan)?;
        return Ok(());
    }
    // Stopped without finishing: its turn ended and it has been quiet since.
    let busy = super::busy(core, &thread)?;
    let turns = super::turns(core, &thread)?;
    if !busy && turns > 0 {
        let quiet_until = run.touched + QUIET_MS;
        if now >= quiet_until {
            let failed = last_turn(core, &thread)?.is_some_and(|s| s == "failed");
            let any = wrote(core.conn(), run.id)?;
            let (state, message) = match (failed, any) {
                (true, false) => (RunState::Failed, "Its worker failed before it changed anything."),
                (true, true) => (
                    RunState::Partial,
                    "Its worker failed before it finished. What it wrote is kept.",
                ),
                (false, _) => (
                    RunState::Partial,
                    "It stopped before it finished. What it wrote is kept.",
                ),
            };
            end(core, &run, state, message, now)?;
            plan.changed = true;
        } else {
            plan.at(quiet_until);
        }
    }
    Ok(())
}

enum Ending<'a> {
    Stopped,
    Message(&'a str),
    Summary(&'a str),
}

/// Stop the run the person saw, even if their click arrives after a new one started.
pub fn stop(core: &mut Core, project: &ProjectId, id: u64, now: Millis) -> Result<(), RpcError> {
    let run = load(core.conn(), id)
        .map_err(internal)?
        .filter(|r| &r.project == project)
        .ok_or_else(|| RpcError::new(ErrorCode::NotFound, "No such dream in this project."))?;
    if run.state.live() {
        end_with(core, &run, RunState::Partial, Ending::Stopped, &[], now).map_err(internal)?;
        core.scheduler_signal().bump();
    }
    Ok(())
}

/// Match the brief in the mirror. Stop can beat the reply, and other messages in this
/// thread belong to the user. The first copy of the brief identifies the dream's turn.
fn stopped_workers(core: &Core, now: Millis, plan: &mut Plan) -> crate::Result<()> {
    let mut query = core
        .conn()
        .prepare_cached("SELECT run, thread, at FROM dream_stops")?;
    let stops = query
        .query_map([], |r| {
            Ok((r.get::<_, u64>(0)?, ThreadId(r.get(1)?), r.get::<_, Millis>(2)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (run, thread, at) in stops {
        let brief = if let Some(store) = core.thread_store(&thread)? {
            store
                .conn()
                .query_row(
                    "SELECT r.id, r.status FROM items i JOIN runs r ON r.id = i.run AND r.thread = i.thread
                     WHERE i.thread = ?1 AND json_extract(i.json, '$.body.type') = 'user_message'
                     AND instr(json_extract(i.json, '$.body.text'), ?2) = 1 ORDER BY i.ordinal LIMIT 1",
                    params![thread.as_str(), format!("<ftll-dream run=\"{run}\">\n")],
                    |r| Ok((RunId(r.get(0)?), r.get::<_, String>(1)?)),
                )
                .optional()?
        } else {
            None
        };
        match brief {
            Some((turn, status)) if status == "running" => {
                plan.jobs.push(Job::Stop { run, thread, turn });
            }
            None if now < at.saturating_add(DAY) => plan.at(at.saturating_add(DAY)),
            _ => {
                core.conn()
                    .execute("DELETE FROM dream_stops WHERE run = ?1", [run])?;
            }
        }
    }
    Ok(())
}

fn stop_and_end(
    core: &mut Core,
    run: &Row,
    state: RunState,
    message: &str,
    now: Millis,
    plan: &mut Plan,
) -> crate::Result<()> {
    if let Some(thread) = &run.thread
        && let Some(turn) = running_turn(core, thread)?
    {
        plan.jobs.push(Job::Stop {
            run: run.id,
            thread: thread.clone(),
            turn,
        });
    }
    end(core, run, state, message, now)?;
    plan.changed = true;
    Ok(())
}

/// Ends `run` as `state`. A finished or partial run moves its swarm's coverage to what it read,
/// and tells the swarm's orchestrator. Changes nothing on a run already ended.
pub fn end(core: &mut Core, run: &Row, state: RunState, message: &str, now: Millis) -> crate::Result<bool> {
    end_with(core, run, state, Ending::Message(message), &[], now)
}

fn end_with(
    core: &mut Core,
    run: &Row,
    state: RunState,
    ending: Ending<'_>,
    proposals: &[(&str, &str)],
    now: Millis,
) -> crate::Result<bool> {
    let kept = matches!(state, RunState::Finished | RunState::Partial);
    let (project, id) = (run.project.clone(), run.id);
    let (message, summary) = match ending {
        Ending::Stopped => (
            Some("You stopped this dream. Its saved changes are still here.".to_owned()),
            None,
        ),
        Ending::Message(message) => (Some(message.to_owned()), None),
        Ending::Summary(summary) => (None, Some(summary.to_owned())),
    };
    // What the orchestrator hears.
    let revised: i64 = core.conn().query_row(
        "SELECT count(*) FROM dream_steps WHERE run = ?1",
        [id as i64],
        |r| r.get(0),
    )?;
    let fresh = load(core.conn(), id)?;
    let tasks = fresh.as_ref().map(|r| r.tasks.len()).unwrap_or_default();
    let habits = fresh.as_ref().map(|r| r.habits.len()).unwrap_or_default();
    let said = format!(
        "A dream ended {}: {revised} memory file{} revised, {tasks} task{} and {habits} habit{} proposed.",
        state.name(),
        if revised == 1 { "" } else { "s" },
        if tasks == 1 { "" } else { "s" },
        if habits == 1 { "" } else { "s" },
    );
    let detail = summary.clone().or(message.clone()).unwrap_or_default();
    let thread = run.thread.clone();
    let machine = run.machine.clone();
    let mut changed = false;
    core.write(Vec::new(), |tx| {
        let n = tx.execute(
            "UPDATE dream_runs SET state = ?2, message = coalesce(?3, message), summary = coalesce(?4, summary),
                                   ended = ?5, reading = NULL
              WHERE id = ?1 AND state IN ('starting', 'running')",
            params![id as i64, state.name(), message, summary, now],
        )?;
        if n == 0 {
            return Ok(());
        }
        changed = true;
        if matches!(ending, Ending::Stopped) && let Some(thread) = &thread {
            tx.execute("INSERT INTO dream_stops (run, thread, at) VALUES (?1, ?2, ?3)",
                params![id, thread.as_str(), now])?;
        }
        let commander = chief::owns(tx, &project)?;
        if commander {
            let request = RequestId(format!("chief/dream/{id}"));
            if thread.is_none() || !run.sent {
                tx.execute("UPDATE chief_reservations SET released = 1 WHERE request = ?1", [request.as_str()])?;
            }
            crate::chief::guard::audit(tx, &request, "chief.dream", Some(&detail), state.name(), now)?;
        }
        if kept {
            let (journal, activity): (i64, i64) = tx.query_row(
                "SELECT journal_upto, activity_upto FROM dream_runs WHERE id = ?1",
                [id as i64],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            tx.execute(
                "INSERT INTO dream_coverage (project, journal, activity, at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (project) DO UPDATE SET journal = max(journal, excluded.journal),
                   activity = max(activity, excluded.activity), at = excluded.at",
                params![project.as_str(), journal, activity, now],
            )?;
            if commander {
                for (path, text) in proposals {
                    tx.execute("INSERT OR IGNORE INTO chief_proposals (run,path,text) VALUES (?1,?2,?3)",
                        params![id, path, text])?;
                }
                let captain = ftll_protocol::captain::CaptainId(crate::chief::ID.into());
                crate::captain::inbox::insert(tx, &captain, InboxKind::DreamCompleted,
                    thread.as_ref(), machine.as_ref(), "Construct’s dream ended", &detail, &format!("dream:{id}"), now)?;
                return Ok(());
            }
            super::inbox::insert(
                tx,
                &project,
                InboxKind::DreamCompleted,
                thread.as_ref(),
                machine.as_ref(),
                &said,
                &detail,
                &format!("dream:{id}"),
                now,
            )?;
        }
        Ok(())
    })?;
    if changed {
        tracing::info!(project = %run.project, run = id, state = state.name(), "a dream ended");
        core.hub_signal().bump();
        core.queue_signal().bump();
    }
    Ok(changed)
}

// What each step came to

/// Records the worker made for `run`.
pub fn created(
    core: &mut Core,
    run: u64,
    outcome: Result<Reply, RpcError>,
    online: bool,
    now: Millis,
) -> crate::Result<bool> {
    let Some(found) = load(core.conn(), run)? else {
        return Ok(true);
    };
    if found.state != RunState::Starting || found.thread.is_some() {
        return Ok(true);
    }
    match outcome {
        Ok(Reply::Thread { thread }) => {
            if chief::owns(core.conn(), &found.project)? {
                crate::chief::guard::reserved_for(
                    core.conn(),
                    &RequestId(format!("chief/dream/{run}")),
                    &thread.id,
                )?;
            }
            core.conn().execute(
                "UPDATE dream_runs SET thread = ?2, touched = ?3 WHERE id = ?1 AND thread IS NULL",
                params![run as i64, thread.id.as_str(), now],
            )?;
            core.hub_signal().bump();
            Ok(true)
        }
        Ok(_) => Ok(false),
        Err(error) if error.code == ErrorCode::Unreachable && !online => {
            // Placed again next time, on a machine that is online if one holds the project.
            core.conn().execute(
                "UPDATE dream_runs SET machine = NULL WHERE id = ?1 AND thread IS NULL",
                [run as i64],
            )?;
            Ok(false)
        }
        Err(error) if matches!(error.code, ErrorCode::Unreachable | ErrorCode::Internal) => Ok(false),
        Err(error) => {
            end(
                core,
                &found,
                RunState::Failed,
                &format!("Its worker couldn't be made: {}", error.message),
                now,
            )?;
            Ok(true)
        }
    }
}

/// Records the brief sent to `run`'s worker: the dream is running.
pub fn briefed(
    core: &mut Core,
    run: u64,
    outcome: Result<Reply, RpcError>,
    now: Millis,
) -> crate::Result<bool> {
    match outcome {
        Ok(_) => {
            core.conn().execute(
                "UPDATE dream_runs SET sent = 1, state = 'running', touched = ?2
                  WHERE id = ?1 AND state = 'starting'",
                params![run as i64, now],
            )?;
            core.hub_signal().bump();
            Ok(true)
        }
        Err(error) if error.code == ErrorCode::Conflict => {
            // The thread is busy: the brief was queued for its turn's end before, or will be.
            Ok(false)
        }
        Err(_) => Ok(false),
    }
}

// The worker's own calls

/// The live run `thread` works for on `project`, or why it may not act for one.
pub fn open_run(core: &Core, project: &ProjectId, thread: &ThreadId) -> Result<Row, Refused> {
    let found = worker(core.conn(), thread)?.filter(|run| &run.project == project);
    let Some(run) = found else {
        return Err(Refused {
            code: ErrorCode::Forbidden,
            message: "dream_inputs and dream_finish are for a swarm's dream worker only.".into(),
        });
    };
    if !run.state.live() {
        return Err(Refused {
            code: ErrorCode::Conflict,
            message: format!(
                "This dream has ended ({}); nothing more it does is kept.",
                run.state.name()
            ),
        });
    }
    Ok(run)
}

/// Whether a dream's worker may make `change`, and if so on what path.
pub fn may_change(change: &memory::Change) -> Result<Option<&str>, Refused> {
    let path = match change {
        memory::Change::Append { path, .. }
        | memory::Change::Edit { path, .. }
        | memory::Change::Write { path, .. }
        | memory::Change::Revert { path, .. } => path.as_str(),
        _ => {
            return Err(Refused {
                code: ErrorCode::Forbidden,
                message:
                    "A dream proposes habits with dream_finish, and leaves requests and habits to the user."
                        .into(),
            });
        }
    };
    match memory_wire::check_path(path) {
        // Its own refusal, the same as any agent's.
        Ok(Section::Rules) | Err(_) => Ok(Some(path)),
        Ok(Section::Journal) => Err(Refused {
            code: ErrorCode::Forbidden,
            message: "The journal is what a dream reads; fold what it says into facts/ or topics/.".into(),
        }),
        Ok(_) => Ok(Some(path)),
    }
}

/// A memory change by `run`'s worker, signed by it: refused unless a dream may make it, and noted
/// on the run when it wrote.
pub fn write(
    core: &Core,
    run: &Row,
    signed: &Signed<'_>,
    change: memory::Change,
) -> Result<memory::Outcome, Refused> {
    let path = may_change(&change)?.map(str::to_owned);
    let before = match &path {
        Some(path) => memory::read(core.conn(), &run.project, path, None)
            .map(|(revision, _)| revision)
            .unwrap_or_default(),
        None => 0,
    };
    let outcome = memory::apply(core, signed, change)?;
    if let memory::Outcome::Written { path, revision } = &outcome
        && *revision > before
    {
        wrote_file(core, run, path, before, *revision, signed.now)?;
    }
    Ok(outcome)
}

/// Notes that `run`'s worker wrote `path` from revision `before` up to `revision`.
fn wrote_file(
    core: &Core,
    run: &Row,
    path: &str,
    before: u64,
    revision: u64,
    now: Millis,
) -> crate::Result<()> {
    core.conn().execute(
        "INSERT INTO dream_steps (run, path, before, after, writes, at) VALUES (?1, ?2, ?3, ?4, 1, ?5)
         ON CONFLICT (run, path) DO UPDATE SET after = max(after, excluded.after), writes = writes + 1",
        params![run.id as i64, path, before as i64, revision as i64, now],
    )?;
    core.conn().execute(
        "UPDATE dream_runs SET touched = ?2, reading = CASE WHEN reading = ?3 THEN NULL ELSE reading END
          WHERE id = ?1",
        params![run.id as i64, now, path],
    )?;
    Ok(())
}

/// Notes that `run`'s worker is reading `path` (`None`: something else, a list or a search).
pub fn reading(core: &Core, run: &Row, path: Option<&str>, now: Millis) -> crate::Result<()> {
    match path {
        Some(path) => core.conn().execute(
            "UPDATE dream_runs SET touched = ?2, reading = ?3 WHERE id = ?1",
            params![run.id as i64, now, path],
        )?,
        None => core.conn().execute(
            "UPDATE dream_runs SET touched = ?2 WHERE id = ?1",
            params![run.id as i64, now],
        )?,
    };
    Ok(())
}

/// What `dream_finish` proposes.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Deserialize)]
pub struct Finish {
    pub summary: String,
    #[serde(default)]
    pub tasks: Vec<FinishTask>,
    #[serde(default)]
    pub habits: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct FinishTask {
    pub title: String,
    #[serde(default)]
    pub body: String,
}

/// Ends `run` as finished: its proposals onto the Board (labelled `dream`) and into habits on
/// probation, each under a request id made from the run so a retried finish lands them once.
pub fn finish(core: &mut Core, run: &Row, finish: Finish, now: Millis) -> Result<Value, Refused> {
    let summary = finish.summary.trim();
    if summary.is_empty() || summary.chars().count() > wire::MAX_SUMMARY {
        return Err(Refused {
            code: ErrorCode::BadRequest,
            message: format!("`summary` is 1 to {} characters.", wire::MAX_SUMMARY),
        });
    }
    if finish.tasks.len() > wire::MAX_TASKS || finish.habits.len() > wire::MAX_HABITS {
        return Err(Refused {
            code: ErrorCode::BadRequest,
            message: format!(
                "A dream proposes at most {} tasks and {} habits.",
                wire::MAX_TASKS,
                wire::MAX_HABITS
            ),
        });
    }
    for task in &finish.tasks {
        let title = task.title.trim();
        if title.is_empty() || title.len() > wire::MAX_TASK_TITLE || task.body.len() > wire::MAX_TASK_BODY {
            return Err(Refused {
                code: ErrorCode::BadRequest,
                message: format!(
                    "A task has a title of 1 to {} bytes and a body of at most {}.",
                    wire::MAX_TASK_TITLE,
                    wire::MAX_TASK_BODY
                ),
            });
        }
    }
    let Some(thread) = run.thread.clone() else {
        return Err(Refused {
            code: ErrorCode::Conflict,
            message: "This dream has no worker yet.".into(),
        });
    };
    if chief::owns(core.conn(), &run.project)? {
        if !finish.tasks.is_empty() {
            return Err(Refused {
                code: ErrorCode::BadRequest,
                message: "Construct dreams propose profile changes and standing orders only.".into(),
            });
        }
        let proposals = chief::proposals(&finish.habits)?;
        end_with(
            core,
            run,
            RunState::Finished,
            Ending::Summary(summary),
            &proposals,
            now,
        )?;
        return Ok(json!({"run":run.id, "state":"finished", "proposed":proposals.len()}));
    }
    let machine = run.machine.clone().unwrap_or_else(|| MachineId(String::new()));
    let who = super::board::Who::Agent {
        thread: thread.clone(),
        machine,
        title: TITLE.into(),
    };
    let mut tasks = Vec::new();
    let mut notes = Vec::new();
    for (i, task) in finish.tasks.iter().enumerate() {
        let op = super::board::Op::Create {
            title: task.title.trim().to_owned(),
            body: task.body.trim().to_owned(),
            priority: None,
            labels: vec!["dream".into()],
            depends_on: Vec::new(),
            artifacts: Vec::new(),
        };
        let request = RequestId(format!("dream/{}/task/{i}", run.id));
        match super::board::apply(core, &request, &who, &run.project, op) {
            Ok(outcome) => {
                if let Some(task) = outcome.task {
                    tasks.push(ProposedTask {
                        seq: task.seq,
                        title: task.title,
                    });
                }
            }
            Err(error) => notes.push(format!("task {}: {}", i + 1, error.message)),
        }
    }
    let mut habits = Vec::new();
    for (i, text) in finish.habits.iter().enumerate() {
        let request = format!("dream/{}/habit/{i}", run.id);
        let signed = Signed {
            project: &run.project,
            actor: Actor::Dream,
            thread: Some(&thread),
            request: &request,
            now,
        };
        match memory::apply(core, &signed, memory::Change::ProposeHabit { text: text.clone() }) {
            Ok(memory::Outcome::Habit { habit, .. }) => habits.push(ProposedHabit {
                id: habit,
                text: text.trim().to_owned(),
            }),
            Ok(_) => {}
            Err(error) => notes.push(format!("habit {}: {}", i + 1, error.message)),
        }
    }
    let (tasks_json, habits_json) = (
        serde_json::to_string(&tasks).map_err(crate::Error::from)?,
        serde_json::to_string(&habits).map_err(crate::Error::from)?,
    );
    core.conn().execute(
        "UPDATE dream_runs SET tasks = ?2, habits = ?3 WHERE id = ?1 AND state IN ('starting', 'running')",
        params![run.id as i64, tasks_json, habits_json],
    )?;
    end_with(core, run, RunState::Finished, Ending::Summary(summary), &[], now)?;
    Ok(json!({
        "run": run.id,
        "state": "finished",
        "tasks": tasks.iter().map(|t| format!("#{}", t.seq)).collect::<Vec<_>>(),
        "habits": habits.iter().map(|h| h.id).collect::<Vec<_>>(),
        "refused": notes,
        "note": "The dream is over. Its proposals wait for the user in the Inbox.",
    }))
}

// Revert

/// The note on every revision a run's revert makes.
pub fn revert_note(run: u64) -> String {
    format!("revert dream {run}")
}

/// Puts every file `run` wrote back to the revision before its first write, as the user under
/// `request`. All or nothing: when any file changed after the run's last write to it, nothing is
/// reverted and the refusal names each. A revert interrupted part way (a crash) is finished by
/// the same command again: a file whose revision after the run's is this revert's is done.
pub fn revert(
    core: &mut Core,
    project: &ProjectId,
    run: u64,
    request: &str,
    now: Millis,
) -> Result<Vec<(String, u64)>, RpcError> {
    let found = load(core.conn(), run)
        .map_err(internal)?
        .filter(|r| &r.project == project)
        .ok_or_else(|| RpcError::new(ErrorCode::NotFound, format!("There is no dream {run} here.")))?;
    if found.state.live() {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "This dream is still running. Revert it once it ends.",
        ));
    }
    let Some(thread) = found.thread.clone() else {
        return Ok(Vec::new());
    };
    let conn = core.conn();
    let mut statement = conn
        .prepare(
            "SELECT path, min(revision), max(revision) FROM memory_revisions
              WHERE project = ?1 AND thread = ?2 AND actor = 'dream' GROUP BY path ORDER BY min(id)",
        )
        .map_err(internal)?;
    let edits: Vec<(String, u64, u64)> = statement
        .query_map(params![project.as_str(), thread.as_str()], |r| {
            Ok((
                r.get::<_, String>(0)?,
                u64::try_from(r.get::<_, i64>(1)?).unwrap_or_default(),
                u64::try_from(r.get::<_, i64>(2)?).unwrap_or_default(),
            ))
        })
        .map_err(internal)?
        .collect::<rusqlite::Result<_>>()
        .map_err(internal)?;
    drop(statement);
    let note = revert_note(run);
    let mut todo = Vec::new();
    let mut done = Vec::new();
    let mut newer = Vec::new();
    for (path, first, last) in edits {
        let history = memory::history(conn, project, &path).map_err(RpcError::from)?;
        let current = history.first().map_or(0, |r| r.revision);
        if current == last {
            todo.push((path, first - 1, last));
            continue;
        }
        // The revision after the run's last: this revert's own, when an earlier try got this far.
        let next = history.iter().find(|r| r.revision == last + 1);
        if next.is_some_and(|r| r.note == note && r.actor == Actor::User) && current == last + 1 {
            done.push((path, current));
            continue;
        }
        let by = history.first().map_or("someone", |r| match r.actor {
            Actor::User => "you",
            Actor::Pm | Actor::Captain => "the orchestrator",
            Actor::Worker => "an agent",
            Actor::Errand => "an errand",
            Actor::Dream => "a later dream",
            Actor::System => "FTLL",
        });
        newer.push(format!("`{path}` (revision {current}, by {by})"));
    }
    if !newer.is_empty() {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            format!(
                "Not reverted: {} changed after this dream. Revert {} from {} history instead, or keep the dream.",
                newer.join(", "),
                if newer.len() == 1 {
                    "that file"
                } else {
                    "those files"
                },
                if newer.len() == 1 { "its" } else { "their" },
            ),
        ));
    }
    for (path, to, last) in todo {
        let request = format!("{request}/{path}");
        let signed = Signed {
            project,
            actor: Actor::User,
            thread: None,
            request: &request,
            now,
        };
        let outcome =
            memory::put_back(core, &signed, &path, to, last, note.clone()).map_err(RpcError::from)?;
        if let memory::Outcome::Written { path, revision } = outcome {
            done.push((path, revision));
        }
    }
    core.write(Vec::new(), |tx| {
        tx.execute(
            "UPDATE dream_runs SET state = 'reverted', reverted = ?2 WHERE id = ?1 AND state != 'reverted'",
            params![run as i64, now],
        )?;
        if chief::owns(tx, project)? {
            tx.execute(
                "UPDATE chief_proposals SET decision = 'reverted' WHERE run = ?1 AND decision IS NULL",
                [run],
            )?;
            crate::chief::guard::audit(
                tx,
                &RequestId(request.to_owned()),
                "chief.dream",
                None,
                "reverted",
                now,
            )?;
        }
        Ok(())
    })
    .map_err(internal)?;
    core.hub_signal().bump();
    Ok(done)
}

// Seams for tests

/// Every run as its row, for checks.
#[doc(hidden)]
pub fn audit(core: &Core) -> crate::Result<Vec<Row>> {
    let mut statement = core.conn().prepare(&format!("{ROW} ORDER BY id"))?;
    let rows = statement.query_map([], row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
