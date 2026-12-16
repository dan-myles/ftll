//! The ways into dreaming: `dream.*` commands from a person's client, `trigger_dream` on
//! `project_hub` for a swarm's agents, and the dream worker's own `dream_inputs` and
//! `dream_finish` on `project_memory` (answered here, called from [`super::super::memory::tool`]).
//! Callers come from the link, never from arguments.

use std::sync::Arc;

use ftll_mcp::tools::memory::DreamTask;
use ftll_protocol::hub::dream::{self as wire, Command, Trigger};
use ftll_protocol::tool::ToolResult;
use ftll_protocol::{ErrorCode, ProjectId, Reply, RequestId, RpcError, ThreadId};

use super::{Finish, FinishTask, Row};
use crate::hub::memory::Refused;
use crate::server::Commander;
use crate::tools::{Ctx, Done};

/// Answers a client's `dream.*` command, as the user.
pub async fn command(commander: &Arc<Commander>, id: RequestId, command: Command) -> Result<Reply, RpcError> {
    let changes = command.changes();
    let reply = commander
        .with(move |inner| -> Result<Reply, RpcError> {
            let core = &mut inner.core;
            let project = command.project().clone();
            let known = core
                .project(&project)
                .map_err(|e| RpcError::new(ErrorCode::Internal, e.to_string()))?;
            if known.is_none() {
                return Err(RpcError::new(
                    ErrorCode::NotFound,
                    format!("no such project {project}"),
                ));
            }
            let now = core.now();
            let internal = |e: crate::Error| RpcError::new(ErrorCode::Internal, e.to_string());
            Ok(match command {
                Command::List { .. } => Reply::Dream(wire::Reply::Runs {
                    config: super::config(core.conn(), &project).map_err(internal)?,
                    runs: super::listed(core.conn(), &project, wire::LISTED).map_err(internal)?,
                    project,
                }),
                Command::Start { .. } => {
                    let (run, _) =
                        super::claim(core, &project, Trigger::Manual, &format!("dream/start/{id}"), now)?;
                    Reply::Dream(wire::Reply::Started { project, run })
                }
                Command::Stop { run, .. } => {
                    super::stop(core, &project, run, now)?;
                    Reply::Accepted
                }
                Command::Configure { config, .. } => {
                    super::configure(core, &project, &config, now)?;
                    core.scheduler_signal().bump();
                    Reply::Accepted
                }
                Command::Revert { run, .. } => {
                    let files = super::revert(core, &project, run, &format!("dream/revert/{id}"), now)?;
                    Reply::Dream(wire::Reply::Reverted { project, run, files })
                }
            })
        })
        .await?;
    if changes {
        commander.hub_signal().bump();
    }
    Ok(reply)
}

/// `project_hub` `trigger_dream`: any thread of a project whose swarm is on starts a dream now.
pub async fn trigger(ctx: &Ctx) -> Done {
    let project = ctx.caller.project().clone();
    let key = format!("dream/trigger/{}", ctx.request);
    let started = ctx
        .commander
        .with(move |inner| {
            let now = inner.core.now();
            super::claim(&mut inner.core, &project, Trigger::Manual, &key, now)
        })
        .await;
    match started {
        Ok((run, _)) => {
            ctx.commander.hub_signal().bump();
            Done::kept(ToolResult::ok(format!(
                "Dream {run} started. It folds the journal and recent activity into memory by itself; its \
                 end comes to the swarm's inbox as a `dream_completed` event."
            )))
        }
        Err(error) => Done::fresh(ToolResult::error(error.message)),
    }
}

/// The dream worker's `dream_inputs`: the next page of what came in since the last dream. The
/// run's first page also carries the code drift ([`super::drift`]): memory files that cite paths
/// gone from the checkout on the worker's machine.
pub async fn inputs(ctx: &Ctx) -> Done {
    let (project, thread) = (ctx.caller.project().clone(), ctx.caller.id().clone());
    let at = project.clone();
    let page = ctx
        .commander
        .with(move |inner| -> Result<_, Refused> {
            let core = &inner.core;
            let run = worker_run(core, &at, &thread)?;
            // Claim the check and advance the input cursors together. If reading the page fails,
            // the worker can retry without losing the citations.
            let tx = core.conn().unchecked_transaction()?;
            let first = tx.execute(
                "UPDATE dream_runs SET drift_checked = 1 WHERE id = ?1 AND drift_checked = 0",
                [run.id as i64],
            )? == 1;
            let drift = match &run.machine {
                Some(machine) if first => Some((machine.clone(), super::drift::cited(core.conn(), &at)?)),
                _ => None,
            };
            let page = super::inputs(core, &run, core.now())?;
            tx.commit()?;
            Ok((page, drift))
        })
        .await;
    let page = match page {
        Ok((mut page, Some((machine, cited)))) => {
            let truncated = cited.truncated;
            match super::drift::check(&ctx.commander, &machine, &project, ctx.derived("drift"), cited).await {
                Ok((drift, unchecked)) => {
                    if unchecked != 0 {
                        page["drift_unchecked"] =
                            serde_json::Value::from(format!("Inconclusive symbol checks: {unchecked}"));
                    }
                    super::drift::include(&mut page, drift, truncated);
                }
                Err(why) => {
                    page["drift_unchecked"] =
                        serde_json::Value::from(why.chars().take(500).collect::<String>())
                }
            }
            Ok(page)
        }
        Ok((page, _)) => Ok(page),
        Err(refused) => Err(refused),
    };
    match page {
        Ok(page) => {
            ctx.commander.hub_signal().bump();
            Done::kept(ToolResult::json(&page))
        }
        Err(refused) => Done::fresh(ToolResult::error(refused.message)),
    }
}

/// The dream worker's `dream_finish`.
pub async fn finish(ctx: &Ctx, summary: String, tasks: Vec<DreamTask>, habits: Vec<String>) -> Done {
    let (project, thread) = (ctx.caller.project().clone(), ctx.caller.id().clone());
    let finish = Finish {
        summary,
        tasks: tasks
            .into_iter()
            .map(|t| FinishTask {
                title: t.title,
                body: t.body.unwrap_or_default(),
            })
            .collect(),
        habits,
    };
    let done = ctx
        .commander
        .with(move |inner| -> Result<serde_json::Value, Refused> {
            let run = worker_run(&inner.core, &project, &thread)?;
            let now = inner.core.now();
            super::finish(&mut inner.core, &run, finish, now)
        })
        .await;
    match done {
        Ok(result) => {
            ctx.commander.hub_signal().bump();
            ctx.commander.queue_signal().bump();
            Done::kept(ToolResult::json(&result))
        }
        Err(refused) => Done::fresh(ToolResult::error(refused.message)),
    }
}

/// The live run `thread` works for, once its project's swarm is on.
fn worker_run(core: &crate::core::Core, project: &ProjectId, thread: &ThreadId) -> Result<Row, Refused> {
    let on = crate::hub::load(core.conn(), project)?.is_some_and(|row| row.enabled);
    if !on && !crate::chief::dream::owns(core.conn(), project)? {
        return Err(Refused {
            code: ErrorCode::Conflict,
            message: "This project has no swarm on, so it has no memory to dream over.".into(),
        });
    }
    super::open_run(core, project, thread)
}

/// What a dream's worker reading or writing memory notes on its run. `None` when `thread` isn't
/// a dream's worker on `project`.
pub fn worker_of(
    conn: &rusqlite::Connection,
    project: &ProjectId,
    thread: &ThreadId,
) -> crate::Result<Option<Row>> {
    Ok(super::worker(conn, thread)?.filter(|run| &run.project == project))
}

/// Carries out one step of a dream through the router and records how it went. Returns whether
/// it went (false: the scheduler's driver backs off).
pub async fn execute(commander: &Arc<Commander>, job: super::Job) -> bool {
    if let super::Job::Brief { run, .. } | super::Job::Create { run, .. } = &job {
        let id = *run;
        let live = commander.read(move |core| super::load(core.conn(), id)).await;
        if !matches!(live, Ok(Some(run)) if run.state.live()) {
            return false;
        }
    }
    let (request, command, delivery) = job.command();
    let outcome = crate::server::router::command(commander, request, command, delivery).await;
    if let Err(error) = &outcome {
        tracing::info!(key = job.key(), %error, "a dream's step didn't go yet");
    }
    let online = job.machine().is_none_or(|machine| commander.is_online(machine));
    let recorded = commander
        .with(move |inner| {
            let now = inner.core.now();
            match job {
                super::Job::Create { run, .. } => super::created(&mut inner.core, run, outcome, online, now),
                super::Job::Brief { run, .. } => super::briefed(&mut inner.core, run, outcome, now),
                // The dream ended already; a run that stopped by itself refuses, which is fine.
                // Back off while waiting for the mirror to confirm the interruption.
                super::Job::Stop { .. } => Ok(false),
            }
        })
        .await;
    commander.hub_signal().bump();
    match recorded {
        Ok(went) => went,
        Err(error) => {
            tracing::error!(%error, "could not record a dream's step");
            false
        }
    }
}
