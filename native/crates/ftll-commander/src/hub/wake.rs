//! The wake loop's decisions and records: [`plan`] says what to do now, under the core's lock;
//! [`pm_outcome`] and [`sent`] record what doing it came to. All of it is a function of the
//! core and a clock, so the simulation drives it exactly as the driver does.
//!
//! For each hub that is on, in order:
//! 1. A stopping alert holds everything until a person resets it or its time passes.
//! 2. With no PM thread (or one being made), the PM is placed and made, under a request id fixed
//!    before it is sent (`hub/<project>/pm/<n>`), on a machine fixed with it, so a rerun after a
//!    crash makes nothing twice.
//! 3. While the PM works, nothing goes to it: the next wake waits for its turn to end.
//! 4. A wake claimed and not yet taken is sent again, under the same id (`.../wake/<id>/<try>`),
//!    which the satellite's receipts answer with what happened the first time. A refusal (the
//!    PM busy after all) tries again under the next id.
//! 5. Pending inbox events wake the PM once the oldest has waited `coalesce_ms` (a person's at
//!    once), if the breaker lets them. The wake is claimed (its row, its text, its events marked)
//!    in one transaction before anything is sent. A wake due to rotate first makes a fresh PM
//!    thread, then goes to it with the rotation brief ahead of the batch.

use ftll_protocol::hub::{self, Alert, AlertKind, InboxEvent};
use ftll_protocol::{ErrorCode, Event, MachineId, Millis, ProjectId, Reply, RequestId, RpcError, ThreadId};
use rusqlite::{OptionalExtension, params};

use super::breaker::{self, Past, Verdict};
use super::rotation::{self, Rotate};
use super::{Placing, Row, busy, inbox, load, pending, rows, run_outcome, turns, workers};
use crate::core::Core;

/// The most inbox events one wake carries.
const BATCH_MAX: usize = 50;

/// What the driver does next.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Make the PM thread `placing` describes.
    CreatePm {
        project: ProjectId,
        placing: Placing,
        title: String,
    },
    /// Send wake `wake` to the PM.
    Send {
        project: ProjectId,
        wake: i64,
        attempt: u32,
        thread: ThreadId,
        request: RequestId,
        text: String,
    },
}

impl Action {
    /// What two plans asking for the same work share, so it runs once at a time.
    pub fn key(&self) -> String {
        match self {
            Action::CreatePm { project, .. } => format!("pm:{project}"),
            Action::Send { wake, .. } => format!("wake:{wake}"),
        }
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Plan {
    pub actions: Vec<Action>,
    /// When to plan again with nothing else happening: a batch coming due, a cooldown ending.
    pub next: Option<Millis>,
    /// The plan changed a hub (a claim, a trip): subscribers should look again.
    pub changed: bool,
}

impl Plan {
    fn at(&mut self, at: Millis) {
        self.next = Some(self.next.map_or(at, |next| next.min(at)));
    }
}

fn pm_request(project: &ProjectId, n: u32, attempt: u32) -> RequestId {
    super::attempt_request(format!("hub/{project}/pm/{n}"), attempt)
}

fn wake_request(project: &ProjectId, wake: i64, attempt: u32) -> RequestId {
    RequestId(format!("hub/{project}/wake/{wake}/{attempt}"))
}

fn title(core: &Core, project: &ProjectId) -> crate::Result<String> {
    let name = core.project(project)?.map(|p| p.name).unwrap_or_default();
    Ok(format!("{name} swarm").trim().to_owned())
}

/// Where the next PM thread of `row`'s hub goes.
fn place(core: &Core, row: &Row) -> Result<MachineId, RpcError> {
    core.place_pinned(&row.project, row.settings.machine.as_ref())
}

/// What to do now, claiming any wake that is due.
pub fn plan(core: &mut Core, now: Millis) -> crate::Result<Plan> {
    let mut plan = Plan::default();
    // What a crash between a mirror's commit and its feed left unfed.
    let logs: Vec<ftll_protocol::LogId> = core.mirrors.keys().cloned().collect();
    for log in logs {
        plan.changed |= inbox::feed(core, &log, now)?;
    }
    for row in rows(core.conn())?
        .into_iter()
        .filter(|row| row.enabled && !row.paused)
    {
        if !crate::feedback::cleanup::quiet(core.conn(), &row.project)? {
            plan_one(core, row, now, &mut plan)?;
        }
    }
    Ok(plan)
}

fn plan_one(core: &mut Core, mut row: Row, now: Millis, plan: &mut Plan) -> crate::Result<()> {
    let project = row.project.clone();
    // A PM thread deleted from its machine is replaced; wakes on their way to it go to the next.
    if let Some(pm) = &row.pm
        && row.placing.is_none()
        && core.thread_log(pm).is_none()
    {
        core.write(Vec::new(), |tx| {
            tx.execute("UPDATE hubs SET pm = NULL WHERE project = ?1", [project.as_str()])?;
            tx.execute(
                "UPDATE hub_wakes SET pm = NULL WHERE project = ?1 AND state = 'sending'",
                [project.as_str()],
            )?;
            Ok(())
        })?;
        row.pm = None;
        plan.changed = true;
    }
    if let Some(alert) = row.alert.clone().filter(|alert| alert.kind.stops()) {
        match alert.until {
            Some(until) if now >= until => {
                core.write(Vec::new(), |tx| {
                    tx.execute(
                        "UPDATE hubs SET alert = NULL WHERE project = ?1",
                        [project.as_str()],
                    )?;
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
        plan.actions.push(Action::CreatePm {
            title: title(core, &project)?,
            project,
            placing,
        });
        return Ok(());
    }
    let Some(pm) = row.pm.clone() else {
        let Ok(machine) = place(core, &row) else {
            // No machine holds the project yet: nothing to do until one does.
            return Ok(());
        };
        let placing = Placing {
            request: pm_request(&project, row.sessions + 1, 0),
            machine,
            model: row.settings.model.clone(),
            reason: "start".into(),
            attempt: 0,
        };
        set_placing(core, &project, &placing)?;
        plan.changed = true;
        plan.actions.push(Action::CreatePm {
            title: title(core, &project)?,
            project,
            placing,
        });
        return Ok(());
    };
    if busy(core, &pm)? {
        return Ok(());
    }
    // A wake on its way.
    let sending: Option<(i64, u32, String)> = core
        .conn()
        .query_row(
            "SELECT id, attempt, text FROM hub_wakes
              WHERE project = ?1 AND state = 'sending' AND pm IS NOT NULL ORDER BY id LIMIT 1",
            [project.as_str()],
            |r| Ok((r.get(0)?, super::count(r.get(1)?), r.get(2)?)),
        )
        .optional()?;
    if let Some((wake, attempt, text)) = sending {
        plan.actions.push(Action::Send {
            request: wake_request(&project, wake, attempt),
            project,
            wake,
            attempt,
            thread: pm,
            text,
        });
        return Ok(());
    }
    // A wake the PM took: wait for its turn to end, which the feed records. A turn that ended
    // before its run was known is settled here.
    let sent: Option<(i64, Option<String>)> = core
        .conn()
        .query_row(
            "SELECT id, run FROM hub_wakes WHERE project = ?1 AND state = 'sent' ORDER BY id LIMIT 1",
            [project.as_str()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    if let Some((_, run)) = sent {
        if let Some(run) = run
            && let Some(status) = run_outcome(core, &pm, &run)?
        {
            settle(core, &project, &run, &status, now)?;
            plan.changed = true;
        }
        return Ok(());
    }
    let waiting = pending(core.conn(), &project, BATCH_MAX)?;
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
        let past = churn(core.conn(), &project, now)?;
        // The breaker names a thread the way the user knows it: by its title.
        let named: Vec<(ThreadId, String)> = sources
            .iter()
            .map(|id| {
                let title = super::mirrored(core, id)
                    .map(|t| t.title)
                    .filter(|t| !t.trim().is_empty());
                (id.clone(), title.unwrap_or_else(|| "One of its agents".into()))
            })
            .collect();
        if let Verdict::Trip(alert) = breaker::check(&past, &named, now, row.settings.wakes_per_hour()) {
            trip(core, &project, alert.clone())?;
            if let Some(until) = alert.until {
                plan.at(until);
            }
            plan.changed = true;
            return Ok(());
        }
    }
    // A fresh session goes where a new PM would, or stays where this one is.
    let rotate = rotation::due(
        &row.settings,
        turns(core, &pm)?,
        row.session_started,
        row.model.as_deref(),
        row.pm_failures,
        now,
    )
    .and_then(|rotate| Some((rotate, place(core, &row).ok().or_else(|| row.machine.clone())?)));
    claim(core, &row, &pm, &waiting, sources, !human, rotate, now)?;
    plan.changed = true;
    // The claim is planned again at once: its send, or its fresh PM first.
    let row = load(core.conn(), &project)?.unwrap_or(row);
    plan_one(core, row, now, plan)
}

/// A PM turn `run` the feed never matched has ended with `status`: its wake is done or failed.
fn settle(core: &mut Core, project: &ProjectId, run: &str, status: &str, now: Millis) -> crate::Result<()> {
    let outcome = match status {
        "completed" => ftll_protocol::RunOutcome::Completed,
        "failed" => ftll_protocol::RunOutcome::Failed {
            message: String::new(),
        },
        _ => ftll_protocol::RunOutcome::Interrupted {
            reason: String::new(),
        },
    };
    let finish = inbox::plan_finish(core.conn(), project, Some(run), &outcome, now)?;
    let Some(finish) = finish else { return Ok(()) };
    core.write(Vec::new(), move |tx| finish.write(tx))?;
    Ok(())
}

/// `project`'s churn wakes in the last hour.
fn churn(conn: &rusqlite::Connection, project: &ProjectId, now: Millis) -> crate::Result<Vec<Past>> {
    let mut statement = conn.prepare(
        "SELECT at, sources FROM hub_wakes WHERE project = ?1 AND churn = 1 AND at > ?2 ORDER BY id",
    )?;
    let rows = statement.query_map(params![project.as_str(), now - breaker::HOUR_MS], |r| {
        Ok(Past {
            at: r.get(0)?,
            sources: serde_json::from_str(&r.get::<_, String>(1)?).unwrap_or_default(),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn set_placing(core: &mut Core, project: &ProjectId, placing: &Placing) -> crate::Result<()> {
    let json = serde_json::to_string(placing)?;
    core.write(Vec::new(), |tx| {
        tx.execute(
            "UPDATE hubs SET placing = ?2 WHERE project = ?1",
            params![project.as_str(), json],
        )?;
        Ok(())
    })?;
    Ok(())
}

fn trip(core: &mut Core, project: &ProjectId, alert: Alert) -> crate::Result<()> {
    let json = serde_json::to_string(&alert)?;
    let event = Event::Hub(hub::Event::Tripped {
        project: project.clone(),
        alert,
    });
    core.write(vec![event], |tx| {
        tx.execute(
            "UPDATE hubs SET alert = ?2 WHERE project = ?1",
            params![project.as_str(), json],
        )?;
        Ok(())
    })?;
    Ok(())
}

/// The message one wake sends: each event on a line, its summary for people and its detail for
/// the model ([`hub::inbox::wake_line`]), after the rotation brief when it starts a fresh session.
pub fn batch(conn: &rusqlite::Connection, events: &[InboxEvent]) -> crate::Result<String> {
    let mut text = format!("{} events=\"{}\">\n", hub::inbox::WAKE_OPEN, events.len());
    let mut statement = conn.prepare("SELECT detail FROM hub_inbox WHERE id = ?1")?;
    for event in events {
        let detail: String = statement
            .query_row([i64::try_from(event.id).unwrap_or_default()], |r| r.get(0))
            .optional()?
            .unwrap_or_default();
        text.push_str(&hub::inbox::wake_line(event.kind, &event.summary, &detail));
    }
    text.push_str(hub::inbox::WAKE_CLOSE);
    text.push_str("\nRead what you need with ftll_thread (read, wait), then decide what happens next.");
    Ok(text)
}

/// Claims a wake for `waiting`, in one transaction: its row with its text, its events marked as
/// its own, and for a rotation the fresh PM thread to make first.
#[expect(
    clippy::too_many_arguments,
    reason = "the wake's row, thread, waiting events and rotation, read in one transaction"
)]
fn claim(
    core: &mut Core,
    row: &Row,
    pm: &ThreadId,
    waiting: &[InboxEvent],
    sources: Vec<ThreadId>,
    churn: bool,
    rotate: Option<(Rotate, MachineId)>,
    now: Millis,
) -> crate::Result<()> {
    let project = row.project.clone();
    let mut text = batch(core.conn(), waiting)?;
    let mut placing = None;
    let mut alert = None;
    if let Some((rotate, machine)) = &rotate {
        let name = core.project(&project)?.map(|p| p.name).unwrap_or_default();
        let workers = workers(core, &project, 50)?;
        let previous = turns(core, pm)?;
        text = format!(
            "{}\n{text}",
            rotation::brief(&name, &row.settings, Some((pm.as_str(), previous)), &workers)
        );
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
            request: pm_request(&project, row.sessions + 1, 0),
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
    let target = if rotate.is_some() {
        None
    } else {
        Some(pm.as_str().to_owned())
    };
    core.write(Vec::new(), move |tx| {
        tx.execute(
            "INSERT INTO hub_wakes (project, pm, at, sources, events, churn, text, rotation, state)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'sending')",
            params![
                project.as_str(),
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
        for id in ids {
            tx.execute(
                "UPDATE hub_inbox SET wake = ?2 WHERE id = ?1 AND wake IS NULL",
                params![id, wake],
            )?;
        }
        if let Some(placing) = placing {
            tx.execute(
                "UPDATE hubs SET placing = ?2 WHERE project = ?1",
                params![project.as_str(), placing],
            )?;
        }
        if let Some(alert) = alert {
            tx.execute(
                "UPDATE hubs SET alert = ?2 WHERE project = ?1",
                params![project.as_str(), alert],
            )?;
        }
        Ok(())
    })?;
    Ok(())
}

/// Records how making the PM thread `placing` describes went. A thread made becomes the PM, and
/// wakes waiting for one go to it. A machine gone offline gets the PM placed again; a refusal is
/// tried again under the next id, since the machine answers its id with the refusal from then
/// on; any other failure is tried again under the same id.
pub fn pm_outcome(
    core: &mut Core,
    project: &ProjectId,
    placing: &Placing,
    outcome: Result<Reply, RpcError>,
    online: bool,
    now: Millis,
) -> crate::Result<()> {
    let Some(row) = load(core.conn(), project)? else {
        return Ok(());
    };
    if row.placing.as_ref() != Some(placing) {
        // A stale outcome: the PM was placed again since.
        return Ok(());
    }
    match outcome {
        Ok(Reply::Thread { thread }) => {
            let event = Event::Hub(hub::Event::PmStarted {
                project: project.clone(),
                thread: thread.id.clone(),
                machine: placing.machine.clone(),
                reason: placing.reason.clone(),
            });
            let (project, placing) = (project.clone(), placing.clone());
            core.write(vec![event], move |tx| {
                tx.execute(
                    "UPDATE hubs SET pm = ?2, machine = ?3, model = ?4, session_started = ?5,
                       sessions = sessions + 1, placing = NULL, pm_failures = 0, updated = ?5
                     WHERE project = ?1",
                    params![
                        project.as_str(),
                        thread.id.as_str(),
                        placing.machine.as_str(),
                        placing.model,
                        now
                    ],
                )?;
                tx.execute(
                    "INSERT OR IGNORE INTO hub_sessions (thread, project, machine, model, reason, at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        thread.id.as_str(),
                        project.as_str(),
                        placing.machine.as_str(),
                        placing.model,
                        placing.reason,
                        now
                    ],
                )?;
                tx.execute(
                    "UPDATE hub_wakes SET pm = ?2 WHERE project = ?1 AND pm IS NULL AND state = 'sending'",
                    params![project.as_str(), thread.id.as_str()],
                )?;
                Ok(())
            })?;
        }
        Ok(_) => {}
        Err(error) if error.code == ErrorCode::Unreachable && !online => {
            // Not sent: placed again next time, on a machine that is online if one holds it.
            let project = project.clone();
            core.write(Vec::new(), move |tx| {
                tx.execute(
                    "UPDATE hubs SET placing = NULL WHERE project = ?1",
                    [project.as_str()],
                )?;
                Ok(())
            })?;
        }
        Err(error) if Placing::refused(&error) => {
            let next = placing.retry(|attempt| pm_request(project, row.sessions + 1, attempt));
            set_placing(core, project, &next)?;
        }
        Err(_) => {}
    }
    Ok(())
}

/// Records how sending wake `wake` (try `attempt`) went. Returns whether it went: false backs
/// the driver off before it tries again.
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
            "SELECT project, state, attempt, pm FROM hub_wakes WHERE id = ?1",
            [wake],
            |r| Ok((r.get(0)?, r.get(1)?, super::count(r.get(2)?), r.get(3)?)),
        )
        .optional()?;
    let Some((project, state, current, pm)) = held else {
        return Ok(true);
    };
    if state != "sending" || current != attempt {
        return Ok(true);
    }
    let project = ProjectId(project);
    match outcome {
        Ok(Reply::MessageSent { run, .. }) => {
            let run = run.as_str().to_owned();
            let recorded = run.clone();
            core.write(Vec::new(), move |tx| {
                tx.execute(
                    "UPDATE hub_wakes SET state = 'sent', run = ?2 WHERE id = ?1",
                    params![wake, recorded],
                )?;
                Ok(())
            })?;
            // The turn may have ended before its run was known here.
            if let Some(pm) = pm.map(ThreadId)
                && let Some(status) = run_outcome(core, &pm, &run)?
            {
                settle(core, &project, &run, &status, now)?;
            }
            Ok(true)
        }
        // Waiting for the machine (`Queued`), or, composer, in the PM thread's queue behind a
        // run that raced the busy check (`MessageQueued`): it goes on its own, under this id.
        Ok(Reply::Queued { .. } | Reply::MessageQueued { .. }) => {
            core.write(Vec::new(), move |tx| {
                tx.execute("UPDATE hub_wakes SET state = 'sent' WHERE id = ?1", [wake])?;
                Ok(())
            })?;
            Ok(true)
        }
        // The link went while sending: it may have landed, so the same id goes again.
        Err(error) if error.code == ErrorCode::Unreachable => Ok(false),
        // Refused (the PM busy after all, or anything else): the next try needs an id of its own,
        // since the satellite keeps this refusal for this one.
        Ok(_) | Err(_) => {
            core.write(Vec::new(), move |tx| {
                tx.execute("UPDATE hub_wakes SET attempt = attempt + 1 WHERE id = ?1", [wake])?;
                Ok(())
            })?;
            Ok(false)
        }
    }
}
