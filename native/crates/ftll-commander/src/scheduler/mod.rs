//! Automations: the commander's one scheduler (`docs/COMMANDER.md` §3.6). Agents are told to use
//! it, never cron or the OS.
//!
//! - [`schedule`]: when a schedule fires next and how it reads, on the tz database.
//! - [`fire`]: the plan. Due schedules and matching events become **fires**: durable jobs, each
//!   claimed in SQLite under an idempotency key before anything is sent, and carried out under
//!   request ids made from that key, so a crash mid-fire sends the same ids again and the
//!   satellite's receipts make a thread start once. A schedule missed while the commander was down
//!   fires once when it is back, never a burst.
//! - [`hook`]: webhooks, `POST /hooks/<id>` on the commander's own port, from this machine, the
//!   LAN, with the automation's secret.
//! - [`tool`]: `schedule_timer`, `list_timers` and `cancel_timer`, the follow-ups an agent sets
//!   for itself through `project_hub`.
//!
//! Like the hub, every decision is a plain function of the core and a clock ([`fire::plan`] and
//! the records after each step), which the driver ([`run`]) calls with the core's clock and the
//! simulation calls with its own. Clients follow every automation with `subscribe_automations`
//! and change them with `automation.*` commands.

pub mod fire;
pub mod hook;
pub mod schedule;
pub mod tool;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

use ftll_link::{IncomingRequest, Link, Payload};
use ftll_protocol::automation::{
    self as auto, Action, Automation, AutomationId, Automations, Draft, Ending, Fire, FireState, Schedule,
    Trigger,
};
use ftll_protocol::placement::Place;
use ftll_protocol::{
    ErrorCode, Millis, Notification, ProjectId, Reply, RequestId, RpcError, StreamItem, ThreadId,
};
use ftll_store::Subject;
use rusqlite::{OptionalExtension, params};
use sha2::Digest;

use crate::core::Core;
use crate::hub::Signal;
use crate::server::Commander;

pub use fire::{Job, Plan};

/// The scheduler's tables, migrated after the commander's own. A step on main never changes.
pub const SCHEDULER: Subject = Subject {
    name: "scheduler",
    steps: &[
        // 1: automations, with the next time a schedule fires and a webhook's sealed secret; every
        // fire, a durable job under its idempotency key (the action as it was, where it is placed,
        // whether a step may have landed, what came of it); and how far each mirror has been read for event triggers.
        "
    CREATE TABLE automations (
        id TEXT PRIMARY KEY,
        project TEXT NOT NULL,
        name TEXT NOT NULL,
        kind TEXT NOT NULL,
        trigger TEXT NOT NULL,
        action TEXT NOT NULL,
        paused INTEGER NOT NULL DEFAULT 0,
        owner TEXT,
        cancel_on TEXT,
        secret BLOB,
        next_at INTEGER,
        created INTEGER NOT NULL,
        updated INTEGER NOT NULL
    );
    CREATE INDEX automations_by_project ON automations (project, created);
    CREATE INDEX automations_due ON automations (next_at) WHERE next_at IS NOT NULL;
    CREATE INDEX automations_by_kind ON automations (kind, project);
    CREATE INDEX automations_cancel ON automations (cancel_on) WHERE cancel_on IS NOT NULL;
    CREATE TABLE automation_fires (
        key TEXT PRIMARY KEY,
        automation TEXT NOT NULL,
        project TEXT NOT NULL,
        at INTEGER NOT NULL,
        reason TEXT NOT NULL,
        context TEXT NOT NULL DEFAULT '',
        action TEXT NOT NULL,
        state TEXT NOT NULL,
        attempt INTEGER NOT NULL DEFAULT 0,
        sent INTEGER NOT NULL DEFAULT 0,
        machine TEXT,
        thread TEXT,
        message TEXT NOT NULL DEFAULT '',
        done_at INTEGER
    );
    CREATE INDEX automation_fires_by_automation ON automation_fires (automation, at);
    CREATE INDEX automation_fires_by_age ON automation_fires (at);
    CREATE INDEX automation_fires_pending ON automation_fires (state) WHERE state = 'pending';
    CREATE INDEX automation_fires_by_thread ON automation_fires (thread) WHERE thread IS NOT NULL;
    CREATE TABLE automation_feeds (log TEXT PRIMARY KEY, fed INTEGER NOT NULL);
    ",
    ],
    legacy: &[],
};

/// How long the driver leaves a step that failed before trying it again.
const BACKOFF: Duration = Duration::from_secs(5);
/// How long the driver sleeps with nothing due, as a heartbeat.
const IDLE: Duration = Duration::from_secs(30);
/// How often a subscriber's automations are read again with no signal, as a safety net.
const RECHECK: Duration = Duration::from_secs(30);

/// The commander's own time zone, read once.
pub fn local_zone() -> &'static str {
    static ZONE: OnceLock<String> = OnceLock::new();
    ZONE.get_or_init(schedule::local_zone)
}

/// One row of `automations`.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: AutomationId,
    pub project: ProjectId,
    pub name: String,
    pub trigger: Trigger,
    pub action: Action,
    pub paused: bool,
    pub owner: Option<ThreadId>,
    pub cancel_on: Option<String>,
    pub has_secret: bool,
    pub next_at: Option<Millis>,
    pub created: Millis,
}

impl Row {
    pub fn schedule(&self) -> Option<&Schedule> {
        match &self.trigger {
            Trigger::Schedule { schedule } => Some(schedule),
            _ => None,
        }
    }
}

/// A trigger's kind, kept in its own column so the feed finds event triggers by index.
pub fn kind(trigger: &Trigger) -> &'static str {
    match trigger {
        Trigger::Schedule { .. } => "schedule",
        Trigger::ThreadFinished { .. } => "thread_finished",
        Trigger::PrChanged { .. } => "pr_changed",
        Trigger::Webhook => "webhook",
        Trigger::TaskChanged { .. } => "task_changed",
        // Issues agents file (I1)
        Trigger::IssueFiled => "issue_filed",
    }
}

const ROW: &str = "SELECT id, project, name, trigger, action, paused, owner, cancel_on, secret IS NOT NULL, \
                   next_at, created FROM automations";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Row> {
    let json = |at: usize| -> rusqlite::Result<String> { r.get(at) };
    let bad = |e: serde_json::Error| rusqlite::Error::ToSqlConversionFailure(Box::new(e));
    Ok(Row {
        id: AutomationId(r.get(0)?),
        project: ProjectId(r.get(1)?),
        name: r.get(2)?,
        trigger: serde_json::from_str(&json(3)?).map_err(RpcError::bad_request)?,
        action: serde_json::from_str(&json(4)?).map_err(RpcError::bad_request)?,
        paused: r.get::<_, i64>(5)? != 0,
        owner: r.get::<_, Option<String>>(6)?.map(ThreadId),
        cancel_on: r.get(7)?,
        has_secret: r.get(8)?,
        next_at: r.get(9)?,
        created: r.get(10)?,
    })
}

/// Every automation, by project then age.
pub fn rows(conn: &rusqlite::Connection) -> crate::Result<Vec<Row>> {
    let mut statement = conn.prepare(&format!("{ROW} ORDER BY project, created, id"))?;
    let rows = statement.query_map([], row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn load(conn: &rusqlite::Connection, id: &AutomationId) -> crate::Result<Option<Row>> {
    Ok(conn
        .query_row(&format!("{ROW} WHERE id = ?1"), [id.as_str()], row)
        .optional()?)
}

fn fire_state(text: &str) -> FireState {
    match text {
        "pending" => FireState::Pending,
        "done" => FireState::Done,
        _ => FireState::Failed,
    }
}

/// `automation`'s latest fires, newest first.
pub fn fires(
    conn: &rusqlite::Connection,
    automation: &AutomationId,
    limit: usize,
) -> crate::Result<Vec<Fire>> {
    // The thread column tracks threads created by a fire for loop prevention.
    // A continuation names its destination in the action saved at fire time,
    // even if the user has since edited the automation.
    let mut statement = conn.prepare(
        "SELECT key, at, reason, state,
                CASE WHEN state = 'done' AND json_extract(action, '$.kind') = 'continue_thread'
                     THEN json_extract(action, '$.thread') ELSE thread END,
                message FROM automation_fires
          WHERE automation = ?1 ORDER BY at DESC, key DESC LIMIT ?2",
    )?;
    let rows = statement.query_map(params![automation.as_str(), limit as i64], |r| {
        Ok(Fire {
            key: r.get(0)?,
            at: r.get(1)?,
            reason: r.get(2)?,
            state: fire_state(&r.get::<_, String>(3)?),
            thread: r.get::<_, Option<String>>(4)?.map(ThreadId),
            message: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// A thread's title as its mirror has it, for words.
fn title_of(core: &Core, thread: &ThreadId) -> String {
    crate::hub::mirrored(core, thread)
        .map(|t| t.title)
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| "a thread".into())
}

/// A trigger in words: "Every weekday at 09:00, Europe/London", "When Fix the login fails".
pub fn trigger_words(core: &Core, trigger: &Trigger) -> String {
    match trigger {
        Trigger::Schedule { schedule } => schedule::words(schedule),
        Trigger::ThreadFinished { ending, thread } => {
            let who = match thread {
                Some(thread) => title_of(core, thread),
                None => "a thread".into(),
            };
            let how = match ending {
                Ending::Any => "finishes or fails",
                Ending::Completed => "finishes",
                Ending::Failed => "fails",
            };
            format!("When {who} {how}")
        }
        Trigger::PrChanged { thread } => match thread {
            Some(thread) => format!("When the pull request of {} changes", title_of(core, thread)),
            None => "When a pull request changes".into(),
        },
        Trigger::Webhook => "When its webhook is called".into(),
        // Board
        Trigger::TaskChanged { state } => match state.as_deref() {
            None => "When a Board task changes".into(),
            Some("unblocked") => "When a Board task becomes ready".into(),
            Some("lease_expired") => "When a Board task's lease runs out".into(),
            Some(state) => match ftll_protocol::hub::board::TaskStatus::parse(state) {
                Some(status) => format!("When a Board task moves to {}", status.words().to_lowercase()),
                None => "When a Board task changes".into(),
            },
        },
        // Issues agents file (I1)
        Trigger::IssueFiled => "When an agent files an issue".into(),
    }
}

/// One automation as clients see it.
pub fn snapshot_one(core: &Core, row: &Row) -> crate::Result<Automation> {
    Ok(Automation {
        id: row.id.clone(),
        project: row.project.clone(),
        name: row.name.clone(),
        trigger: row.trigger.clone(),
        action: row.action.clone(),
        paused: row.paused,
        owner: row.owner.clone(),
        cancel_on: row.cancel_on.clone(),
        words: trigger_words(core, &row.trigger),
        next_at: row.next_at.filter(|_| !row.paused),
        next: row
            .next_at
            .filter(|_| !row.paused)
            .map(|at| schedule::when(row.schedule(), at, local_zone())),
        fires: fires(core.conn(), &row.id, auto::SHOWN_FIRES)?,
        created_at: row.created,
    })
}

/// Every automation as clients see it now.
pub fn snapshot(core: &Core, hook_base: Option<String>) -> crate::Result<Automations> {
    let automations = rows(core.conn())?
        .iter()
        .map(|row| snapshot_one(core, row))
        .collect::<crate::Result<_>>()?;
    Ok(Automations {
        automations,
        timezone: local_zone().to_owned(),
        hook_base,
    })
}

// Commands

fn missing(id: &AutomationId) -> RpcError {
    RpcError::new(ErrorCode::NotFound, format!("no automation {id}"))
}

/// The id a creating request makes: the same for a resend, so a create lands once.
pub fn id_for(request: &RequestId) -> AutomationId {
    let digest = sha2::Sha256::digest(request.as_str().as_bytes());
    let hex: String = digest.iter().take(8).map(|b| format!("{b:02x}")).collect();
    AutomationId(format!("a-{hex}"))
}

/// Whether `thread` is a thread of `project`, as the mirrors have it.
fn in_project(core: &Core, thread: &ThreadId, project: &ProjectId) -> bool {
    crate::hub::mirrored(core, thread).is_some_and(|t| &t.project == project)
}

/// Checks `draft` for `project`: what it names exists, and what it asks for is something this
/// commander does.
pub fn check(core: &Core, project: &ProjectId, draft: &Draft) -> Result<(), RpcError> {
    draft.check().map_err(RpcError::bad_request)?;
    if core.project(project).map_err(RpcError::internal)?.is_none() {
        return Err(RpcError::new(
            ErrorCode::NotFound,
            format!("no such project {project}"),
        ));
    }
    match &draft.trigger {
        Trigger::Schedule { schedule } => schedule::check(schedule).map_err(RpcError::bad_request)?,
        Trigger::ThreadFinished {
            thread: Some(thread), ..
        }
        | Trigger::PrChanged { thread: Some(thread) }
            if !in_project(core, thread, project) =>
        {
            return Err(RpcError::bad_request(format!(
                "{thread} is not a thread of this project"
            )));
        }
        // Board: a state it can name.
        Trigger::TaskChanged { state: Some(state) }
            if ftll_protocol::hub::board::TaskStatus::parse(state).is_none()
                && !["unblocked", "lease_expired"].contains(&state.as_str()) =>
        {
            return Err(RpcError::bad_request(format!(
                "{state:?} is not a task state: todo, in_progress, in_review, done, cancelled, unblocked or lease_expired"
            )));
        }
        _ => {}
    }
    // Batches (H10): a named swarm an action names is one of this project's.
    let named = match &draft.action {
        Action::WakeSwarm { captain, .. } => captain.as_ref(),
        Action::StartThread { template } => template.captain.as_ref(),
        Action::LaunchSwarm(batch) => batch.captain.as_ref(),
        Action::ContinueThread { .. } => None,
    };
    if let Some(captain) = named {
        let found = crate::captain::load(core.conn(), captain).map_err(RpcError::internal)?;
        if found.is_none_or(|row| &row.project != project) {
            return Err(RpcError::new(
                ErrorCode::NotFound,
                format!("no swarm {captain} in this project"),
            ));
        }
    }
    match &draft.action {
        Action::StartThread { template } => {
            if let Some(machine) = &template.machine {
                core.place(
                    project,
                    &Place::Machine {
                        machine: machine.clone(),
                    },
                )?;
            }
        }
        Action::ContinueThread { thread, .. } if !in_project(core, thread, project) => {
            return Err(RpcError::bad_request(format!(
                "{thread} is not a thread of this project"
            )));
        }
        _ => {}
    }
    Ok(())
}

/// What a command needs that only the async side can make: a webhook's secret, sealed.
#[derive(Default)]
pub struct Sealed {
    pub secret: Option<String>,
    pub sealed: Option<Vec<u8>>,
}

/// What [`apply`] answers: the reply, and the sealed secret a replayed create should reveal.
pub struct Applied {
    pub reply: Reply,
    pub replayed_secret: Option<Vec<u8>>,
}

/// A new automation as an agent's follow-up or a person's, ready to insert.
pub struct New {
    pub id: AutomationId,
    pub project: ProjectId,
    pub draft: Draft,
    pub owner: Option<ThreadId>,
    pub cancel_on: Option<String>,
}

/// Inserts `new` unless one of its id is there: returns whether it was made. Checks the
/// project's cap; starts the event feeds when it is the first event trigger.
pub fn insert(core: &mut Core, new: New, sealed: Option<Vec<u8>>, now: Millis) -> Result<bool, RpcError> {
    if load(core.conn(), &new.id).map_err(RpcError::internal)?.is_some() {
        return Ok(false);
    }
    let held: i64 = core
        .conn()
        .query_row(
            "SELECT count(*) FROM automations WHERE project = ?1",
            [new.project.as_str()],
            |r| r.get(0),
        )
        .map_err(RpcError::internal)?;
    if held as usize >= auto::MAX_PER_PROJECT {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            format!("a project holds {} automations at most", auto::MAX_PER_PROJECT),
        ));
    }
    let next_at = match &new.draft.trigger {
        Trigger::Schedule { schedule } => schedule::first(schedule, now),
        _ => None,
    };
    let kind = kind(&new.draft.trigger);
    let starts_feed = matches!(kind, "thread_finished" | "pr_changed") || new.cancel_on.is_some();
    let ends = if starts_feed && !fire::any_watching(core.conn()).map_err(RpcError::internal)? {
        fire::ends(core)
    } else {
        Vec::new()
    };
    let trigger = serde_json::to_string(&new.draft.trigger).map_err(RpcError::internal)?;
    let action = serde_json::to_string(&new.draft.action).map_err(RpcError::internal)?;
    let event = ftll_protocol::Event::Automation(auto::Event::Created {
        automation: new.id.clone(),
        project: new.project.clone(),
        name: new.draft.name.trim().to_owned(),
    });
    core.write(vec![event], move |tx| {
        tx.execute(
            "INSERT INTO automations (id, project, name, kind, trigger, action, owner, cancel_on, secret,
               next_at, created, updated)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?11)",
            params![
                new.id.as_str(),
                new.project.as_str(),
                new.draft.name.trim(),
                kind,
                trigger,
                action,
                new.owner.as_ref().map(ThreadId::as_str),
                new.cancel_on,
                sealed,
                next_at,
                now
            ],
        )?;
        fire::start_cursors(tx, &ends)?;
        Ok(())
    })
    .map_err(RpcError::internal)?;
    Ok(true)
}

/// Applies one `automation.*` command under the core's lock.
pub fn apply(
    core: &mut Core,
    request: &RequestId,
    command: auto::Command,
    sealed: Sealed,
    now: Millis,
) -> Result<Applied, RpcError> {
    let accepted = |reply| Applied {
        reply,
        replayed_secret: None,
    };
    let reply = match command {
        auto::Command::Create { project, draft } => {
            check(core, &project, &draft)?;
            let id = id_for(request);
            let webhook = draft.trigger == Trigger::Webhook;
            let made = insert(
                core,
                New {
                    id: id.clone(),
                    project,
                    draft,
                    owner: None,
                    cancel_on: None,
                },
                sealed.sealed.filter(|_| webhook),
                now,
            )?;
            if !made {
                // A resend of the create: its first answer, the secret it made included.
                let replayed: Option<Vec<u8>> = core
                    .conn()
                    .query_row(
                        "SELECT secret FROM automations WHERE id = ?1",
                        [id.as_str()],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(RpcError::internal)?
                    .flatten();
                return Ok(Applied {
                    reply: Reply::Automation(auto::Reply::Created {
                        automation: id,
                        secret: None,
                    }),
                    replayed_secret: replayed,
                });
            }
            Reply::Automation(auto::Reply::Created {
                automation: id,
                secret: sealed.secret.filter(|_| webhook),
            })
        }
        auto::Command::Update { automation, draft } => {
            let held = load(core.conn(), &automation)
                .map_err(RpcError::internal)?
                .ok_or_else(|| missing(&automation))?;
            check(core, &held.project, &draft)?;
            let next_at = match &draft.trigger {
                // An unchanged schedule keeps its place; a new one starts from now.
                Trigger::Schedule { schedule } if held.schedule() == Some(schedule) => held.next_at,
                Trigger::Schedule { schedule } => schedule::first(schedule, now),
                _ => None,
            };
            let set_secret = (draft.trigger == Trigger::Webhook && !held.has_secret)
                .then_some(sealed.sealed)
                .flatten();
            let made_secret = set_secret.is_some();
            let kind = kind(&draft.trigger);
            let starts_feed = matches!(kind, "thread_finished" | "pr_changed");
            let ends = if starts_feed && !fire::any_watching(core.conn()).map_err(RpcError::internal)? {
                fire::ends(core)
            } else {
                Vec::new()
            };
            let trigger = serde_json::to_string(&draft.trigger).map_err(RpcError::internal)?;
            let action = serde_json::to_string(&draft.action).map_err(RpcError::internal)?;
            let id = automation.clone();
            core.write(
                vec![ftll_protocol::Event::Automation(auto::Event::Updated {
                    automation: automation.clone(),
                })],
                move |tx| {
                    tx.execute(
                        "UPDATE automations SET name = ?2, kind = ?3, trigger = ?4, action = ?5, next_at = ?6,
                           secret = coalesce(secret, ?7), updated = ?8 WHERE id = ?1",
                        params![id.as_str(), draft.name.trim(), kind, trigger, action, next_at, set_secret, now],
                    )?;
                    fire::start_cursors(tx, &ends)?;
                    Ok(())
                },
            )
            .map_err(RpcError::internal)?;
            if made_secret {
                Reply::Automation(auto::Reply::Created {
                    automation,
                    secret: sealed.secret,
                })
            } else {
                Reply::Accepted
            }
        }
        auto::Command::Pause { automation } => {
            let held = load(core.conn(), &automation)
                .map_err(RpcError::internal)?
                .ok_or_else(|| missing(&automation))?;
            if !held.paused {
                pause(core, &automation, "", now).map_err(RpcError::internal)?;
            }
            Reply::Accepted
        }
        auto::Command::Resume { automation } => {
            let held = load(core.conn(), &automation)
                .map_err(RpcError::internal)?
                .ok_or_else(|| missing(&automation))?;
            if held.paused {
                // In place: the schedule goes on from its next time after now; what passed while
                // paused doesn't fire.
                let next_at = match (held.schedule(), held.next_at) {
                    (Some(schedule), Some(at)) if at <= now => schedule::next_after(schedule, at, now),
                    (_, next_at) => next_at,
                };
                let id = automation.clone();
                core.write(
                    vec![ftll_protocol::Event::Automation(auto::Event::Resumed {
                        automation: automation.clone(),
                    })],
                    move |tx| {
                        tx.execute(
                            "UPDATE automations SET paused = 0, next_at = ?2, updated = ?3 WHERE id = ?1",
                            params![id.as_str(), next_at, now],
                        )?;
                        Ok(())
                    },
                )
                .map_err(RpcError::internal)?;
            }
            Reply::Accepted
        }
        auto::Command::Delete { automation } => {
            if load(core.conn(), &automation)
                .map_err(RpcError::internal)?
                .is_some()
            {
                delete(core, &automation, "", now).map_err(RpcError::internal)?;
            }
            Reply::Accepted
        }
        auto::Command::Run { automation } => {
            let held = load(core.conn(), &automation)
                .map_err(RpcError::internal)?
                .ok_or_else(|| missing(&automation))?;
            let key = format!("{automation}/run/{request}");
            fire::claim(core, &held, &key, "run by hand", "", now).map_err(RpcError::internal)?;
            Reply::Accepted
        }
        auto::Command::RotateSecret { automation } => {
            let held = load(core.conn(), &automation)
                .map_err(RpcError::internal)?
                .ok_or_else(|| missing(&automation))?;
            if held.trigger != Trigger::Webhook {
                return Err(RpcError::bad_request("only a webhook automation has a secret"));
            }
            let sealed_bytes = sealed
                .sealed
                .ok_or_else(|| RpcError::internal("no secret was made"))?;
            let id = automation.clone();
            core.write(Vec::new(), move |tx| {
                tx.execute(
                    "UPDATE automations SET secret = ?2, updated = ?3 WHERE id = ?1",
                    params![id.as_str(), sealed_bytes, now],
                )?;
                Ok(())
            })
            .map_err(RpcError::internal)?;
            Reply::Automation(auto::Reply::Created {
                automation,
                secret: sealed.secret,
            })
        }
        auto::Command::Preview { schedule } => {
            let preview = schedule::preview(&schedule, now, local_zone()).map_err(RpcError::bad_request)?;
            return Ok(accepted(Reply::Automation(auto::Reply::Preview { preview })));
        }
    };
    core.scheduler_signal().bump();
    Ok(accepted(reply))
}

/// Pauses `automation`, saying why when the scheduler did it.
pub fn pause(core: &mut Core, automation: &AutomationId, reason: &str, now: Millis) -> crate::Result<()> {
    let id = automation.clone();
    core.write(
        vec![ftll_protocol::Event::Automation(auto::Event::Paused {
            automation: automation.clone(),
            reason: reason.to_owned(),
        })],
        move |tx| {
            tx.execute(
                "UPDATE automations SET paused = 1, updated = ?2 WHERE id = ?1",
                params![id.as_str(), now],
            )?;
            Ok(())
        },
    )?;
    Ok(())
}

/// Deletes `automation`. Fires already claimed still run to their end.
pub fn delete(core: &mut Core, automation: &AutomationId, reason: &str, _now: Millis) -> crate::Result<()> {
    let id = automation.clone();
    core.write(
        vec![ftll_protocol::Event::Automation(auto::Event::Deleted {
            automation: automation.clone(),
            reason: reason.to_owned(),
        })],
        move |tx| {
            tx.execute("DELETE FROM automations WHERE id = ?1", [id.as_str()])?;
            Ok(())
        },
    )?;
    Ok(())
}

/// 32 random bytes, as hex: a webhook's secret.
pub fn new_secret() -> Result<String, RpcError> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|_| RpcError::internal("no randomness for a secret"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// The name a webhook's secret is sealed under, so a sealed value can't move to another.
pub fn sealed_name(automation: &AutomationId) -> String {
    format!("automation:{automation}")
}

/// Answers a client's `automation.*` command.
pub async fn command(
    commander: &Arc<Commander>,
    id: RequestId,
    command: auto::Command,
) -> Result<Reply, RpcError> {
    // A webhook's secret is made and sealed out here, where the keychain may be asked.
    let needs_secret = match &command {
        auto::Command::Create { draft, .. } | auto::Command::Update { draft, .. } => {
            draft.trigger == Trigger::Webhook
        }
        auto::Command::RotateSecret { .. } => true,
        _ => false,
    };
    let automation = match &command {
        auto::Command::Create { .. } => Some(id_for(&id)),
        auto::Command::Update { automation, .. } | auto::Command::RotateSecret { automation } => {
            Some(automation.clone())
        }
        _ => None,
    };
    let sealer = if needs_secret {
        Some(commander.loadouts().sealer().await?)
    } else {
        None
    };
    let sealed = match (&sealer, &automation) {
        (Some(sealer), Some(automation)) => {
            let secret = new_secret()?;
            let sealed = sealer
                .seal(&sealed_name(automation), &secret)
                .map_err(|error| RpcError::internal(format!("sealing the secret: {error}")))?;
            Sealed {
                secret: Some(secret),
                sealed: Some(sealed),
            }
        }
        _ => Sealed::default(),
    };
    let applied = commander
        .with(move |inner| {
            let now = inner.core.now();
            apply(&mut inner.core, &id, command, sealed, now)
        })
        .await?;
    match (applied.replayed_secret, sealer, automation) {
        (Some(replayed), Some(sealer), Some(automation)) => {
            let secret = sealer
                .open(&sealed_name(&automation), &replayed)
                .map_err(|error| RpcError::internal(format!("the secret: {error}")))?;
            Ok(Reply::Automation(auto::Reply::Created {
                automation,
                secret: Some(secret),
            }))
        }
        _ => Ok(applied.reply),
    }
}

// subscribe_automations

/// Where other machines reach this commander's webhooks.
fn hook_base(commander: &Commander) -> Option<String> {
    let endpoint = commander.trust().advertised()?;
    let host = if endpoint.host.contains(':') {
        format!("[{}]", endpoint.host)
    } else {
        endpoint.host.clone()
    };
    Some(format!("http://{host}:{}", endpoint.port))
}

fn payload(id: &RequestId, all: Automations) -> Result<Payload, RpcError> {
    Payload::json(&Notification::Stream {
        subscription: id.clone(),
        item: StreamItem::Automations(Box::new(all)),
    })
    .map_err(RpcError::internal)
}

async fn read_all(commander: &Commander) -> Result<Automations, RpcError> {
    let base = hook_base(commander);
    commander
        .read(move |core| snapshot(core, base))
        .await
        .map_err(RpcError::internal)
}

/// `subscribe_automations`: every automation now, then again whenever they differ from what this
/// client last got.
pub async fn subscribe(
    commander: &Arc<Commander>,
    incoming: IncomingRequest,
    link: &Link,
    id: &RequestId,
) -> Option<tokio::task::AbortHandle> {
    // Subscribed to the signal before the first read, so a change between them is not missed.
    let mut changes = commander.read(|core| core.scheduler_signal().subscribe()).await;
    let first = match read_all(commander)
        .await
        .and_then(|all| Ok((payload(id, all.clone())?, all)))
    {
        Ok(first) => first,
        Err(error) => {
            let _ = incoming.fail(error);
            return None;
        }
    };
    incoming.reply(&Reply::Subscribed).ok()?;
    let (commander, link, id) = (commander.clone(), link.clone(), id.clone());
    let task = tokio::spawn(async move {
        let (initial, mut last) = first;
        if !crate::server::send_stream(&link, initial).await {
            return;
        }
        loop {
            tokio::select! {
                changed = changes.changed() => if changed.is_err() { return },
                () = tokio::time::sleep(RECHECK) => {}
            }
            let Ok(all) = read_all(&commander).await else {
                continue;
            };
            if all == last {
                continue;
            }
            let Ok(next) = payload(&id, all.clone()) else {
                continue;
            };
            if !crate::server::send_stream(&link, next).await {
                return;
            }
            last = all;
        }
    });
    Some(task.abort_handle())
}

/// Makes the commander's clock say `at` (`None`: the system's again) and plans at once: how a test
/// injects time into the running scheduler.
#[doc(hidden)]
pub async fn set_clock(commander: &Commander, at: Option<Millis>) {
    commander
        .with(move |inner| {
            inner.core.set_clock(at);
            inner.core.scheduler_signal().bump();
        })
        .await;
}

// The driver

#[derive(Default)]
struct Doing {
    running: HashSet<String>,
    later: HashMap<String, Instant>,
}

/// Runs the scheduler for as long as the commander lives: plans under the lock on the core's
/// clock, carries out each job through the router, and records how it went.
pub async fn run(commander: Weak<Commander>) {
    let doing = Arc::new(Mutex::new(Doing::default()));
    let signal: Signal = match commander.upgrade() {
        Some(commander) => commander.read(|core| core.scheduler_signal().clone()).await,
        None => return,
    };
    let mut changes = signal.subscribe();
    loop {
        let Some(strong) = commander.upgrade() else { return };
        let planned = strong
            .with(move |inner| {
                let now = inner.core.now();
                let plan = fire::plan(&mut inner.core, now)?;
                // Dreaming (H8): dreams' triggers and steps, on this one timer.
                let dreams = crate::hub::dream::plan(&mut inner.core, now)?;
                Ok::<_, crate::Error>((plan, dreams, now))
            })
            .await;
        let mut sleep = IDLE;
        match planned {
            Ok((plan, dreams, now)) => {
                if plan.changed {
                    signal.bump();
                }
                if let Some(next) = plan.next {
                    let wait = u64::try_from((next - now).max(0)).unwrap_or_default();
                    sleep = sleep.min(Duration::from_millis(wait));
                }
                // Dreaming (H8)
                if dreams.changed {
                    strong.hub_signal().bump();
                }
                if let Some(next) = dreams.next {
                    let wait = u64::try_from((next - now).max(0)).unwrap_or_default();
                    sleep = sleep.min(Duration::from_millis(wait));
                }
                for job in dreams.jobs {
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
                    let (commander, doing, signal) = (strong.clone(), doing.clone(), signal.clone());
                    tokio::spawn(async move {
                        let went = crate::hub::dream::tool::execute(&commander, job).await;
                        {
                            let mut held = doing.lock().unwrap_or_else(PoisonError::into_inner);
                            held.running.remove(&key);
                            if !went {
                                held.later.insert(key, Instant::now() + BACKOFF);
                            }
                        }
                        signal.bump();
                    });
                }
                for job in plan.jobs {
                    let key = job.key().to_owned();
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
                    let (commander, doing, signal) = (strong.clone(), doing.clone(), signal.clone());
                    tokio::spawn(async move {
                        let went = execute(&commander, job).await;
                        {
                            let mut held = doing.lock().unwrap_or_else(PoisonError::into_inner);
                            held.running.remove(&key);
                            if !went {
                                held.later.insert(key, Instant::now() + BACKOFF);
                            }
                        }
                        signal.bump();
                    });
                }
            }
            Err(error) => {
                tracing::error!(%error, "the scheduler could not plan");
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

/// Carries out one job and records how it went. Returns whether it went (false: back off).
async fn execute(commander: &Arc<Commander>, job: Job) -> bool {
    let (request, command, delivery) = job.command();
    let outcome = crate::server::router::command(commander, request, command, delivery).await;
    if let Err(error) = &outcome {
        tracing::info!(key = job.key(), %error, "an automation's step didn't go yet");
    }
    let online = job.machine().is_none_or(|machine| commander.is_online(machine));
    let recorded = commander
        .with(move |inner| {
            let now = inner.core.now();
            fire::record(&mut inner.core, &job, outcome, online, now)
        })
        .await;
    match recorded {
        Ok(went) => went,
        Err(error) => {
            tracing::error!(%error, "could not record an automation's step");
            false
        }
    }
}
