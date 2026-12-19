//! The hub's wake loop, for captains: [`plan`] says what to do now under the core's lock,
//! [`execute`] does it through the router, and [`started`] and [`sent`] record what it came to.
//! The steps are the hub's ([`crate::hub::wake`]), with the same breaker, rotation and message:
//!
//! 1. A stopping alert holds everything until a person resets it or its time passes.
//! 2. With no orchestrator thread (or one being made), it is placed and made under a request id
//!    fixed before it is sent (`captain/<id>/thread/<n>`), on a machine fixed with it. A refusal
//!    tries again under the next (`captain/<id>/thread/<n>/<try>`).
//! 3. While the captain works, nothing goes to it.
//! 4. A wake claimed and not yet taken is sent again under the same id
//!    (`captain/<id>/wake/<wake>/<try>`); a refusal tries again under the next.
//! 5. Pending events wake it once the oldest has waited `coalesce_ms` (a person's at once), if the
//!    breaker lets them, claimed in one transaction before anything is sent. A wake due to rotate
//!    first makes a fresh orchestrator thread and goes to it with the rotation brief.
//!
//! Orchestrator threads a delete left are removed here too, each once (`captain/<id>/delete/...`).

use std::sync::Arc;

use ftll_protocol::captain::{self as wire, CaptainId};
use ftll_protocol::hub::{Alert, AlertKind, InboxEvent, Wake};
use ftll_protocol::placement::{self, Delivery, Place};
use ftll_protocol::{Command, ErrorCode, Event, MachineId, Millis, Reply, RequestId, RpcError, ThreadId};
use rusqlite::{OptionalExtension, params};

use super::{Row, count, crew, inbox, load, place_captain, rows};
use crate::core::Core;
use crate::hub::breaker::{self, Past, Verdict};
use crate::hub::rotation::{self, Rotate};
use crate::hub::{Placing, busy, run_outcome, turns};
use crate::server::{Commander, router};

/// The most inbox events one wake carries.
const BATCH_MAX: usize = 50;

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    // Commander errands (C1)
    Errand {
        job: crate::chief::errand::Job,
        step: crate::chief::errand::Step,
    },
    /// Make the orchestrator thread `placing` describes.
    Create {
        captain: CaptainId,
        project: ftll_protocol::ProjectId,
        placing: Placing,
        title: String,
    },
    /// Send wake `wake` to the captain.
    Send {
        wake: i64,
        attempt: u32,
        thread: ThreadId,
        request: RequestId,
        text: String,
    },
    /// Remove an orchestrator thread of a deleted captain.
    Delete { captain: CaptainId, thread: ThreadId },
}

impl Action {
    pub fn key(&self) -> String {
        match self {
            Action::Errand { job, .. } => format!("errand:{}", job.id),
            Action::Create { captain, .. } => format!("captain:{captain}"),
            Action::Send { wake, .. } => format!("captain-wake:{wake}"),
            Action::Delete { thread, .. } => format!("captain-delete:{thread}"),
        }
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Plan {
    pub actions: Vec<Action>,
    pub next: Option<Millis>,
    pub changed: bool,
}

impl Plan {
    pub(crate) fn at(&mut self, at: Millis) {
        self.next = Some(self.next.map_or(at, |next| next.min(at)));
    }
}

fn thread_request(captain: &CaptainId, n: u32, attempt: u32) -> RequestId {
    crate::hub::attempt_request(format!("captain/{captain}/thread/{n}"), attempt)
}

fn wake_request(captain: &CaptainId, wake: i64, attempt: u32) -> RequestId {
    RequestId(format!("captain/{captain}/wake/{wake}/{attempt}"))
}

/// `captain`'s latest wakes, newest first.
pub fn wakes(conn: &rusqlite::Connection, captain: &CaptainId, limit: usize) -> crate::Result<Vec<Wake>> {
    let mut statement = conn.prepare(
        "SELECT id, at, pm, events, sources, state, rotation FROM captain_wakes
          WHERE captain = ?1 ORDER BY id DESC LIMIT ?2",
    )?;
    let rows = statement.query_map(params![captain.as_str(), limit as i64], |r| {
        Ok(Wake {
            id: u64::try_from(r.get::<_, i64>(0)?).unwrap_or_default(),
            at: r.get(1)?,
            thread: ThreadId(r.get::<_, Option<String>>(2)?.unwrap_or_default()),
            events: count(r.get(3)?),
            sources: serde_json::from_str(&r.get::<_, String>(4)?).unwrap_or_default(),
            state: match r.get::<_, String>(5)?.as_str() {
                "sending" => ftll_protocol::hub::WakeState::Sending,
                "sent" => ftll_protocol::hub::WakeState::Sent,
                "failed" => ftll_protocol::hub::WakeState::Failed,
                _ => ftll_protocol::hub::WakeState::Done,
            },
            rotation: r.get::<_, i64>(6)? != 0,
            summaries: Vec::new(),
        })
    })?;
    let mut wakes: Vec<Wake> = rows.collect::<rusqlite::Result<_>>()?;
    let mut statement =
        conn.prepare("SELECT summary FROM captain_inbox WHERE wake = ?1 ORDER BY id LIMIT 5")?;
    for wake in &mut wakes {
        let rows = statement.query_map([wake.id as i64], |r| r.get(0))?;
        wake.summaries = rows.collect::<rusqlite::Result<_>>()?;
    }
    Ok(wakes)
}

/// What to do now, claiming any wake that is due.
pub fn plan(core: &mut Core, now: Millis) -> crate::Result<Plan> {
    let mut plan = Plan::default();
    let logs: Vec<ftll_protocol::LogId> = core.mirrors.keys().cloned().collect();
    for log in logs {
        plan.changed |= inbox::feed(core, &log, now)?;
    }
    crate::chief::guard::resume_due(core, now, &mut plan)?;
    crate::chief::errand::plan(core, now, &mut plan)?;
    // The Chief of Staff (C1): its follow-ups that are due become its inbox events first.
    if let Some(next) = crate::chief::follow_ups_due(core, now)? {
        plan.at(next);
    }
    for row in rows(core.conn())?.into_iter().filter(|row| !row.archived) {
        plan_one(core, row, now, &mut plan)?;
    }
    let deleting: Vec<(String, String)> = {
        let mut statement = core
            .conn()
            .prepare("SELECT captain, thread FROM captain_deleting ORDER BY at, thread LIMIT 50")?;
        let rows = statement.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for (captain, thread) in deleting {
        plan.actions.push(Action::Delete {
            captain: CaptainId(captain),
            thread: ThreadId(thread),
        });
    }
    Ok(plan)
}

fn title(row: &Row) -> String {
    row.name.clone()
}

fn plan_one(core: &mut Core, mut row: Row, now: Millis, plan: &mut Plan) -> crate::Result<()> {
    let id = row.id.clone();
    // The Chief of Staff (C1): paused, it is not woken; its events wait.
    if id.as_str() == crate::chief::ID && crate::chief::guard::paused(core.conn())?.is_some() {
        return Ok(());
    }
    // An orchestrator thread deleted from its machine is replaced.
    if let Some(thread) = &row.thread
        && row.placing.is_none()
        && core.thread_log(thread).is_none()
    {
        core.write(Vec::new(), |tx| {
            tx.execute("UPDATE captains SET thread = NULL WHERE id = ?1", [id.as_str()])?;
            tx.execute(
                "UPDATE captain_wakes SET pm = NULL WHERE captain = ?1 AND state = 'sending'",
                [id.as_str()],
            )?;
            Ok(())
        })?;
        row.thread = None;
        plan.changed = true;
    }
    if let Some(alert) = row.alert.clone().filter(|alert| alert.kind.stops()) {
        match alert.until {
            Some(until) if now >= until => {
                core.write(Vec::new(), |tx| {
                    tx.execute("UPDATE captains SET alert = NULL WHERE id = ?1", [id.as_str()])?;
                    Ok(())
                })?;
                plan.changed = true;
            }
            Some(until) => {
                plan.at(until);
                return Ok(());
            }
            None => return Ok(()),
        }
    }
    if let Some(placing) = row.placing.clone() {
        plan.actions.push(Action::Create {
            title: title(&row),
            captain: id,
            project: row.project.clone(),
            placing,
        });
        return Ok(());
    }
    let Some(thread) = row.thread.clone() else {
        let Ok(machine) = place_captain(core, &row) else {
            return Ok(());
        };
        let placing = Placing {
            request: thread_request(&id, row.sessions + 1, 0),
            machine,
            model: row.settings.model.clone(),
            reason: "start".into(),
            attempt: 0,
        };
        let json = serde_json::to_string(&placing)?;
        core.write(Vec::new(), |tx| {
            tx.execute(
                "UPDATE captains SET placing = ?2 WHERE id = ?1",
                params![id.as_str(), json],
            )?;
            Ok(())
        })?;
        plan.changed = true;
        plan.actions.push(Action::Create {
            title: title(&row),
            captain: id,
            project: row.project.clone(),
            placing,
        });
        return Ok(());
    };
    if busy(core, &thread)? {
        return Ok(());
    }
    let sending: Option<(i64, u32, String)> = core
        .conn()
        .query_row(
            "SELECT id, attempt, text FROM captain_wakes
              WHERE captain = ?1 AND state = 'sending' AND pm IS NOT NULL ORDER BY id LIMIT 1",
            [id.as_str()],
            |r| Ok((r.get(0)?, count(r.get(1)?), r.get(2)?)),
        )
        .optional()?;
    if let Some((wake, attempt, text)) = sending {
        plan.actions.push(Action::Send {
            request: wake_request(&id, wake, attempt),
            wake,
            attempt,
            thread,
            text,
        });
        return Ok(());
    }
    let sent: Option<(i64, Option<String>)> = core
        .conn()
        .query_row(
            "SELECT id, run FROM captain_wakes WHERE captain = ?1 AND state = 'sent' ORDER BY id LIMIT 1",
            [id.as_str()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((_, run)) = sent {
        if let Some(run) = run
            && let Some(status) = run_outcome(core, &thread, &run)?
        {
            settle(core, &id, &run, &status, now)?;
            plan.changed = true;
        }
        return Ok(());
    }
    let waiting = inbox::pending(core.conn(), &id, BATCH_MAX)?;
    let Some(oldest) = waiting.first() else {
        return Ok(());
    };
    let human = waiting.iter().any(|event| event.kind.human());
    let due = if human {
        oldest.at
    } else {
        oldest.at + i64::try_from(row.settings.coalesce_ms()).unwrap_or(i64::MAX)
    };
    if now < due {
        plan.at(due);
        return Ok(());
    }
    let mut sources: Vec<ThreadId> = waiting.iter().filter_map(|e| e.thread.clone()).collect();
    sources.sort();
    sources.dedup();
    if !human {
        let past = churn(core.conn(), &id, now)?;
        let named: Vec<(ThreadId, String)> = sources
            .iter()
            .map(|source| {
                let title = crate::hub::mirrored(core, source)
                    .map(|t| t.title)
                    .filter(|t| !t.trim().is_empty());
                (
                    source.clone(),
                    title.unwrap_or_else(|| "One of its agents".into()),
                )
            })
            .collect();
        if let Verdict::Trip(alert) = breaker::check(&past, &named, now, row.settings.wakes_per_hour()) {
            trip(core, &id, alert.clone())?;
            if let Some(until) = alert.until {
                plan.at(until);
            }
            plan.changed = true;
            return Ok(());
        }
    }
    let rotate = rotation::due(
        &row.settings,
        turns(core, &thread)?,
        row.session_started,
        row.model.as_deref(),
        row.pm_failures,
        now,
    )
    .and_then(|rotate| {
        Some((
            rotate,
            place_captain(core, &row).ok().or_else(|| row.machine.clone())?,
        ))
    });
    claim(core, &row, &thread, &waiting, sources, !human, rotate, now)?;
    plan.changed = true;
    let row = load(core.conn(), &id)?.unwrap_or(row);
    plan_one(core, row, now, plan)
}

fn settle(core: &mut Core, captain: &CaptainId, run: &str, status: &str, now: Millis) -> crate::Result<()> {
    let outcome = match status {
        "completed" => ftll_protocol::RunOutcome::Completed,
        "failed" => ftll_protocol::RunOutcome::Failed {
            message: String::new(),
        },
        _ => ftll_protocol::RunOutcome::Interrupted {
            reason: String::new(),
        },
    };
    let Some(finish) = inbox::plan_finish(core.conn(), captain, Some(run), &outcome, now)? else {
        return Ok(());
    };
    core.write(Vec::new(), move |tx| finish.write(tx))?;
    Ok(())
}

fn churn(conn: &rusqlite::Connection, captain: &CaptainId, now: Millis) -> crate::Result<Vec<Past>> {
    let mut statement = conn.prepare(
        "SELECT at, sources FROM captain_wakes WHERE captain = ?1 AND churn = 1 AND at > ?2 ORDER BY id",
    )?;
    let rows = statement.query_map(params![captain.as_str(), now - breaker::HOUR_MS], |r| {
        Ok(Past {
            at: r.get(0)?,
            sources: serde_json::from_str(&r.get::<_, String>(1)?).unwrap_or_default(),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn trip(core: &mut Core, captain: &CaptainId, alert: Alert) -> crate::Result<()> {
    let json = serde_json::to_string(&alert)?;
    let event = Event::Captain(wire::Event::Tripped {
        captain: captain.clone(),
        alert,
    });
    core.write(vec![event], |tx| {
        tx.execute(
            "UPDATE captains SET alert = ?2 WHERE id = ?1",
            params![captain.as_str(), json],
        )?;
        Ok(())
    })?;
    Ok(())
}

/// The message one wake sends: the hub's batch, read from the captain's inbox.
fn batch(conn: &rusqlite::Connection, events: &[InboxEvent]) -> crate::Result<String> {
    use ftll_protocol::hub::inbox::{WAKE_CLOSE, WAKE_OPEN, wake_line};
    let mut text = format!("{WAKE_OPEN} events=\"{}\">\n", events.len());
    let mut statement = conn.prepare("SELECT detail FROM captain_inbox WHERE id = ?1")?;
    for event in events {
        let detail: String = statement
            .query_row([i64::try_from(event.id).unwrap_or_default()], |r| r.get(0))
            .optional()?
            .unwrap_or_default();
        text.push_str(&wake_line(event.kind, &event.summary, &detail));
    }
    text.push_str(WAKE_CLOSE);
    text.push_str(
        "\nRead what you need with ftll_thread (read, wait), then decide what happens next. Keep your plan in \
         NOTES.md with captain_drive.",
    );
    Ok(text)
}

/// The first message of a fresh orchestrator session.
fn brief(core: &Core, row: &Row, previous: Option<(&str, u32)>) -> crate::Result<String> {
    let project = core.project(&row.project)?.map(|p| p.name).unwrap_or_default();
    let crew = crew(core, &row.id, 50)?;
    let mut text = rotation::brief(&project, &row.settings, previous, &crew);
    text = text.replacen(
        &format!("You are the orchestrator of project \"{project}\""),
        &format!(
            "You are \"{}\", an orchestrator in project \"{project}\" with its own threads and Drive",
            row.name
        ),
        1,
    );
    Ok(text)
}

#[expect(
    clippy::too_many_arguments,
    reason = "the wake's row, thread, waiting events and rotation, read in one transaction"
)]
fn claim(
    core: &mut Core,
    row: &Row,
    thread: &ThreadId,
    waiting: &[InboxEvent],
    sources: Vec<ThreadId>,
    churn: bool,
    rotate: Option<(Rotate, MachineId)>,
    now: Millis,
) -> crate::Result<()> {
    let id = row.id.clone();
    let mut text = batch(core.conn(), waiting)?;
    let mut placing = None;
    let mut alert = None;
    if let Some((rotate, machine)) = &rotate {
        let previous = turns(core, thread)?;
        text = format!("{}\n{text}", brief(core, row, Some((thread.as_str(), previous)))?);
        let model = match rotate {
            Rotate::Fallback { model } => {
                alert = Some(Alert {
                    kind: AlertKind::Fallback,
                    message: format!(
                        "Its model failed {} turns in a row, so it moved to {model}.",
                        row.pm_failures
                    ),
                    at: now,
                    until: None,
                });
                Some(model.clone())
            }
            Rotate::Age => row.model.clone().or_else(|| row.settings.model.clone()),
        };
        placing = Some(Placing {
            request: thread_request(&id, row.sessions + 1, 0),
            machine: machine.clone(),
            model,
            reason: rotate.reason().into(),
            attempt: 0,
        });
    }
    let ids: Vec<i64> = waiting
        .iter()
        .map(|e| i64::try_from(e.id).unwrap_or_default())
        .collect();
    let sources = serde_json::to_string(&sources)?;
    let placing = placing.map(|p| serde_json::to_string(&p)).transpose()?;
    let alert = alert.map(|a| serde_json::to_string(&a)).transpose()?;
    let target = rotate.is_none().then(|| thread.as_str().to_owned());
    core.write(Vec::new(), move |tx| {
        tx.execute(
            "INSERT INTO captain_wakes (captain, pm, at, sources, events, churn, text, rotation, state)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'sending')",
            params![
                id.as_str(),
                target,
                now,
                sources,
                ids.len() as i64,
                i64::from(churn),
                text,
                i64::from(placing.is_some())
            ],
        )?;
        let wake = tx.last_insert_rowid();
        for event in ids {
            tx.execute(
                "UPDATE captain_inbox SET wake = ?2 WHERE id = ?1 AND wake IS NULL",
                params![event, wake],
            )?;
        }
        if let Some(placing) = placing {
            tx.execute(
                "UPDATE captains SET placing = ?2 WHERE id = ?1",
                params![id.as_str(), placing],
            )?;
        }
        if let Some(alert) = alert {
            tx.execute(
                "UPDATE captains SET alert = ?2 WHERE id = ?1",
                params![id.as_str(), alert],
            )?;
        }
        Ok(())
    })?;
    Ok(())
}

/// Records how making the orchestrator thread `placing` describes went.
pub fn started(
    core: &mut Core,
    captain: &CaptainId,
    placing: &Placing,
    outcome: Result<Reply, RpcError>,
    online: bool,
    now: Millis,
) -> crate::Result<()> {
    let Some(row) = load(core.conn(), captain)? else {
        return Ok(());
    };
    if row.placing.as_ref() != Some(placing) {
        return Ok(());
    }
    match outcome {
        Ok(Reply::Thread { thread }) => {
            let event = Event::Captain(wire::Event::Started {
                captain: captain.clone(),
                thread: thread.id.clone(),
                machine: placing.machine.clone(),
                reason: placing.reason.clone(),
            });
            let (captain, placing) = (captain.clone(), placing.clone());
            core.write(vec![event], move |tx| {
                tx.execute(
                    "UPDATE captains SET thread = ?2, machine = ?3, model = ?4, session_started = ?5,
                       sessions = sessions + 1, placing = NULL, pm_failures = 0, updated = ?5
                     WHERE id = ?1",
                    params![
                        captain.as_str(),
                        thread.id.as_str(),
                        placing.machine.as_str(),
                        placing.model,
                        now
                    ],
                )?;
                tx.execute(
                    "INSERT OR IGNORE INTO captain_sessions (thread, captain, machine, model, reason, at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        thread.id.as_str(),
                        captain.as_str(),
                        placing.machine.as_str(),
                        placing.model,
                        placing.reason,
                        now
                    ],
                )?;
                tx.execute(
                    "UPDATE captain_wakes SET pm = ?2 WHERE captain = ?1 AND pm IS NULL AND state = 'sending'",
                    params![captain.as_str(), thread.id.as_str()],
                )?;
                Ok(())
            })?;
        }
        Ok(_) => {}
        Err(error) if error.code == ErrorCode::Unreachable && !online => {
            let captain = captain.clone();
            core.write(Vec::new(), move |tx| {
                tx.execute(
                    "UPDATE captains SET placing = NULL WHERE id = ?1",
                    [captain.as_str()],
                )?;
                Ok(())
            })?;
        }
        // The machine keeps a refusal for its request id: the next try goes under the next id.
        Err(error) if Placing::refused(&error) => {
            let next = placing.retry(|attempt| thread_request(captain, row.sessions + 1, attempt));
            let (captain, json) = (captain.clone(), serde_json::to_string(&next)?);
            core.write(Vec::new(), move |tx| {
                tx.execute(
                    "UPDATE captains SET placing = ?2 WHERE id = ?1",
                    params![captain.as_str(), json],
                )?;
                Ok(())
            })?;
        }
        Err(_) => {}
    }
    Ok(())
}

/// Records how sending wake `wake` (try `attempt`) went. Returns whether it went.
pub fn sent(
    core: &mut Core,
    wake: i64,
    attempt: u32,
    outcome: Result<Reply, RpcError>,
    now: Millis,
) -> crate::Result<bool> {
    let held: Option<(String, String, u32, Option<String>)> = core
        .conn()
        .query_row(
            "SELECT captain, state, attempt, pm FROM captain_wakes WHERE id = ?1",
            [wake],
            |r| Ok((r.get(0)?, r.get(1)?, count(r.get(2)?), r.get(3)?)),
        )
        .optional()?;
    let Some((captain, state, current, thread)) = held else {
        return Ok(true);
    };
    if state != "sending" || current != attempt {
        return Ok(true);
    }
    let captain = CaptainId(captain);
    match outcome {
        Ok(Reply::MessageSent { run, .. }) => {
            let run = run.as_str().to_owned();
            let recorded = run.clone();
            core.write(Vec::new(), move |tx| {
                tx.execute(
                    "UPDATE captain_wakes SET state = 'sent', run = ?2 WHERE id = ?1",
                    params![wake, recorded],
                )?;
                Ok(())
            })?;
            if let Some(thread) = thread.map(ThreadId)
                && let Some(status) = run_outcome(core, &thread, &run)?
            {
                settle(core, &captain, &run, &status, now)?;
            }
            Ok(true)
        }
        Ok(Reply::Queued { .. } | Reply::MessageQueued { .. }) => {
            core.write(Vec::new(), move |tx| {
                tx.execute("UPDATE captain_wakes SET state = 'sent' WHERE id = ?1", [wake])?;
                Ok(())
            })?;
            Ok(true)
        }
        Err(error) if error.code == ErrorCode::Unreachable => Ok(false),
        Ok(_) | Err(_) => {
            core.write(Vec::new(), move |tx| {
                tx.execute(
                    "UPDATE captain_wakes SET attempt = attempt + 1 WHERE id = ?1",
                    [wake],
                )?;
                Ok(())
            })?;
            Ok(false)
        }
    }
}

/// Does one planned action and records how it went. Returns whether it went.
pub async fn execute(commander: &Arc<Commander>, action: Action) -> bool {
    match action {
        Action::Errand { job, step } => crate::chief::errand::execute(commander, job, step).await,
        Action::Create {
            captain,
            project,
            placing,
            title,
        } => {
            let create = Command::Placement(placement::Command::ThreadCreate {
                project,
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
                tracing::warn!(%captain, machine = %placing.machine, %error, "could not make the named swarm's thread yet");
            }
            let recorded = commander
                .with(move |inner| {
                    started(
                        &mut inner.core,
                        &captain,
                        &placing,
                        outcome,
                        online,
                        ftll_store::now(),
                    )
                })
                .await;
            if let Err(error) = recorded {
                tracing::error!(%error, "could not record the named swarm's thread");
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
            let recorded = commander
                .with(move |inner| sent(&mut inner.core, wake, attempt, outcome, ftll_store::now()))
                .await;
            match recorded {
                Ok(went) => went,
                Err(error) => {
                    tracing::error!(%error, "could not record a named swarm's wake");
                    false
                }
            }
        }
        Action::Delete { captain, thread } => {
            let request = RequestId(format!("captain/{captain}/delete/{thread}"));
            let delete = Command::ThreadDelete {
                thread: thread.clone(),
            };
            let delivery = Delivery::WhenOnline {
                ttl: crate::tools::thread::AGENT_TTL,
            };
            let outcome = router::command(commander, request, delete, delivery).await;
            // Accepted, queued for its machine, or gone already: done here. Anything else is
            // tried again.
            let done = match &outcome {
                Ok(_) => true,
                Err(error) => error.code == ErrorCode::NotFound,
            };
            if !done {
                return false;
            }
            let recorded = commander
                .with(move |inner| {
                    inner.core.write(Vec::new(), move |tx| {
                        tx.execute(
                            "DELETE FROM captain_deleting WHERE thread = ?1",
                            [thread.as_str()],
                        )?;
                        Ok(())
                    })
                })
                .await;
            recorded.is_ok()
        }
    }
}
