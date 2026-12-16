//! `bootstrap_project` (H11): a project's swarm set up in one call: its goal and models, the rules
//! (`INSTRUCTIONS.md`, while still empty) and notes (`MEMORY.md`), pinned Markdown artifacts, and
//! Board tasks; then its orchestrator is woken to begin.
//!
//! - **Only an unconfigured swarm.** A project whose swarm has a goal, or was bootstrapped under
//!   another key, is refused; so is another project that turned messages off. The whole payload is
//!   checked before anything is written.
//! - **Once, under a key.** The bootstrap is claimed in `hub_bootstraps` under its key (the call's
//!   `dedupe`, else its request id) before any seed. Each seed then goes under a request id made
//!   from the project, the key and the seed, through its own subject's receipts (memory, artifacts,
//!   the Board), so a retry with the same key, after a crash at any point, finishes what is
//!   missing and creates nothing twice; once finished, it returns the result it kept.
//! - **Who.** Any thread for its own project; a swarm's orchestrator for another project too.

use ftll_mcp::tools::federation::Bootstrap;
use ftll_protocol::hub::artifact::Kind;
use ftll_protocol::hub::memory::{Actor, NOTES, RULES};
use ftll_protocol::hub::{self, InboxKind, Settings};
use ftll_protocol::tool::ToolResult;
use ftll_protocol::{ErrorCode, Millis, ProjectId, RequestId, RpcError, ThreadId};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

use super::board::{Op, Who};
use super::{artifact, inbox, load, memory, pm_project};
use crate::core::Core;
use crate::tools::{Ctx, Done};

fn refused(code: ErrorCode, message: impl Into<String>) -> RpcError {
    RpcError::new(code, message.into())
}

/// Where a claimed bootstrap stands.
#[derive(Debug, Clone, PartialEq)]
pub enum Claim {
    /// Seed it: first time, or again after a retry found it unfinished.
    Seed,
    /// Finished before under this key: its result.
    Done(Value),
}

/// Claims `target`'s bootstrap under `key` for `caller`, under the core's lock.
pub fn claim(
    core: &mut Core,
    caller: &ThreadId,
    caller_project: &ProjectId,
    target: &ProjectId,
    key: &str,
    accept_messages: Option<bool>,
    now: Millis,
) -> Result<Claim, RpcError> {
    let conn = core.conn();
    if core.project(target).map_err(RpcError::internal)?.is_none() {
        return Err(refused(
            ErrorCode::NotFound,
            format!("There is no project {target}."),
        ));
    }
    let cross = target != caller_project;
    if cross {
        let orchestrates = load(conn, caller_project)
            .map_err(RpcError::internal)?
            .is_some_and(|row| row.enabled)
            && pm_project(conn, caller).map_err(RpcError::internal)?.as_ref() == Some(caller_project);
        if !orchestrates {
            return Err(refused(
                ErrorCode::Forbidden,
                "Only a swarm's orchestrator sets up another project's swarm; any thread may set up its own.",
            ));
        }
    }
    let kept: Option<(String, Option<String>)> = conn
        .query_row(
            "SELECT key, result FROM hub_bootstraps WHERE project = ?1",
            [target.as_str()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(RpcError::internal)?;
    match kept {
        Some((same, Some(result))) if same == key => {
            return Ok(Claim::Done(
                serde_json::from_str(&result).map_err(RpcError::internal)?,
            ));
        }
        Some((same, None)) if same == key => return Ok(Claim::Seed),
        Some((other, None)) => {
            return Err(refused(
                ErrorCode::Conflict,
                format!(
                    "A bootstrap of project {target} under another key ({other}) hasn't finished. Retry that one \
                     with its dedupe key."
                ),
            ));
        }
        Some(_) => {
            return Err(refused(
                ErrorCode::Conflict,
                format!(
                    "Project {target}'s swarm was bootstrapped already. Change it with its own tools instead."
                ),
            ));
        }
        None => {}
    }
    if let Some(row) = load(conn, target).map_err(RpcError::internal)? {
        if row.settings.goal.is_some() {
            return Err(refused(
                ErrorCode::Conflict,
                format!(
                    "Project {target}'s swarm is configured already (it has a goal). bootstrap_project only sets up a new one."
                ),
            ));
        }
        if cross && !row.settings.accepts_messages() {
            return Err(refused(
                ErrorCode::Forbidden,
                format!("Project {target} doesn't take messages or setup from other projects."),
            ));
        }
        // Never turn an opt-out back on from outside.
        if cross && accept_messages == Some(true) && row.settings.accept_messages == Some(false) {
            return Err(refused(
                ErrorCode::Forbidden,
                "That would turn the project's opt-out off.",
            ));
        }
    }
    let (target, key, caller) = (target.clone(), key.to_owned(), caller.clone());
    core.write(Vec::new(), move |tx| {
        tx.execute(
            "INSERT INTO hub_bootstraps (project, key, caller, at) VALUES (?1, ?2, ?3, ?4)",
            params![target.as_str(), key, caller.as_str(), now],
        )?;
        Ok(())
    })
    .map_err(RpcError::internal)?;
    Ok(Claim::Seed)
}

/// The request id of `seed` of `target`'s bootstrap under `key`: the same on every retry.
fn seed_id(target: &ProjectId, key: &str, seed: &str) -> String {
    format!("bootstrap:{target}:{key}:{seed}")
}

/// Seeds what a claimed bootstrap sets, each under its own request id, and keeps the result.
pub async fn seed(ctx: &Ctx, target: ProjectId, key: String, boot: Bootstrap) -> Result<Value, RpcError> {
    let now = ftll_store::now();
    let (caller, machine, title) = (
        ctx.caller.id().clone(),
        ctx.caller.machine.clone(),
        ctx.caller.thread.title.clone(),
    );
    // The swarm on, with its goal and models. Enable and configure change nothing a second time.
    let settings = Settings {
        model: boot.model.clone(),
        worker_preferences: (boot.implementation_model.is_some() || boot.review_model.is_some()).then(|| {
            Box::new(hub::WorkerPreferences {
                implementation: boot.implementation_model.clone(),
                review: boot.review_model.clone(),
            })
        }),
        accept_messages: boot.accept_messages,
        ..Settings::default()
    };
    settings.check().map_err(|e| refused(ErrorCode::BadRequest, e))?;
    {
        let (target, goal, key) = (target.clone(), boot.goal.trim().to_owned(), key.clone());
        ctx.commander
            .with(move |inner| {
                let core = &mut inner.core;
                super::apply(
                    core,
                    &RequestId(seed_id(&target, &key, "enable")),
                    hub::Command::Enable {
                        project: target.clone(),
                        goal: Some(goal),
                        machine: None,
                    },
                    now,
                )?;
                super::apply(
                    core,
                    &RequestId(seed_id(&target, &key, "configure")),
                    hub::Command::Configure {
                        project: target.clone(),
                        settings,
                    },
                    now,
                )
            })
            .await?;
    }
    // Rules and notes, each once under its id.
    let mut files = Vec::new();
    for (path, text) in [(RULES, &boot.instructions), (NOTES, &boot.memory)] {
        let Some(text) = text.as_ref().filter(|t| !t.trim().is_empty()) else {
            continue;
        };
        let (target, key, caller, text) = (target.clone(), key.clone(), caller.clone(), text.clone());
        let written = ctx
            .commander
            .with(move |inner| {
                let request = seed_id(&target, &key, path);
                let signed = memory::Signed {
                    project: &target,
                    actor: Actor::System,
                    thread: Some(&caller),
                    request: &request,
                    now,
                };
                let change = if path == RULES {
                    // Rules seed only a file never written: the user's own stay theirs.
                    memory::Change::Write {
                        path: path.to_owned(),
                        text,
                        expected: 0,
                    }
                } else {
                    memory::Change::Append {
                        path: path.to_owned(),
                        text,
                        expected: None,
                    }
                };
                memory::apply(&inner.core, &signed, change)
            })
            .await
            .map_err(RpcError::from)?;
        files.push(serde_json::to_value(written).map_err(RpcError::internal)?);
    }
    // Artifacts, published and pinned.
    let blobs = artifact::tool::blobs(&ctx.commander);
    let mut artifacts = Vec::new();
    for seed in boot.artifacts {
        ftll_protocol::hub::artifact::check_slug(&seed.slug)
            .map_err(|e| refused(ErrorCode::BadRequest, e))?;
        let (blobs, bytes) = (blobs.clone(), seed.content.clone().into_bytes());
        let (blob, size, mime) =
            tokio::task::spawn_blocking(move || artifact::prepare(&blobs, Kind::Markdown, &bytes))
                .await
                .map_err(RpcError::internal)?
                .map_err(RpcError::from)?;
        let body = artifact::Body {
            slug: seed.slug.clone(),
            title: seed.title.clone(),
            kind: Kind::Markdown,
            blob,
            size,
            mime,
            note: "bootstrap".into(),
            tags: None,
            reference: None,
        };
        let (target, key, caller, machine) = (target.clone(), key.clone(), caller.clone(), machine.clone());
        let slug = seed.slug.clone();
        ctx.commander
            .with(move |inner| {
                for (seed, change) in [
                    ("publish", artifact::Change::Publish(body)),
                    (
                        "pin",
                        artifact::Change::Pin {
                            slug: slug.clone(),
                            pinned: true,
                        },
                    ),
                ] {
                    let request = seed_id(&target, &key, &format!("artifact:{slug}:{seed}"));
                    let signed = artifact::Signed {
                        project: &target,
                        actor: Actor::System,
                        thread: Some(&caller),
                        machine: Some(&machine),
                        request: &request,
                        now,
                    };
                    artifact::apply(&inner.core, &signed, change)?;
                }
                Ok::<_, artifact::Refused>(())
            })
            .await
            .map_err(RpcError::from)?;
        artifacts.push(seed.slug);
    }
    // Board tasks, each once under its id.
    let tasks = {
        let (target, key, caller, machine, title) = (
            target.clone(),
            key.clone(),
            caller.clone(),
            machine.clone(),
            title.clone(),
        );
        let seeds = boot.tasks;
        ctx.commander
            .with(move |inner| {
                let who = Who::Agent {
                    thread: caller,
                    machine,
                    title,
                };
                let mut made = Vec::new();
                for (i, task) in seeds.into_iter().enumerate() {
                    let request = RequestId(seed_id(&target, &key, &format!("task:{i}")));
                    let op = Op::Create {
                        title: task.title,
                        body: task.body,
                        priority: task.priority,
                        labels: task.labels,
                        depends_on: Vec::new(),
                        artifacts: Vec::new(),
                    };
                    let outcome = super::board::apply(&mut inner.core, &request, &who, &target, op)?;
                    made.extend(outcome.task.map(|t| t.seq));
                }
                Ok::<_, RpcError>(made)
            })
            .await?
    };
    // Its orchestrator wakes to begin, once; the result is kept under the key.
    let result = json!({
        "project": target,
        "bootstrapped": true,
        "memory": files,
        "artifacts": artifacts,
        "tasks": tasks,
    });
    let kept = serde_json::to_string(&result).map_err(RpcError::internal)?;
    let from = ctx.caller.project().clone();
    ctx.commander
        .with(move |inner| {
            let core = &mut inner.core;
            let from_name = core
                .project(&from)
                .ok()
                .flatten()
                .map_or_else(|| from.to_string(), |p| p.name);
            let summary = if from == target {
                format!("This swarm was set up from a thread: {} tasks on its Board", tasks.len())
            } else {
                format!("{from_name} set this swarm up: {} tasks on its Board", tasks.len())
            };
            let origin = format!("bootstrap:{target}:{key}");
            core.write(Vec::new(), |tx| {
                inbox::insert(
                    tx,
                    &target,
                    InboxKind::ProjectMessage,
                    None,
                    None,
                    &summary,
                    "read your memory, artifacts and Board, then begin: claim or delegate the most urgent ready task",
                    &origin,
                    now,
                )?;
                tx.execute(
                    "UPDATE hub_bootstraps SET result = ?2 WHERE project = ?1 AND key = ?3",
                    params![target.as_str(), kept, key],
                )?;
                Ok(())
            })
            .map_err(RpcError::internal)?;
            core.hub_signal().bump();
            Ok::<_, RpcError>(())
        })
        .await?;
    Ok(result)
}

/// `bootstrap_project`, run for the tool.
pub async fn bootstrap(ctx: &Ctx, boot: Bootstrap) -> Done {
    if let Err(error) = boot.check() {
        return Done::fresh(ToolResult::error(error));
    }
    let target = boot
        .project
        .clone()
        .unwrap_or_else(|| ctx.caller.project().clone());
    let key = boot
        .dedupe
        .clone()
        .unwrap_or_else(|| format!("request:{}", ctx.request));
    let claimed = {
        let (caller, caller_project, target, key) = (
            ctx.caller.id().clone(),
            ctx.caller.project().clone(),
            target.clone(),
            key.clone(),
        );
        let accept = boot.accept_messages;
        ctx.commander
            .with(move |inner| {
                claim(
                    &mut inner.core,
                    &caller,
                    &caller_project,
                    &target,
                    &key,
                    accept,
                    ftll_store::now(),
                )
            })
            .await
    };
    match claimed {
        Ok(Claim::Done(result)) => Done::kept(ToolResult::json(&result)),
        Ok(Claim::Seed) => match seed(ctx, target, key, boot).await {
            Ok(result) => Done::kept(ToolResult::json(&result)),
            Err(error) => Done::fresh(ToolResult::error(format!(
                "{} What was set up so far stays; retry with the same dedupe key to finish.",
                error.message
            ))),
        },
        Err(error) => Done::fresh(ToolResult::error(error.message)),
    }
}

// Seams for tests.

/// Drops `project`'s kept bootstrap result, as a crash between the last seed and keeping it would.
#[doc(hidden)]
pub fn forget_result(core: &Core, project: &ProjectId) -> crate::Result<()> {
    core.conn().execute(
        "UPDATE hub_bootstraps SET result = NULL WHERE project = ?1",
        [project.as_str()],
    )?;
    Ok(())
}

/// What `project` holds that a bootstrap seeds: tasks, artifacts, revisions of its rules and
/// bootstrap wake events.
#[doc(hidden)]
pub fn seeded(core: &Core, project: &ProjectId) -> crate::Result<(u32, u32, u32, u32)> {
    let conn = core.conn();
    let count = |sql: &str| -> crate::Result<u32> {
        let n: i64 = conn.query_row(sql, [project.as_str()], |r| r.get(0))?;
        Ok(u32::try_from(n).unwrap_or_default())
    };
    Ok((
        count("SELECT count(*) FROM board_tasks WHERE project = ?1")?,
        count("SELECT count(*) FROM artifacts WHERE project = ?1")?,
        count("SELECT count(*) FROM memory_revisions WHERE project = ?1 AND path = 'INSTRUCTIONS.md'")?,
        count("SELECT count(*) FROM hub_inbox WHERE project = ?1 AND origin LIKE 'bootstrap:%'")?,
    ))
}
