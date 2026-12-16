//! The two ways into a swarm's memory: the `project_memory` tool, for the agents of a project
//! whose swarm is on (the caller and its role come from the link), and the `memory.*` commands,
//! for a person in a client (every change signed [`Actor::User`]).

use std::sync::Arc;

use ftll_mcp::tools::memory::{Action, NAME, USAGE};
use ftll_mcp::tools::parse;
use ftll_protocol::hub::memory::{self as wire, Actor, Command, Reply};
use ftll_protocol::tool::ToolResult;
use ftll_protocol::{ErrorCode, ProjectId, RequestId, RpcError};
use serde_json::json;

use super::{Change, Outcome, Refused, Signed};
use crate::core::Core;
use crate::hub::{load, pm_project};
use crate::server::Commander;
use crate::tools::{BoxFuture, Ctx, Done, Handler};

pub struct MemoryTool;

/// The caller's project and its role there, when that project's swarm is on.
fn role(core: &Core, ctx_project: &ProjectId, thread: &ftll_protocol::ThreadId) -> Result<Actor, Refused> {
    if crate::chief::dream::owns(core.conn(), ctx_project)? {
        crate::hub::dream::open_run(core, ctx_project, thread)?;
        return Ok(Actor::Dream);
    }
    let on = load(core.conn(), ctx_project)?.is_some_and(|row| row.enabled);
    if !on {
        return Err(Refused::new(
            ErrorCode::Conflict,
            "This project has no swarm on, so it has no memory to use.",
        ));
    }
    Ok(
        if pm_project(core.conn(), thread)?.as_ref() == Some(ctx_project) {
            Actor::Pm
        // Dreaming (H8): a dream's worker, whatever state its run is in.
        } else if crate::hub::dream::tool::worker_of(core.conn(), ctx_project, thread)?.is_some() {
            Actor::Dream
        } else {
            Actor::Worker
        },
    )
}

fn refused(refused: Refused) -> Done {
    Done::fresh(ToolResult::error(refused.message))
}

fn outcome_text(outcome: &Outcome) -> ToolResult {
    ToolResult::json(&match outcome {
        Outcome::Written { path, revision } => json!({ "path": path, "revision": revision }),
        Outcome::Habit { habit, state } => json!({ "habit": habit, "state": state }),
        Outcome::Request { request, open } => json!({ "request": format!("R-{request}"), "open": open }),
    })
}

impl Handler for MemoryTool {
    fn name(&self) -> &'static str {
        NAME
    }

    fn run<'a>(&'a self, ctx: &'a Ctx, arguments: serde_json::Value) -> BoxFuture<'a, Done> {
        Box::pin(async move {
            let action = match parse::<Action>(&arguments, USAGE) {
                Ok(action) => action,
                Err(result) => return result.into(),
            };
            let project = ctx.caller.project().clone();
            let thread = ctx.caller.id().clone();
            let request = ctx.request.clone();
            let change = match action {
                Action::List => {
                    return read(ctx, None, move |core, project, now| {
                        super::prune_now(core, project, now)?;
                        let conn = core.conn();
                        Ok(ToolResult::json(&json!({
                            "files": super::files(conn, project)?,
                            "requests": super::requests(conn, project)?
                                .into_iter()
                                .filter(|r| r.open)
                                .map(|r| json!({ "request": format!("R-{}", r.id), "text": r.text }))
                                .collect::<Vec<_>>(),
                            "habits": super::habits(conn, project)?
                                .into_iter()
                                .filter(|h| matches!(h.state, wire::HabitState::Probation | wire::HabitState::Kept))
                                .collect::<Vec<_>>(),
                        })))
                    })
                    .await;
                }
                Action::Read { path, offset, limit } => {
                    return read(ctx, Some(path.clone()), move |core, project, _| {
                        let (revision, text) = super::read(core.conn(), project, &path, None)?;
                        let page = super::page(
                            &path,
                            revision,
                            &text,
                            offset.unwrap_or(0),
                            limit.unwrap_or(wire::READ_LINES),
                        );
                        Ok(ToolResult::json(&page))
                    })
                    .await;
                }
                Action::Search { query, limit } => {
                    return read(ctx, None, move |core, project, _| {
                        let hits = super::search(
                            core.conn(),
                            project,
                            &query,
                            limit.map_or(wire::MAX_HITS, |n| n as usize),
                        )?;
                        Ok(ToolResult::json(&json!({ "hits": hits })))
                    })
                    .await;
                }
                Action::History { path } => {
                    return read(ctx, None, move |core, project, _| {
                        let revisions = super::history(core.conn(), project, &path)?;
                        Ok(ToolResult::json(&json!({ "path": path, "revisions": revisions })))
                    })
                    .await;
                }
                Action::Append {
                    path,
                    text,
                    expected_revision,
                } => Change::Append {
                    path,
                    text,
                    expected: expected_revision,
                },
                Action::Edit {
                    path,
                    old,
                    new,
                    expected_revision,
                } => Change::Edit {
                    path,
                    old,
                    new,
                    expected: expected_revision,
                },
                Action::Write {
                    path,
                    text,
                    expected_revision,
                } => Change::Write {
                    path,
                    text,
                    expected: expected_revision,
                },
                Action::Revert {
                    path,
                    revision,
                    expected_revision,
                } => Change::Revert {
                    path,
                    revision,
                    expected: expected_revision,
                },
                Action::ProposeHabit { text } => Change::ProposeHabit { text },
                Action::KeepHabit { habit } => Change::Habit {
                    habit,
                    action: wire::HabitAction::Keep,
                },
                Action::DismissHabit { habit } => Change::Habit {
                    habit,
                    action: wire::HabitAction::Dismiss,
                },
                Action::OpenRequest { text } => Change::OpenRequest { text },
                // Dreaming (H8): the dream worker's own actions.
                Action::DreamInputs => return crate::hub::dream::tool::inputs(ctx).await,
                Action::DreamFinish {
                    summary,
                    tasks,
                    habits,
                } => return crate::hub::dream::tool::finish(ctx, summary, tasks, habits).await,
            };
            let done = ctx
                .commander
                .with(move |inner| {
                    let core = &inner.core;
                    let actor = role(core, &project, &thread)?;
                    let now = core.now();
                    let signed = Signed {
                        project: &project,
                        actor,
                        thread: Some(&thread),
                        request: request.as_str(),
                        now,
                    };
                    // Dreaming (H8): a dream's worker writes facts, topics and notes while its run
                    // is live, and each write is noted on the run.
                    if actor == Actor::Dream {
                        let run = crate::hub::dream::open_run(core, &project, &thread)?;
                        return crate::hub::dream::write(core, &run, &signed, change);
                    }
                    super::apply(core, &signed, change)
                })
                .await;
            match done {
                Ok(outcome) => {
                    ctx.commander.hub_signal().bump();
                    Done::kept(outcome_text(&outcome))
                }
                Err(error) => refused(error),
            }
        })
    }
}

/// Runs a read for the caller's project, once its swarm is on. A dream's worker reading `path`
/// is noted on its run, for the dream's card.
async fn read(
    ctx: &Ctx,
    path: Option<String>,
    f: impl FnOnce(&Core, &ProjectId, ftll_protocol::Millis) -> Result<ToolResult, Refused> + Send + 'static,
) -> Done {
    let project = ctx.caller.project().clone();
    let thread = ctx.caller.id().clone();
    let result = ctx
        .commander
        .read(move |core| {
            let actor = role(core, &project, &thread)?;
            let now = core.now();
            // Dreaming (H8)
            if actor == Actor::Dream
                && let Ok(run) = crate::hub::dream::open_run(core, &project, &thread)
            {
                crate::hub::dream::reading(core, &run, path.as_deref(), now)?;
            }
            f(core, &project, now)
        })
        .await;
    match result {
        Ok(result) => Done::fresh(result),
        Err(error) => refused(error),
    }
}

/// Answers a client's `memory.*` command, as the user.
pub async fn command(
    commander: &Arc<Commander>,
    id: RequestId,
    command: Command,
) -> Result<ftll_protocol::Reply, RpcError> {
    let changes = command.changes();
    let reply = commander
        .with(move |inner| -> Result<Reply, Refused> {
            let core = &inner.core;
            let project = command.project().clone();
            if core.project(&project)?.is_none() {
                return Err(Refused::new(
                    ErrorCode::NotFound,
                    format!("no such project {project}"),
                ));
            }
            let now = ftll_store::now();
            let signed = Signed {
                project: &project,
                actor: Actor::User,
                thread: None,
                request: id.as_str(),
                now,
            };
            let listing = |core: &Core| -> Result<Reply, Refused> {
                super::prune_now(core, &project, now)?;
                let conn = core.conn();
                Ok(Reply::Listing {
                    project: project.clone(),
                    summary: super::summary(conn, &project)?,
                    files: super::files(conn, &project)?,
                    requests: super::requests(conn, &project)?,
                    habits: super::habits(conn, &project)?,
                })
            };
            let written = |outcome: Outcome| match outcome {
                Outcome::Written { path, revision } => Reply::Written {
                    project: project.clone(),
                    path,
                    revision,
                },
                _ => unreachable!("a file change writes a file"),
            };
            match command {
                Command::List { .. } => listing(core),
                Command::Read { path, revision, .. } => {
                    let (revision, text) = super::read(core.conn(), &project, &path, revision)?;
                    Ok(Reply::File {
                        project: project.clone(),
                        path,
                        revision,
                        text,
                    })
                }
                Command::History { path, .. } => Ok(Reply::History {
                    project: project.clone(),
                    revisions: super::history(core.conn(), &project, &path)?,
                    path,
                }),
                Command::Diff { path, revision, .. } => Ok(Reply::Diff {
                    project: project.clone(),
                    patch: super::diff(core.conn(), &project, &path, revision)?,
                    path,
                    revision,
                }),
                Command::Write {
                    path,
                    text,
                    expected_revision,
                    ..
                } => super::apply(
                    core,
                    &signed,
                    Change::Write {
                        path,
                        text,
                        expected: expected_revision,
                    },
                )
                .map(written),
                Command::Revert {
                    path,
                    revision,
                    expected_revision,
                    ..
                } => super::apply(
                    core,
                    &signed,
                    Change::Revert {
                        path,
                        revision,
                        expected: expected_revision,
                    },
                )
                .map(written),
                Command::HabitAdd { text, .. } => {
                    super::apply(core, &signed, Change::ProposeHabit { text })?;
                    listing(core)
                }
                Command::HabitEdit {
                    habit,
                    expected_text,
                    text,
                    ..
                } => {
                    super::apply(
                        core,
                        &signed,
                        Change::EditHabit {
                            habit,
                            expected_text,
                            text,
                        },
                    )?;
                    listing(core)
                }
                Command::Habit { habit, action, .. } => {
                    super::apply(core, &signed, Change::Habit { habit, action })?;
                    listing(core)
                }
                Command::RequestOpen { text, .. } => {
                    super::apply(core, &signed, Change::OpenRequest { text })?;
                    listing(core)
                }
                Command::RequestSet { request, open, .. } => {
                    super::apply(core, &signed, Change::SetRequest { request, open })?;
                    listing(core)
                }
            }
        })
        .await?;
    if changes {
        commander.hub_signal().bump();
    }
    Ok(ftll_protocol::Reply::Memory(reply))
}
