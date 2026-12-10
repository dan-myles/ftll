//! `project_hub`'s timers, run here: the follow-ups an agent sets for itself.
//!
//! A timer is an automation owned by the calling thread (named by the link, never by arguments).
//! When it fires, a swarm's orchestrator is woken with its note; any other thread gets the note as
//! a new message. `cancel_on` drops it when its event comes first. A call's request id names the
//! timer it makes, so a call run again after a crash makes it once.

use ftll_mcp::tools::hub::{Args, NAME, USAGE};
use ftll_mcp::tools::timers::{Schedule as Asked, Timer, TimerArgs};
use ftll_mcp::tools::{parse, text};
use ftll_protocol::automation::{Action, AutomationId, Draft, Schedule, Trigger};
use ftll_protocol::tool::ToolResult;
use ftll_protocol::{Millis, ThreadId};
use serde_json::json;

use super::{New, Row, insert, load, local_zone, schedule};
use crate::core::Core;
use crate::tools::{BoxFuture, Caller, Ctx, Done, Handler};

pub struct HubTool;

impl Handler for HubTool {
    fn name(&self) -> &'static str {
        NAME
    }

    fn run<'a>(&'a self, ctx: &'a Ctx, arguments: serde_json::Value) -> BoxFuture<'a, Done> {
        Box::pin(async move {
            match parse::<Args>(&arguments, USAGE) {
                Ok(args) => run(ctx, args).await,
                Err(result) => result.into(),
            }
        })
    }
}

/// Runs one timer action for `ctx`'s caller.
pub async fn run(ctx: &Ctx, args: TimerArgs) -> Done {
    let caller = ctx.caller.clone();
    let request = ctx.request.clone();
    ctx.commander
        .with(move |inner| {
            let core = &mut inner.core;
            let now = core.now();
            match args {
                TimerArgs::ScheduleTimer(asked) => schedule_timer(core, &caller, &request, asked, now),
                TimerArgs::ListTimers => list(core, &caller),
                TimerArgs::CancelTimer { timer } => cancel(core, &caller, &AutomationId(timer), now),
            }
        })
        .await
}

fn refused(text: impl Into<String>) -> Done {
    Done::fresh(ToolResult::error(text.into()))
}

fn failed(error: impl std::fmt::Display) -> Done {
    Done::fresh(ToolResult::error(format!("FTLL's commander failed: {error}")))
}

fn timer(row: &Row) -> Timer {
    let next = row
        .next_at
        .filter(|_| !row.paused)
        .map(|at| schedule::when(row.schedule(), at, local_zone()));
    Timer {
        timer: row.id.to_string(),
        name: row.name.clone(),
        when: row.schedule().map(schedule::words).unwrap_or_default(),
        next,
        cancel_on: row.cancel_on.clone(),
        paused: row.paused,
    }
}

/// The schedule `asked` names: exactly one of its four ways to say when.
fn when(asked: &Asked, now: Millis) -> Result<Schedule, String> {
    let zone = asked
        .timezone
        .clone()
        .filter(|z| !z.trim().is_empty())
        .unwrap_or_else(|| local_zone().to_owned());
    let given = [
        asked.in_minutes.is_some(),
        asked.at.is_some(),
        asked.every_minutes.is_some(),
        asked.daily_at.is_some(),
    ]
    .iter()
    .filter(|g| **g)
    .count();
    if given != 1 {
        return Err(format!(
            "Give exactly one of `in_minutes`, `at`, `every_minutes` or `daily_at`. {USAGE}"
        ));
    }
    if let Some(minutes) = asked.in_minutes {
        return Ok(schedule::once_at(now + i64::from(minutes.max(1)) * 60_000));
    }
    if let Some(at) = &asked.at {
        let (date, time) = at
            .trim()
            .split_once([' ', 'T'])
            .ok_or_else(|| format!("{at:?} is not `YYYY-MM-DD HH:MM`"))?;
        return Ok(Schedule::Once {
            date: date.to_owned(),
            time: time.to_owned(),
            timezone: zone,
        });
    }
    if let Some(minutes) = asked.every_minutes {
        return Ok(Schedule::Interval {
            every_ms: u64::from(minutes) * 60_000,
        });
    }
    Ok(Schedule::FixedTime {
        time: asked.daily_at.clone().unwrap_or_default(),
        weekdays: asked.weekdays.clone(),
        timezone: zone,
    })
}

/// Whether `key` is an event the scheduler knows, about a thread the caller may see.
fn cancel_key(core: &Core, caller: &Caller, key: &str) -> Result<(), String> {
    let (event, thread) = key
        .split_once(':')
        .ok_or_else(|| format!("{key:?} is not an event like thread_finished:<thread>"))?;
    if ![
        "thread_finished",
        "thread_completed",
        "thread_failed",
        "pr_changed",
    ]
    .contains(&event)
    {
        return Err(format!(
            "`cancel_on` takes thread_finished, thread_completed, thread_failed or pr_changed, not {event}"
        ));
    }
    if !super::in_project(core, &ThreadId(thread.to_owned()), caller.project()) {
        return Err(format!("no thread {thread} in your project"));
    }
    Ok(())
}

fn schedule_timer(
    core: &mut Core,
    caller: &Caller,
    request: &ftll_protocol::RequestId,
    asked: Asked,
    now: Millis,
) -> Done {
    if let Err(result) = text("note", &asked.note) {
        return result.into();
    }
    let schedule = match when(&asked, now) {
        Ok(schedule) => schedule,
        Err(error) => return refused(error),
    };
    let cancel_on = asked
        .cancel_on
        .as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty());
    if let Some(key) = cancel_on
        && let Err(error) = cancel_key(core, caller, key)
    {
        return refused(error);
    }
    // A swarm's orchestrator is woken with its note; any other thread gets it as a message.
    let orchestrator = match crate::hub::pm_project(core.conn(), caller.id()) {
        Ok(project) => project.is_some(),
        Err(error) => return failed(error),
    };
    let action = if orchestrator {
        Action::WakeSwarm {
            hint: asked.note.clone(),
        }
    } else {
        Action::ContinueThread {
            thread: caller.id().clone(),
            message: asked.note.clone(),
        }
    };
    let name = asked
        .name
        .clone()
        .map(|n| n.trim().to_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| {
            let note: String = asked
                .note
                .trim()
                .lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(60)
                .collect();
            format!("Follow-up: {note}")
        });
    let draft = Draft {
        name: name.chars().take(ftll_protocol::automation::MAX_NAME).collect(),
        trigger: Trigger::Schedule { schedule },
        action,
    };
    if let Err(error) = super::check(core, caller.project(), &draft) {
        return refused(format!("{} {USAGE}", error.message));
    }
    let id = super::id_for(request);
    let new = New {
        id: id.clone(),
        project: caller.project().clone(),
        draft,
        owner: Some(caller.id().clone()),
        cancel_on: cancel_on.map(str::to_owned),
    };
    if let Err(error) = insert(core, new, None, now) {
        return refused(error.message);
    }
    core.scheduler_signal().bump();
    match load(core.conn(), &id) {
        Ok(Some(row)) => Done::kept(ToolResult::json(&json!({
            "scheduled": timer(&row),
            "next": "Nothing to do until it fires: FTLL sends you the note then.",
        }))),
        Ok(None) => failed("the timer vanished"),
        Err(error) => failed(error),
    }
}

fn owned(core: &Core, caller: &Caller) -> crate::Result<Vec<Row>> {
    Ok(super::rows(core.conn())?
        .into_iter()
        .filter(|row| row.owner.as_ref() == Some(caller.id()))
        .collect())
}

fn list(core: &Core, caller: &Caller) -> Done {
    match owned(core, caller) {
        Ok(rows) => Done::fresh(ToolResult::json(&json!({
            "timers": rows.iter().map(timer).collect::<Vec<_>>(),
        }))),
        Err(error) => failed(error),
    }
}

fn cancel(core: &mut Core, caller: &Caller, id: &AutomationId, now: Millis) -> Done {
    match load(core.conn(), id) {
        Ok(Some(row)) if row.owner.as_ref() == Some(caller.id()) => {
            if let Err(error) = super::delete(core, id, "cancelled by the agent that set it", now) {
                return failed(error);
            }
            core.scheduler_signal().bump();
            Done::kept(ToolResult::json(&json!({ "cancelled": id })))
        }
        // Gone already (a rerun), or not the caller's: the same answer as no such timer.
        Ok(_) => Done::kept(ToolResult::json(
            &json!({ "cancelled": id, "note": "no such timer of yours now" }),
        )),
        Err(error) => failed(error),
    }
}
