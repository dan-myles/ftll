//! The scheduler's decisions and records: [`plan`] says what to do now under the core's lock, and
//! [`record`] writes down what each step came to. All of it is a function of the core and a clock.
//!
//! A **fire** is a durable job. It is claimed in one transaction with what triggered it: its row
//! (keyed `<automation>/at/<slot>`, `<automation>/on/<log>:<seq>`, `<automation>/hook/<key>` or
//! `<automation>/run/<request>`, so the same slot, event, delivery or request claims nothing
//! twice), the action as it stood, and for a schedule its next time. Carrying it out:
//!
//! - **Wake the swarm**: an inbox event of origin `auto:<key>`, written with the fire's end in
//!   one transaction.
//! - **Start a thread**: its machine is chosen once and written down before anything is sent;
//!   the thread is created under `auto/<key>/create`, which a satellite answers from its receipts
//!   on a rerun, then briefed under `auto/<key>/brief/<try>`.
//! - **Continue a thread**: the message goes under `auto/<key>/send/<try>`; a refusal (the thread
//!   busy) tries again under the next id, an unreachable machine under the same one.
//!
//! A schedule due while the commander was down fires once when it is back: the fire takes the
//! slot that was due, and the next time is the first one after now, so missed slots collapse.

use ftll_protocol::automation::{self as auto, Action, AutomationId, Ending, Trigger};
use ftll_protocol::hub::InboxKind;
use ftll_protocol::placement::{Delivery, Place};
use ftll_protocol::{
    Command, ErrorCode, Event, LogId, MachineId, Millis, ProjectId, Reply, RequestId, RpcError, RunOutcome,
    Seq, ThreadId,
};
use rusqlite::{OptionalExtension, params};

use super::{Row, load, schedule};
use crate::core::Core;

/// A fire later than this is one the commander missed, and says so.
const LATE_MS: Millis = 60_000;
/// How long a fire may wait for its machine before it is given up.
pub const FIRE_TTL: Millis = 24 * 60 * 60 * 1000;
/// How soon a fire waiting for a machine with its project is looked at again.
const RETRY_MS: Millis = 5_000;
/// Event-triggered fires one automation may make in an hour before it is paused, so a trigger
/// that feeds itself can't run away.
pub const EVENT_FIRES_PER_HOUR: i64 = 30;
/// How long settled fires, and agents' spent timers, are kept.
const KEEP_MS: Millis = 30 * 24 * 60 * 60 * 1000;
/// The most of a webhook body or a thread's last message a fire passes on.
const QUOTE: usize = 4_000;

/// One step of a fire for the driver, which sends it through the router.
#[derive(Debug, Clone, PartialEq)]
pub enum Job {
    /// Make the thread a fire starts.
    Create {
        key: String,
        project: ProjectId,
        title: String,
        model: Option<String>,
        machine: MachineId,
    },
    /// Send a thread a fire's message: the brief of the thread it started, or the message it
    /// continues one with.
    Send {
        key: String,
        thread: ThreadId,
        text: String,
        attempt: u32,
        /// `brief` for a started thread, `send` to continue one.
        step: &'static str,
    },
}

impl Job {
    /// The fire it belongs to: one step of a fire runs at a time.
    pub fn key(&self) -> &str {
        match self {
            Job::Create { key, .. } | Job::Send { key, .. } => key,
        }
    }

    /// The machine it needs online, when it names one.
    pub fn machine(&self) -> Option<&MachineId> {
        match self {
            Job::Create { machine, .. } => Some(machine),
            Job::Send { .. } => None,
        }
    }

    /// Its command, the request id made from its fire's key, and how it is delivered.
    pub fn command(&self) -> (RequestId, Command, Delivery) {
        match self {
            Job::Create {
                key,
                project,
                title,
                model,
                machine,
            } => (
                RequestId(format!("auto/{key}/create")),
                Command::Placement(ftll_protocol::placement::Command::ThreadCreate {
                    project: project.clone(),
                    title: Some(title.clone()),
                    model: model.clone(),
                    workspace: Default::default(),
                    on: Place::Machine {
                        machine: machine.clone(),
                    },
                }),
                // The create needs its machine now: with no thread made there is nothing to
                // brief later.
                Delivery::Now,
            ),
            Job::Send {
                key,
                thread,
                text,
                attempt,
                step,
            } => (
                RequestId(format!("auto/{key}/{step}/{attempt}")),
                Command::MessageSend {
                    thread: thread.clone(),
                    text: text.clone(),
                    attachments: Vec::new(),
                    // A thread still working takes it when its run ends.
                    delivery: ftll_protocol::composer::Delivery::Queue,
                },
                Delivery::WhenOnline {
                    ttl: crate::tools::thread::AGENT_TTL,
                },
            ),
        }
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Plan {
    pub jobs: Vec<Job>,
    /// When to plan again with nothing else happening: a schedule coming due.
    pub next: Option<Millis>,
    /// The plan changed an automation or a fire: subscribers should look again.
    pub changed: bool,
}

impl Plan {
    fn at(&mut self, at: Millis) {
        self.next = Some(self.next.map_or(at, |next| next.min(at)));
    }
}

// Feeds: event triggers and cancel-on-event keys, read from the mirrors.

/// Whether any automation listens for events: only then are the mirrors read for it.
pub fn any_watching(conn: &rusqlite::Connection) -> crate::Result<bool> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM automations WHERE kind IN ('thread_finished', 'pr_changed') OR cancel_on IS NOT NULL
              LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(found.is_some())
}

/// Every mirror's end, for the first event automation to start reading from.
pub fn ends(core: &Core) -> Vec<(LogId, Seq)> {
    core.mirrors
        .iter()
        .map(|(log, mirror)| (log.clone(), mirror.last))
        .collect()
}

/// Moves every mirror's cursor to its end, as the first event automation is made: events from
/// then on trigger it.
pub fn start_cursors(tx: &rusqlite::Connection, ends: &[(LogId, Seq)]) -> crate::Result<()> {
    for (log, last) in ends {
        tx.execute(
            "INSERT INTO automation_feeds (log, fed) VALUES (?1, ?2)
             ON CONFLICT (log) DO UPDATE SET fed = excluded.fed",
            params![log.as_str(), i64::try_from(last.0).unwrap_or(i64::MAX)],
        )?;
    }
    Ok(())
}

fn set_fed(conn: &rusqlite::Connection, log: &LogId, fed: i64) -> crate::Result<()> {
    conn.execute(
        "INSERT INTO automation_feeds (log, fed) VALUES (?1, ?2)
         ON CONFLICT (log) DO UPDATE SET fed = max(fed, excluded.fed)",
        params![log.as_str(), fed],
    )?;
    Ok(())
}

pub(crate) fn quote(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= QUOTE {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(QUOTE).collect();
    cut.push_str(" …");
    cut
}

/// What a feed found in one event.
struct Found {
    row: Row,
    key: String,
    reason: String,
    context: String,
}

/// Event automations of `project` of `kind`, not paused.
fn listening(conn: &rusqlite::Connection, project: &ProjectId, kind: &str) -> crate::Result<Vec<Row>> {
    let mut statement = conn.prepare(&format!(
        "{} WHERE kind = ?1 AND project = ?2 AND paused = 0 ORDER BY created, id",
        super::ROW
    ))?;
    let rows = statement.query_map(params![kind, project.as_str()], super::row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Whether `automation` started `thread`: its own threads never fire it again.
fn started(conn: &rusqlite::Connection, automation: &AutomationId, thread: &ThreadId) -> crate::Result<bool> {
    let found: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM automation_fires WHERE thread = ?1 AND automation = ?2 LIMIT 1",
            params![thread.as_str(), automation.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    Ok(found.is_some())
}

/// Reads `log`'s mirror past its cursor for the automations that listen for events. Returns
/// whether anything changed.
pub fn feed(core: &mut Core, log: &LogId, now: Millis) -> crate::Result<bool> {
    let Some(mirror) = core.mirrors.get(log) else {
        return Ok(false);
    };
    let last = mirror.last;
    let last_i = i64::try_from(last.0).unwrap_or(i64::MAX);
    let conn = core.conn();
    let fed: Option<i64> = conn
        .query_row(
            "SELECT fed FROM automation_feeds WHERE log = ?1",
            [log.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    let from = match fed {
        Some(fed) if fed < last_i && any_watching(conn)? => Seq(u64::try_from(fed).unwrap_or_default()),
        // Nothing listens: no write per batch. The first event automation moves every cursor to
        // its mirror's end ([`start_cursors`]).
        Some(_) => return Ok(false),
        // A mirror first seen starts at its end.
        None => {
            set_fed(conn, log, last_i)?;
            return Ok(false);
        }
    };
    let Some(records) = mirror.feed_batch(from)? else {
        return Ok(false);
    };
    let store = mirror.store()?;
    let mut found = Vec::new();
    let mut cancels: Vec<String> = Vec::new();
    for record in &records {
        match &record.event {
            Event::RunFinished { thread, outcome, .. } => {
                let Some(t) = store.thread(thread)? else {
                    continue;
                };
                let failed = !matches!(outcome, RunOutcome::Completed);
                cancels.push(format!("thread_finished:{thread}"));
                cancels.push(format!(
                    "{}:{thread}",
                    if failed {
                        "thread_failed"
                    } else {
                        "thread_completed"
                    }
                ));
                // A swarm's orchestrator ending its turn is the swarm's business, not a trigger:
                // an automation that wakes the swarm would wake it forever.
                if crate::hub::pm_project(conn, thread)?.is_some() {
                    continue;
                }
                let title = if t.title.trim().is_empty() {
                    "A thread".to_owned()
                } else {
                    t.title.clone()
                };
                let how = match outcome {
                    RunOutcome::Completed => "finished",
                    RunOutcome::Failed { .. } => "failed",
                    RunOutcome::Interrupted { .. } => "was stopped",
                };
                let said = crate::tools::thread::last_message(store, thread)?;
                for row in listening(conn, &t.project, "thread_finished")? {
                    let Trigger::ThreadFinished { ending, thread: only } = &row.trigger else {
                        continue;
                    };
                    let wanted = match ending {
                        Ending::Any => true,
                        Ending::Completed => !failed,
                        Ending::Failed => failed,
                    };
                    if !wanted
                        || only.as_ref().is_some_and(|only| only != thread)
                        || started(conn, &row.id, thread)?
                    {
                        continue;
                    }
                    let mut context = format!("{title} {how} on {} (thread {thread}).", mirror.machine);
                    match outcome {
                        RunOutcome::Failed { message } => {
                            context.push_str(&format!(" It failed: {}", quote(message)))
                        }
                        RunOutcome::Interrupted { reason } if !reason.is_empty() => {
                            context.push_str(&format!(" It stopped: {}", quote(reason)))
                        }
                        _ => {}
                    }
                    if let Some(said) = said.as_deref().filter(|s| !s.trim().is_empty()) {
                        context.push_str(&format!(" Its last message: \"{}\"", quote(said)));
                    }
                    found.push(Found {
                        key: format!("{}/on/{log}:{}", row.id, record.seq.0),
                        reason: format!("{title} {how}"),
                        context,
                        row,
                    });
                }
            }
            Event::ThreadPrLinked { thread, pr } | Event::ThreadPrUpdated { thread, pr } => {
                let Some(t) = store.thread(thread)? else {
                    continue;
                };
                cancels.push(format!("pr_changed:{thread}"));
                let state = format!("{:?}", pr.state).to_lowercase();
                let checks = format!("{:?}", pr.checks).to_lowercase();
                let words = format!("Pull request #{} is {state}, its checks {checks}", pr.number);
                for row in listening(conn, &t.project, "pr_changed")? {
                    let Trigger::PrChanged { thread: only } = &row.trigger else {
                        continue;
                    };
                    if only.as_ref().is_some_and(|only| only != thread) {
                        continue;
                    }
                    found.push(Found {
                        key: format!("{}/on/{log}:{}", row.id, record.seq.0),
                        reason: words.clone(),
                        context: format!("{words} ({}, thread {thread} \"{}\").", pr.url, t.title),
                        row,
                    });
                }
            }
            _ => {}
        }
    }
    // Agents' follow-ups the events cancel.
    let mut cancelled: Vec<AutomationId> = Vec::new();
    {
        let mut statement = conn.prepare("SELECT id FROM automations WHERE cancel_on = ?1")?;
        for key in &cancels {
            let rows = statement.query_map([key], |r| Ok(AutomationId(r.get(0)?)))?;
            for id in rows {
                cancelled.push(id?);
            }
        }
    }
    cancelled.sort();
    cancelled.dedup();
    // The runaway guard: an automation that fired too often on events this hour is paused.
    let mut paused: Vec<AutomationId> = Vec::new();
    let mut claims = Vec::new();
    for item in found {
        if cancelled.contains(&item.row.id) || paused.contains(&item.row.id) {
            continue;
        }
        let recent: i64 = conn.query_row(
            "SELECT count(*) FROM automation_fires WHERE automation = ?1 AND at > ?2 AND key LIKE ?3",
            params![
                item.row.id.as_str(),
                now - 3_600_000,
                format!("{}/on/%", item.row.id)
            ],
            |r| r.get(0),
        )?;
        let pending = claims.iter().filter(|c: &&Found| c.row.id == item.row.id).count() as i64;
        if recent + pending >= EVENT_FIRES_PER_HOUR {
            paused.push(item.row.id.clone());
            continue;
        }
        claims.push(item);
    }
    let mut events = Vec::new();
    for id in &cancelled {
        events.push(Event::Automation(auto::Event::Deleted {
            automation: id.clone(),
            reason: "cancelled by the event it waited for".into(),
        }));
    }
    for id in &paused {
        events.push(Event::Automation(auto::Event::Paused {
            automation: id.clone(),
            reason: format!("it fired {EVENT_FIRES_PER_HOUR} times in an hour"),
        }));
    }
    let changed = !claims.is_empty() || !cancelled.is_empty() || !paused.is_empty();
    let mut inserts = Vec::new();
    for item in claims {
        events.push(Event::Automation(auto::Event::Fired {
            automation: item.row.id.clone(),
            key: item.key.clone(),
            reason: item.reason.clone(),
        }));
        inserts.push((item.key, item.row, item.reason, item.context));
    }
    let log = log.clone();
    core.write(events, move |tx| {
        for (key, row, reason, context) in &inserts {
            insert_fire(tx, row, key, reason, context, now)?;
        }
        for id in &cancelled {
            tx.execute("DELETE FROM automations WHERE id = ?1", [id.as_str()])?;
        }
        for id in &paused {
            tx.execute(
                "UPDATE automations SET paused = 1, updated = ?2 WHERE id = ?1",
                params![id.as_str(), now],
            )?;
        }
        set_fed(tx, &log, last_i)?;
        Ok(())
    })?;
    if changed {
        core.scheduler_signal().bump();
    }
    Ok(changed)
}

// Board

/// The `task_changed` fires a Board change sets off, to claim in that change's transaction
/// ([`insert_board`]): the events that record them, and the rows to write.
#[derive(Default)]
pub struct BoardFires {
    pub events: Vec<Event>,
    pub inserts: Vec<BoardFire>,
}

/// One fire to claim, or an automation to pause for firing too often.
pub enum BoardFire {
    Claim {
        row: Box<Row>,
        key: String,
        reason: String,
        context: String,
    },
    Pause(AutomationId),
}

/// What `moves` (each a state, a task and why) fire among `project`'s `task_changed` automations.
/// `actor` is the thread that made the change: an automation never fires on a thread it started.
/// Keys come from the change's request id, so a change applied once fires once.
pub fn board(
    conn: &rusqlite::Connection,
    project: &ProjectId,
    actor: Option<&ThreadId>,
    moves: &[(String, u64, String)],
    request: &RequestId,
    now: Millis,
) -> crate::Result<BoardFires> {
    let mut out = BoardFires::default();
    if moves.is_empty() {
        return Ok(out);
    }
    let rows = listening(conn, project, "task_changed")?;
    let mut counted: std::collections::HashMap<AutomationId, i64> = std::collections::HashMap::new();
    for (n, (state, seq, reason)) in moves.iter().enumerate() {
        for row in &rows {
            let Trigger::TaskChanged { state: wanted } = &row.trigger else {
                continue;
            };
            if wanted.as_ref().is_some_and(|w| w != state) {
                continue;
            }
            if let Some(actor) = actor
                && started(conn, &row.id, actor)?
            {
                continue;
            }
            let recent = match counted.get(&row.id) {
                Some(n) => *n,
                None => conn.query_row(
                    "SELECT count(*) FROM automation_fires WHERE automation = ?1 AND at > ?2 AND key LIKE ?3",
                    params![row.id.as_str(), now - 3_600_000, format!("{}/on/%", row.id)],
                    |r| r.get(0),
                )?,
            };
            if recent < 0 {
                continue;
            }
            if recent >= EVENT_FIRES_PER_HOUR {
                // The runaway guard, as for other event triggers: paused, and fires no more now.
                counted.insert(row.id.clone(), -1);
                out.events.push(Event::Automation(auto::Event::Paused {
                    automation: row.id.clone(),
                    reason: format!("it fired {EVENT_FIRES_PER_HOUR} times in an hour"),
                }));
                out.inserts.push(BoardFire::Pause(row.id.clone()));
                continue;
            }
            counted.insert(row.id.clone(), recent + 1);
            let key = format!("{}/on/board/{request}/{n}", row.id);
            out.events.push(Event::Automation(auto::Event::Fired {
                automation: row.id.clone(),
                key: key.clone(),
                reason: reason.clone(),
            }));
            out.inserts.push(BoardFire::Claim {
                row: Box::new(row.clone()),
                key,
                reason: reason.clone(),
                context: format!("{reason} (task #{seq} on the Board)."),
            });
        }
    }
    Ok(out)
}

// Issues agents file (I1)
/// The `issue_filed` automations of `project` that a new issue, `#seq`, fires: claimed as
/// [`board`]'s are, under the same runaway guard. `actor` is the thread that filed it.
pub fn issue(
    conn: &rusqlite::Connection,
    project: &ProjectId,
    actor: &ThreadId,
    seq: u64,
    title: &str,
    request: &RequestId,
    now: Millis,
) -> crate::Result<BoardFires> {
    let mut out = BoardFires::default();
    for row in listening(conn, project, "issue_filed")? {
        if started(conn, &row.id, actor)? {
            continue;
        }
        let recent: i64 = conn.query_row(
            "SELECT count(*) FROM automation_fires WHERE automation = ?1 AND at > ?2 AND key LIKE ?3",
            params![row.id.as_str(), now - 3_600_000, format!("{}/on/%", row.id)],
            |r| r.get(0),
        )?;
        if recent >= EVENT_FIRES_PER_HOUR {
            out.events.push(Event::Automation(auto::Event::Paused {
                automation: row.id.clone(),
                reason: format!("it fired {EVENT_FIRES_PER_HOUR} times in an hour"),
            }));
            out.inserts.push(BoardFire::Pause(row.id.clone()));
            continue;
        }
        let key = format!("{}/on/issue/{request}", row.id);
        let reason = format!("Issue #{seq} was filed: {title}");
        out.events.push(Event::Automation(auto::Event::Fired {
            automation: row.id.clone(),
            key: key.clone(),
            reason: reason.clone(),
        }));
        out.inserts.push(BoardFire::Claim {
            row: Box::new(row.clone()),
            key,
            context: format!("{reason}. Read it with ftll_issue search, or on the Issues screen."),
            reason,
        });
    }
    Ok(out)
}

/// Writes what [`board`] decided, in the Board change's transaction.
pub fn insert_board(tx: &rusqlite::Connection, fires: Vec<BoardFire>, now: Millis) -> crate::Result<()> {
    for fire in fires {
        match fire {
            BoardFire::Claim {
                row,
                key,
                reason,
                context,
            } => {
                insert_fire(tx, &row, &key, &reason, &context, now)?;
            }
            BoardFire::Pause(id) => {
                tx.execute(
                    "UPDATE automations SET paused = 1, updated = ?2 WHERE id = ?1",
                    params![id.as_str(), now],
                )?;
            }
        }
    }
    Ok(())
}

// Claims

fn insert_fire(
    tx: &rusqlite::Connection,
    row: &Row,
    key: &str,
    reason: &str,
    context: &str,
    now: Millis,
) -> crate::Result<bool> {
    insert_fire_with(tx, row, key, reason, context, &row.action, now)
}

/// [`insert_fire`] carrying `action` (a webhook's batch with the items its call brought).
fn insert_fire_with(
    tx: &rusqlite::Connection,
    row: &Row,
    key: &str,
    reason: &str,
    context: &str,
    action: &Action,
    now: Millis,
) -> crate::Result<bool> {
    let added = tx.execute(
        "INSERT OR IGNORE INTO automation_fires (key, automation, project, at, reason, context, action, state)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'pending')",
        params![
            key,
            row.id.as_str(),
            row.project.as_str(),
            now,
            reason,
            context,
            serde_json::to_string(action)?
        ],
    )?;
    Ok(added > 0)
}

/// Claims a fire of `row` under `key` now, unless that key fired already. Returns whether it is
/// new.
pub fn claim(
    core: &mut Core,
    row: &Row,
    key: &str,
    reason: &str,
    context: &str,
    now: Millis,
) -> crate::Result<bool> {
    claim_with(core, row, key, reason, context, &row.action, now)
}

/// [`claim`] carrying `action` instead of the automation's own: a webhook's batch with the items
/// its call brought (H10).
pub fn claim_with(
    core: &mut Core,
    row: &Row,
    key: &str,
    reason: &str,
    context: &str,
    action: &Action,
    now: Millis,
) -> crate::Result<bool> {
    let held: Option<i64> = core
        .conn()
        .query_row("SELECT 1 FROM automation_fires WHERE key = ?1", [key], |r| {
            r.get(0)
        })
        .optional()?;
    if held.is_some() {
        return Ok(false);
    }
    let event = Event::Automation(auto::Event::Fired {
        automation: row.id.clone(),
        key: key.to_owned(),
        reason: reason.to_owned(),
    });
    let mut added = false;
    core.write(vec![event], |tx| {
        added = insert_fire_with(tx, row, key, reason, context, action, now)?;
        Ok(())
    })?;
    core.scheduler_signal().bump();
    Ok(added)
}

/// A schedule due at `slot`: its fire, and its next time, in one transaction.
fn claim_due(core: &mut Core, row: &Row, slot: Millis, now: Millis) -> crate::Result<()> {
    let next = row.schedule().and_then(|s| schedule::next_after(s, slot, now));
    let key = format!("{}/at/{slot}", row.id);
    let reason = if now - slot > LATE_MS {
        "missed while the construct was down, so it fired once now"
    } else {
        "on schedule"
    };
    let event = Event::Automation(auto::Event::Fired {
        automation: row.id.clone(),
        key: key.clone(),
        reason: reason.into(),
    });
    let id = row.id.clone();
    core.write(vec![event], |tx| {
        insert_fire(tx, row, &key, reason, "", now)?;
        tx.execute(
            "UPDATE automations SET next_at = ?2 WHERE id = ?1",
            params![id.as_str(), next],
        )?;
        Ok(())
    })?;
    Ok(())
}

// The plan

/// One pending fire.
#[derive(Debug, Clone)]
struct Pending {
    key: String,
    automation: AutomationId,
    project: ProjectId,
    at: Millis,
    reason: String,
    context: String,
    action: Action,
    attempt: u32,
    machine: Option<MachineId>,
    thread: Option<ThreadId>,
    /// A step went out and may have landed: the fire is never given up on then, since its
    /// thread may exist.
    sent: bool,
}

fn pending(conn: &rusqlite::Connection) -> crate::Result<Vec<Pending>> {
    let mut statement = conn.prepare(
        "SELECT key, automation, project, at, reason, context, action, attempt, machine, thread, sent
           FROM automation_fires WHERE state = 'pending' ORDER BY at, key",
    )?;
    let rows = statement.query_map([], |r| {
        let action: String = r.get(6)?;
        Ok(Pending {
            key: r.get(0)?,
            automation: AutomationId(r.get(1)?),
            project: ProjectId(r.get(2)?),
            at: r.get(3)?,
            reason: r.get(4)?,
            context: r.get(5)?,
            action: serde_json::from_str(&action)
                .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?,
            attempt: u32::try_from(r.get::<_, i64>(7)?).unwrap_or_default(),
            machine: r.get::<_, Option<String>>(8)?.map(MachineId),
            thread: r.get::<_, Option<String>>(9)?.map(ThreadId),
            sent: r.get::<_, i64>(10)? != 0,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// What to do now: reads the mirrors for events, claims due schedules, and lists the steps of
/// every fire still pending.
pub fn plan(core: &mut Core, now: Millis) -> crate::Result<Plan> {
    let mut plan = Plan::default();
    // What a crash between a mirror's commit and its feed left unread.
    let logs: Vec<LogId> = core.mirrors.keys().cloned().collect();
    for log in logs {
        plan.changed |= feed(core, &log, now)?;
    }
    let due: Vec<Row> = {
        let mut statement = core.conn().prepare(&format!(
            "{} WHERE next_at IS NOT NULL AND next_at <= ?1 AND paused = 0 ORDER BY next_at, id",
            super::ROW
        ))?;
        let rows = statement.query_map([now], super::row)?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for row in due {
        if let Some(slot) = row.next_at {
            claim_due(core, &row, slot, now)?;
            plan.changed = true;
        }
    }
    let next: Option<Millis> = core.conn().query_row(
        "SELECT min(next_at) FROM automations WHERE next_at IS NOT NULL AND paused = 0",
        [],
        |r| r.get(0),
    )?;
    if let Some(next) = next {
        plan.at(next);
    }
    for fire in pending(core.conn())? {
        step(core, fire, now, &mut plan)?;
    }
    if plan.changed {
        prune(core, now)?;
    }
    Ok(plan)
}

/// The text a fire sends: `text`, then what fired it.
fn with_context(text: &str, fire: &Pending) -> String {
    if fire.context.is_empty() {
        text.to_owned()
    } else {
        format!("{text}\n\n(Automation: {})", fire.context)
    }
}

fn step(core: &mut Core, fire: Pending, now: Millis, plan: &mut Plan) -> crate::Result<()> {
    // Given up only when nothing went out that may have landed: a create whose answer was lost
    // may have made the thread, so it is sent again (under its id) until it answers.
    let expired = now - fire.at > FIRE_TTL && !fire.sent && fire.thread.is_none();
    match &fire.action {
        Action::WakeSwarm { hint, captain } => {
            match captain {
                // Batches (H10): a named swarm is woken through its own inbox.
                Some(captain) => wake_named(core, &fire, hint, captain, now)?,
                None => wake(core, &fire, hint, now)?,
            }
            plan.changed = true;
        }
        // Batches (H10)
        Action::LaunchSwarm(batch) => {
            launch_batch(core, &fire, batch, now)?;
            plan.changed = true;
        }
        _ if expired => {
            settle(
                core,
                &fire.key,
                false,
                "gave up: nothing took it within a day",
                now,
            )?;
            plan.changed = true;
        }
        Action::StartThread { template } => {
            if let Some(thread) = &fire.thread {
                plan.jobs.push(Job::Send {
                    key: fire.key.clone(),
                    thread: thread.clone(),
                    text: with_context(&template.brief, &fire),
                    attempt: fire.attempt,
                    step: "brief",
                });
                return Ok(());
            }
            let machine = match &fire.machine {
                Some(machine) => machine.clone(),
                None => {
                    let on = match &template.machine {
                        Some(machine) => Place::Machine {
                            machine: machine.clone(),
                        },
                        // Batches (H10): a thread joining a named swarm goes where its agents run.
                        None => match template
                            .captain
                            .as_ref()
                            .map(|captain| crate::captain::place_for(core, captain, &fire.project))
                        {
                            Some(Ok(Some(machine))) => Place::Machine { machine },
                            Some(Err(error)) if error.code == ErrorCode::BadRequest => {
                                settle(core, &fire.key, false, &error.message, now)?;
                                plan.changed = true;
                                return Ok(());
                            }
                            _ => Place::Auto,
                        },
                    };
                    match core.place(&fire.project, &on) {
                        Ok(machine) => {
                            // Written down before anything is sent: a rerun goes to the same one.
                            let (key, chosen) = (fire.key.clone(), machine.clone());
                            core.write(Vec::new(), move |tx| {
                                tx.execute(
                                    "UPDATE automation_fires SET machine = ?2 WHERE key = ?1 AND machine IS NULL",
                                    params![key, chosen.as_str()],
                                )?;
                                Ok(())
                            })?;
                            machine
                        }
                        Err(error) if error.code == ErrorCode::BadRequest => {
                            settle(core, &fire.key, false, &error.message, now)?;
                            plan.changed = true;
                            return Ok(());
                        }
                        Err(_) => {
                            // No machine holds the project now: looked at again shortly.
                            plan.at(now + RETRY_MS);
                            return Ok(());
                        }
                    }
                }
            };
            let name = load(core.conn(), &fire.automation)?.map(|row| row.name);
            let title = template
                .title
                .clone()
                .map(|t| t.trim().to_owned())
                .filter(|t| !t.is_empty())
                .or(name)
                .unwrap_or_else(|| "Automation".into());
            mark_sent(core, &fire)?;
            plan.jobs.push(Job::Create {
                key: fire.key.clone(),
                project: fire.project.clone(),
                title: title.chars().take(120).collect(),
                model: template.model.clone(),
                machine,
            });
        }
        Action::ContinueThread { thread, message } => {
            mark_sent(core, &fire)?;
            plan.jobs.push(Job::Send {
                key: fire.key.clone(),
                thread: thread.clone(),
                text: with_context(message, &fire),
                attempt: fire.attempt,
                step: "send",
            });
        }
    }
    Ok(())
}

/// Notes, before a step goes out, that it may land.
fn mark_sent(core: &mut Core, fire: &Pending) -> crate::Result<()> {
    if fire.sent {
        return Ok(());
    }
    let key = fire.key.clone();
    core.write(Vec::new(), move |tx| {
        tx.execute("UPDATE automation_fires SET sent = 1 WHERE key = ?1", [key])?;
        Ok(())
    })?;
    Ok(())
}

/// Wakes the project's swarm for `fire`: an inbox event written with the fire's end, in one
/// transaction. With the swarm off the fire fails, saying so.
fn wake(core: &mut Core, fire: &Pending, hint: &str, now: Millis) -> crate::Result<()> {
    let on = crate::hub::load(core.conn(), &fire.project)?.is_some_and(|hub| hub.enabled);
    if !on {
        return settle(core, &fire.key, false, "this project's swarm is off", now);
    }
    let name = load(core.conn(), &fire.automation)?
        .map(|row| row.name)
        .unwrap_or_else(|| "An automation".into());
    let summary = format!("{name} fired: {}", fire.reason);
    let mut detail = String::new();
    if !hint.trim().is_empty() {
        detail.push_str(hint.trim());
    }
    if !fire.context.is_empty() {
        if !detail.is_empty() {
            detail.push_str("; ");
        }
        detail.push_str(&fire.context);
    }
    let (project, key) = (fire.project.clone(), fire.key.clone());
    let event = Event::Automation(auto::Event::Settled {
        key: key.clone(),
        state: auto::FireState::Done,
    });
    core.write(vec![event], move |tx| {
        crate::hub::inbox::insert(
            tx,
            &project,
            InboxKind::AutomationFired,
            None,
            None,
            &summary,
            &detail,
            &format!("auto:{key}"),
            now,
        )?;
        tx.execute(
            "UPDATE automation_fires SET state = 'done', done_at = ?2 WHERE key = ?1 AND state = 'pending'",
            params![key, now],
        )?;
        Ok(())
    })?;
    core.hub_signal().bump();
    Ok(())
}

// Batches (H10)
/// Wakes named swarm `captain` for `fire`: an inbox event in its own inbox, written with the
/// fire's end in one transaction. A swarm gone or archived fails the fire, saying so.
fn wake_named(
    core: &mut Core,
    fire: &Pending,
    hint: &str,
    captain: &ftll_protocol::captain::CaptainId,
    now: Millis,
) -> crate::Result<()> {
    let live = crate::captain::load(core.conn(), captain)?
        .filter(|row| row.project == fire.project)
        .is_some_and(|row| !row.archived);
    if !live {
        return settle(
            core,
            &fire.key,
            false,
            &format!("the swarm {captain} is gone or archived"),
            now,
        );
    }
    let name = load(core.conn(), &fire.automation)?
        .map(|row| row.name)
        .unwrap_or_else(|| "An automation".into());
    let summary = format!("{name} fired: {}", fire.reason);
    let detail = [hint.trim(), fire.context.as_str()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("; ");
    let (captain, key) = (captain.clone(), fire.key.clone());
    let event = Event::Automation(auto::Event::Settled {
        key: key.clone(),
        state: auto::FireState::Done,
    });
    core.write(vec![event], move |tx| {
        crate::captain::inbox::insert(
            tx,
            &captain,
            InboxKind::AutomationFired,
            None,
            None,
            &summary,
            &detail,
            &format!("auto:{key}"),
            now,
        )?;
        tx.execute(
            "UPDATE automation_fires SET state = 'done', done_at = ?2 WHERE key = ?1 AND state = 'pending'",
            params![key, now],
        )?;
        Ok(())
    })?;
    core.hub_signal().bump();
    Ok(())
}

/// The batch a fire launches: its id is made from the fire's key, so a fire carried out again
/// (a restart between the launch and the fire's end) launches the same batch once.
pub fn batch_of(key: &str) -> ftll_protocol::swarm::BatchId {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in key.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    ftll_protocol::swarm::BatchId(format!("auto-{hash:016x}"))
}

/// Launches `fire`'s batch and ends the fire: done with the batch's id, or failed saying why.
fn launch_batch(
    core: &mut Core,
    fire: &Pending,
    batch: &auto::BatchAction,
    now: Millis,
) -> crate::Result<()> {
    let name = load(core.conn(), &fire.automation)?
        .map(|row| row.name)
        .unwrap_or_else(|| "Automation".into());
    let id = batch_of(&fire.key);
    let launch = batch.launch(id.clone(), fire.project.clone(), &name);
    let by = format!("automation:{}", fire.automation);
    match crate::swarm::launch(core, launch, &by, now) {
        Ok(()) => settle(core, &fire.key, true, &format!("launched batch {id}"), now),
        // The commander's own failure: the fire stays pending and the next plan tries again.
        Err(error) if matches!(error.code, ErrorCode::Internal) => {
            tracing::error!(key = %fire.key, %error, "an automation's batch couldn't be launched yet");
            Ok(())
        }
        Err(error) => settle(core, &fire.key, false, &error.message, now),
    }
}

/// Ends fire `key` as done or failed, with `message`.
fn settle(core: &mut Core, key: &str, done: bool, message: &str, now: Millis) -> crate::Result<()> {
    let state = if done {
        auto::FireState::Done
    } else {
        auto::FireState::Failed
    };
    let key = key.to_owned();
    let message = message.to_owned();
    let event = Event::Automation(auto::Event::Settled {
        key: key.clone(),
        state,
    });
    core.write(vec![event], move |tx| {
        tx.execute(
            "UPDATE automation_fires SET state = ?2, message = ?3, done_at = ?4 WHERE key = ?1 AND state = 'pending'",
            params![key, if done { "done" } else { "failed" }, message, now],
        )?;
        Ok(())
    })?;
    core.scheduler_signal().bump();
    Ok(())
}

/// Drops settled fires and agents' spent timers older than a month.
fn prune(core: &mut Core, now: Millis) -> crate::Result<()> {
    core.conn().execute(
        "DELETE FROM automation_fires WHERE at < ?1 AND state != 'pending'",
        [now - KEEP_MS],
    )?;
    core.conn().execute(
        "DELETE FROM automations WHERE owner IS NOT NULL AND next_at IS NULL AND kind = 'schedule'
           AND updated < ?1 AND created < ?1",
        [now - KEEP_MS],
    )?;
    Ok(())
}

// Records

/// Errors that say the step can't go now but may later, under the same id.
fn retryable(code: ErrorCode) -> bool {
    matches!(
        code,
        ErrorCode::Unreachable | ErrorCode::Backend | ErrorCode::Internal
    )
}

/// Records how `job` went. Returns whether it went: false backs the driver off before it tries
/// again.
pub fn record(
    core: &mut Core,
    job: &Job,
    outcome: Result<Reply, RpcError>,
    online: bool,
    now: Millis,
) -> crate::Result<bool> {
    let held: Option<(String, String, u32)> = core
        .conn()
        .query_row(
            "SELECT state, action, attempt FROM automation_fires WHERE key = ?1",
            [job.key()],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    u32::try_from(r.get::<_, i64>(2)?).unwrap_or_default(),
                ))
            },
        )
        .optional()?;
    let Some((state, action, attempt)) = held else {
        return Ok(true);
    };
    if state != "pending" {
        return Ok(true);
    }
    let key = job.key().to_owned();
    match job {
        Job::Create { .. } => match outcome {
            Ok(Reply::Thread { thread }) => {
                let id = thread.id.clone();
                // Batches (H10): a thread for a named swarm joins its agents.
                let joins = match serde_json::from_str::<Action>(&action) {
                    Ok(Action::StartThread { template }) => template.captain,
                    _ => None,
                };
                core.write(Vec::new(), move |tx| {
                    tx.execute(
                        "UPDATE automation_fires SET thread = ?2 WHERE key = ?1 AND thread IS NULL",
                        params![key, id.as_str()],
                    )?;
                    if let Some(captain) = &joins {
                        tx.execute(
                            "INSERT OR IGNORE INTO captain_crew (thread, captain, member, at) VALUES (?1, ?2, 1, ?3)",
                            params![id.as_str(), captain.as_str(), now],
                        )?;
                    }
                    Ok(())
                })?;
                core.scheduler_signal().bump();
                Ok(true)
            }
            Ok(other) => {
                settle(
                    core,
                    &key,
                    false,
                    &format!("thread.create answered {other:?}"),
                    now,
                )?;
                Ok(true)
            }
            Err(error) if error.code == ErrorCode::Unreachable => {
                // Its machine offline: not sent. An automation that let placement choose is
                // placed again, on a machine that is online if one holds the project. Online, the
                // link dropped mid-send and it may have landed: the same id goes again.
                let chosen = matches!(
                    serde_json::from_str::<Action>(&action),
                    Ok(Action::StartThread { template }) if template.machine.is_some()
                );
                if !online {
                    core.write(Vec::new(), move |tx| {
                        let sql = if chosen {
                            "UPDATE automation_fires SET sent = 0 WHERE key = ?1"
                        } else {
                            "UPDATE automation_fires SET sent = 0, machine = NULL WHERE key = ?1"
                        };
                        tx.execute(sql, [key])?;
                        Ok(())
                    })?;
                }
                Ok(false)
            }
            Err(error) if retryable(error.code) => Ok(false),
            Err(error) => {
                settle(core, &key, false, &error.message, now)?;
                Ok(true)
            }
        },
        Job::Send { attempt: tried, .. } => {
            if *tried != attempt {
                return Ok(true);
            }
            match outcome {
                Ok(Reply::MessageSent { .. }) => {
                    settle(core, &key, true, "", now)?;
                    Ok(true)
                }
                Ok(Reply::Queued { machine, .. }) => {
                    settle(core, &key, true, &format!("queued until {machine} is back"), now)?;
                    Ok(true)
                }
                // The thread was working: its queue sends it when the run ends.
                Ok(Reply::MessageQueued { .. }) => {
                    settle(core, &key, true, "queued behind the thread's current turn", now)?;
                    Ok(true)
                }
                Ok(other) => {
                    settle(
                        core,
                        &key,
                        false,
                        &format!("message.send answered {other:?}"),
                        now,
                    )?;
                    Ok(true)
                }
                Err(error) if retryable(error.code) => Ok(false),
                // Refused (the thread busy): the next try needs an id of its own, since the
                // satellite keeps this refusal for this one.
                Err(error) if error.code == ErrorCode::Conflict => {
                    core.write(Vec::new(), move |tx| {
                        tx.execute(
                            "UPDATE automation_fires SET attempt = attempt + 1, sent = 0 WHERE key = ?1",
                            [key],
                        )?;
                        Ok(())
                    })?;
                    Ok(false)
                }
                Err(error) => {
                    settle(core, &key, false, &error.message, now)?;
                    Ok(true)
                }
            }
        }
    }
}

/// One fire as [`audit`] gives it: its key, state, thread and time.
pub type Audited = (String, String, Option<String>, Millis);

/// Every fire's key, state and thread, for checks.
#[doc(hidden)]
pub fn audit(core: &Core) -> crate::Result<Vec<Audited>> {
    let mut statement = core
        .conn()
        .prepare("SELECT key, state, thread, at FROM automation_fires ORDER BY at, key")?;
    let rows = statement.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
