//! `ftll_swarm`'s batch actions (`launch`, `status`, `cancel`, `report`), typed here because a
//! batch launched from a thread belongs to the caller's swarm, resolved from the link, never from
//! arguments.
//!
//! - **In a thread**: a named swarm's chat or one of its agents launches for that named swarm; a
//!   project swarm's orchestrator for its project's swarm. Anyone else is refused. It reads and
//!   cancels its own project's batches.
//! - **Outside FTLL**: the device's scopes decide, as for the app (`operate` to launch or cancel,
//!   `read` to look); `captain` names the named swarm, else it is the project's own.
//!
//! A launch's batch id is made from the call's request id, so a resent call launches once.

use ftll_protocol::swarm::{self as wire, BatchId, Collect, ItemSpec, Owner, Placement, Retry};
use ftll_protocol::tool::ToolResult;
use ftll_protocol::{Command, ProjectId, RpcError};
use serde_json::{Value, json};

use crate::core::Core;
use crate::tools::agent::{self, Act, Agent};
use crate::tools::{Caller, Done};

fn text(arguments: &Value, name: &str) -> Option<String> {
    arguments
        .get(name)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

/// A batch id made from the call's request id: letters, digits and `-` only.
fn batch_id(act: &Act) -> BatchId {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in act.request.as_str().bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    BatchId(format!("batch-{hash:016x}"))
}

/// An item can name a repository already attached to this swarm.
fn items(arguments: &Value) -> Result<Vec<ItemSpec>, String> {
    let Some(list) = arguments.get("items").and_then(Value::as_array) else {
        return Err("Give `items`: a list of keys, or of {key, project, input, brief}.".into());
    };
    list.iter()
        .map(|item| match item {
            Value::String(key) => Ok(ItemSpec {
                project: None,
                key: key.clone(),
                input: None,
                brief: None,
            }),
            Value::Object(_) => serde_json::from_value(item.clone())
                .map_err(|error| format!("An item doesn't read as {{key, project, input, brief}}: {error}")),
            other => Err(format!("An item is a key or an object, not {other}")),
        })
        .collect()
}

/// The launch an agent asks for, its owner and project still to decide.
fn spec(act: &Act, arguments: &Value, project: ProjectId, owner: Owner) -> Result<wire::Launch, String> {
    let items = items(arguments)?;
    let models = match arguments.get("models") {
        Some(Value::Array(list)) => list
            .iter()
            .filter_map(|m| m.as_str().map(str::to_owned))
            .collect(),
        Some(Value::String(one)) => vec![one.clone()],
        _ => text(arguments, "model").into_iter().collect(),
    };
    let placement: Placement = match arguments.get("placement") {
        Some(value) => serde_json::from_value(value.clone())
            .map_err(|error| format!("`placement` is {{on: any}} or {{on: machines, machines}}: {error}"))?,
        None => Placement::Any,
    };
    let retry: Retry = match arguments.get("retry") {
        Some(Value::Number(n)) => Retry {
            attempts: n.as_u64().unwrap_or(2) as u32,
            failed: true,
            ..Retry::default()
        },
        Some(value) => serde_json::from_value(value.clone())
            .map_err(|error| format!("`retry` is {{attempts, failed, lost_after_s}}: {error}"))?,
        None => Retry::default(),
    };
    let collect = match arguments.get("collect") {
        Some(value) => serde_json::from_value(value.clone())
            .map_err(|_| "Choose report, review or none for collect.".to_owned())?,
        None => Collect::Report,
    };
    Ok(wire::Launch {
        batch: batch_id(act),
        project,
        owner,
        title: text(arguments, "title").unwrap_or_else(|| "Batch".into()),
        brief: arguments
            .get("brief")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        items,
        models,
        placement,
        max_parallel: arguments
            .get("max_parallel")
            .and_then(Value::as_u64)
            .map_or(4, |n| n.min(u64::from(u32::MAX)) as u32),
        retry,
        collect,
        stages: arguments
            .get("stages")
            .map(|s| serde_json::from_value(s.clone()))
            .transpose()
            .map_err(|_| "Give stages as a list of instructions.".to_owned())?
            .unwrap_or_default(),
        worktree: arguments
            .get("worktree")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

/// The swarm a thread's batch belongs to: its named swarm, or its project's when it runs it.
async fn caller_owner(act: &Act) -> Result<(ProjectId, Owner), ToolResult> {
    let Agent::Thread(caller) = &act.agent else {
        unreachable!("only for threads");
    };
    let (thread, project) = (caller.id().clone(), caller.project().clone());
    let found = act
        .commander
        .read(move |core| {
            let part = crate::captain::part(core.conn(), &thread)?;
            let pm = crate::hub::pm_project(core.conn(), &thread)?;
            Ok::<_, crate::Error>((part, pm))
        })
        .await
        .map_err(|error| ToolResult::error(format!("FTLL's construct failed: {error}")))?;
    match found {
        // The Chief of Staff (C1): its batches run in the project it names, owned by that
        // project's swarm.
        (Some(crate::captain::Part::Captain(captain)), _) if captain.as_str() == crate::chief::ID => Err(
            ToolResult::error("Construct names the `project` its batch runs in."),
        ),
        (Some(crate::captain::Part::Captain(captain) | crate::captain::Part::Crew(captain)), _) => {
            Ok((project, Owner::Named { captain }))
        }
        (None, Some(pm)) if pm == project => Ok((project, Owner::Project)),
        _ => Err(ToolResult::error(
            "Only a swarm launches batches: its own chat or one of its agents. Ask the swarm, or the user.",
        )),
    }
}

pub async fn launch(act: &Act, arguments: &Value) -> Done {
    let chief = match act.agent.thread() {
        Some(caller) => {
            let thread = caller.id().clone();
            act.commander
                .read(move |core| crate::chief::is_chief(core.conn(), &thread))
                .await
                .unwrap_or(false)
        }
        None => false,
    };
    let (project, owner) = match &act.agent {
        // The Chief of Staff (C1)
        Agent::Thread(_) if chief => match text(arguments, "project") {
            Some(project) => (ProjectId(project), Owner::Project),
            None => return ToolResult::error("Construct names the `project` its batch runs in.").into(),
        },
        Agent::Thread(_) => match caller_owner(act).await {
            Ok(found) => found,
            Err(result) => return result.into(),
        },
        Agent::Outside(_) => {
            let Some(project) = text(arguments, "project").map(ProjectId) else {
                return ToolResult::error("Give the `project` the batch runs in.").into();
            };
            let owner = match text(arguments, "captain") {
                Some(captain) => Owner::Named {
                    captain: captain.as_str().into(),
                },
                None => Owner::Project,
            };
            (project, owner)
        }
    };
    let launch = match spec(act, arguments, project, owner) {
        Ok(launch) => launch,
        Err(error) => return ToolResult::error(error).into(),
    };
    let command = Command::Swarm(wire::Command::Launch(Box::new(launch.clone())));
    if let Err(result) = agent::allow(act, &command).await {
        return Done::fresh(result);
    }
    let request = act.derived("batch");
    let caller = act.agent.thread().cloned();
    let by = act.agent.key();
    let id = launch.batch.clone();
    let launched = act
        .commander
        .with(move |inner| {
            let now = inner.core.now();
            let n = launch.planned().map_err(RpcError::bad_request)?.len();
            let core = &mut inner.core;
            // Membership can change while the call waits for policy checks.
            if let Some(caller) = caller {
                let conn = core.conn();
                let still_owns = if chief {
                    crate::chief::is_chief(conn, caller.id()).map_err(RpcError::internal)?
                } else if launch.owner == Owner::Project {
                    crate::hub::pm_project(conn, caller.id())
                        .map_err(RpcError::internal)?
                        .as_ref()
                        == Some(&launch.project)
                } else {
                    let part = crate::captain::part(conn, caller.id()).map_err(RpcError::internal)?;
                    belongs(&launch.owner, part.as_ref())
                };
                if !still_owns {
                    return Err(RpcError::bad_request(
                        "The caller no longer belongs to this swarm.",
                    ));
                }
            }
            if chief {
                let budget = crate::chief::guard::Launch::Batch { items: n as u32 };
                if super::load(core.conn(), &launch.batch)
                    .map_err(RpcError::internal)?
                    .is_none()
                {
                    crate::chief::guard::check(core, budget, now).map_err(RpcError::bad_request)?;
                }
                super::launch_with(core, launch, &by, now, |tx| {
                    crate::chief::guard::reserve(tx, &request, budget, now)
                })?;
            } else {
                super::launch(core, launch, &by, now)?;
            }
            Ok(n)
        })
        .await;
    match launched {
        Ok(n) => Done::kept(ToolResult::json(&json!({
            "ok": true,
            "batch": id,
            "agents": n,
            "next": "It settles once every item has: you get one batch_settled event with the rollup. \
                     `status` shows it now; `report` reads the collected answers once it settles."
        }))),
        Err(error) => Done::fresh(agent::refused(error)),
    }
}

/// The batch named in `arguments`, if the caller may reach it, with the command checked as the
/// app's would be for a device.
async fn reach(
    act: &Act,
    arguments: &Value,
    command: impl Fn(BatchId) -> wire::Command,
) -> Result<BatchId, ToolResult> {
    let Some(batch) = text(arguments, "batch").map(BatchId) else {
        return Err(ToolResult::error("Give the `batch` id (`status` lists them)."));
    };
    match &act.agent {
        Agent::Outside(_) => {
            agent::allow(act, &Command::Swarm(command(batch.clone()))).await?;
        }
        // Checked under the same lock as the operation.
        Agent::Thread(_) => {}
    }
    Ok(batch)
}

fn check_access(core: &Core, batch: &BatchId, caller: Option<&Caller>) -> Result<(), RpcError> {
    let Some(caller) = caller else { return Ok(()) };
    let conn = core.conn();
    let row = super::load(conn, batch)
        .map_err(RpcError::internal)?
        .ok_or_else(|| super::not_found(batch))?;
    let cross = super::items(conn, batch)
        .map_err(RpcError::internal)?
        .iter()
        .any(|item| &item.project != caller.project());
    if &row.project != caller.project()
        || (cross
            && !belongs(
                &row.owner,
                crate::captain::part(conn, caller.id())
                    .map_err(RpcError::internal)?
                    .as_ref(),
            ))
    {
        return Err(super::not_found(batch));
    }
    Ok(())
}

/// Results from another repository are for the owning swarm, not every thread at home.
fn belongs(owner: &Owner, role: Option<&crate::captain::Part>) -> bool {
    use crate::captain::Part;
    matches!((owner, role), (Owner::Named { captain }, Some(Part::Captain(id) | Part::Crew(id))) if captain == id)
}

pub async fn status(act: &Act, arguments: &Value) -> Done {
    let project = match &act.agent {
        Agent::Thread(caller) => Some(caller.project().clone()),
        Agent::Outside(_) => {
            let check = Command::Swarm(wire::Command::Report {
                batch: BatchId("any".into()),
            });
            if let Err(result) = agent::allow(act, &check).await {
                return Done::fresh(result);
            }
            text(arguments, "project").map(ProjectId)
        }
    };
    let only = text(arguments, "batch").map(BatchId);
    let thread = act.agent.thread().map(|caller| caller.id().clone());
    let listed = act
        .commander
        .read(move |core| {
            let mut batches = super::snapshot(core, core.now())?;
            if let Some(thread) = thread {
                let role = crate::captain::part(core.conn(), &thread)?;
                batches.retain(|b| {
                    b.items.iter().all(|item| item.project == b.project) || belongs(&b.owner, role.as_ref())
                });
            }
            Ok::<_, crate::Error>(batches)
        })
        .await;
    match listed {
        Ok(batches) => {
            let shown: Vec<Value> = batches
                .into_iter()
                .filter(|b| project.as_ref().is_none_or(|p| &b.project == p))
                .filter(|b| only.as_ref().is_none_or(|id| &b.id == id))
                .map(|b| {
                    let rollup = b.rollup();
                    let mut value = serde_json::to_value(&b).unwrap_or_default();
                    value["rollup"] = serde_json::to_value(rollup).unwrap_or_default();
                    value
                })
                .collect();
            // Issues agents file (I1): the issues each batch's threads filed.
            let mut shown = shown;
            for value in &mut shown {
                let id = value["id"].as_str().unwrap_or_default().to_owned();
                let filed = act
                    .commander
                    .read(move |core| crate::feedback::filed_by_batch(core.conn(), &id))
                    .await
                    .unwrap_or_default();
                value["issues_filed"] = json!(filed.iter().map(|seq| format!("#{seq}")).collect::<Vec<_>>());
            }
            ToolResult::json(&json!({ "batches": shown })).into()
        }
        Err(error) => ToolResult::error(format!("FTLL's construct failed: {error}")).into(),
    }
}

pub async fn cancel(act: &Act, arguments: &Value) -> Done {
    let batch = match reach(act, arguments, |batch| wire::Command::Cancel { batch }).await {
        Ok(batch) => batch,
        Err(result) => return result.into(),
    };
    let wanted = batch.clone();
    let caller = act.agent.thread().cloned();
    let canceled = act
        .commander
        .with(move |inner| {
            let now = inner.core.now();
            check_access(&inner.core, &wanted, caller.as_ref())?;
            super::cancel(&mut inner.core, &wanted, now)
        })
        .await;
    match canceled {
        Ok(()) => Done::kept(ToolResult::json(&json!({ "ok": true, "batch": batch }))),
        Err(error) => Done::fresh(agent::refused(error)),
    }
}

pub async fn report(act: &Act, arguments: &Value) -> Done {
    let batch = match reach(act, arguments, |batch| wire::Command::Report { batch }).await {
        Ok(batch) => batch,
        Err(result) => return result.into(),
    };
    let caller = act.agent.thread().cloned();
    match act
        .commander
        .read(move |core| {
            check_access(core, &batch, caller.as_ref())?;
            super::report(core.conn(), &batch)
        })
        .await
    {
        Ok(text) => ToolResult::ok(text).into(),
        Err(error) => agent::refused(error).into(),
    }
}
