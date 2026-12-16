//! The rest of FTLL as tools (unit M1): `ftll_project`, `ftll_swarm`, `ftll_queue`,
//! `ftll_automation`, `ftll_git`, `ftll_files`, `ftll_settings`, `ftll_account`, `ftll_loadout`
//! and, for outside agents, `memory`. Their one-command actions go through
//! [`agent::passthrough`]; the typed ones read the commander's own state, or a machine's stream
//! once ([`crate::server::agents::collect`]).

use std::time::{Duration, Instant};

use ftll_mcp::tools::commands;
use ftll_mcp::tools::fleet::{
    ACCOUNT, AUTOMATION, AUTOPILOT, FILES, FILES_USAGE, FilesAction, GIT, GREP_MAX, LOADOUT, MEMORY, PROJECT,
    QUEUE, SETTINGS, SWARM,
};
use ftll_mcp::tools::parse;
use ftll_protocol::files::{GrepQuery, Scope};
use ftll_protocol::placement::Delivery;
use ftll_protocol::tool::ToolResult;
use ftll_protocol::{Command, Reply, Request, StreamItem, ThreadId};
use serde_json::{Value, json};

use super::access::Need;
use super::agent::{self, Act, Agent, AgentTool};
use super::{BoxFuture, Done};
use crate::server::{agents, router};

/// How long `git status` waits for the machine's first status.
const STATUS_WAIT: Duration = Duration::from_secs(15);
/// How long `files grep` searches.
const GREP_WAIT: Duration = Duration::from_millis(ftll_protocol::files::GREP_BUDGET_MS + 5_000);

/// One of the tools above, by name.
pub struct FleetTool {
    pub name: &'static str,
}

impl FleetTool {
    pub const ALL: [FleetTool; 11] = [
        FleetTool { name: AUTOPILOT },
        FleetTool { name: PROJECT },
        FleetTool { name: SWARM },
        FleetTool { name: QUEUE },
        FleetTool { name: AUTOMATION },
        FleetTool { name: GIT },
        FleetTool { name: FILES },
        FleetTool { name: SETTINGS },
        FleetTool { name: ACCOUNT },
        FleetTool { name: LOADOUT },
        FleetTool { name: MEMORY },
    ];
}

fn failed(error: impl std::fmt::Display) -> Done {
    Done::fresh(ToolResult::error(format!("FTLL's commander failed: {error}")))
}

impl AgentTool for FleetTool {
    fn name(&self) -> &'static str {
        self.name
    }

    fn run<'a>(&'a self, act: &'a Act, arguments: Value) -> BoxFuture<'a, Done> {
        Box::pin(async move {
            let Some(action) = arguments.get("action").and_then(Value::as_str) else {
                return ToolResult::error(format!(
                    "Call {} with an `action`; its description lists them.",
                    self.name
                ))
                .into();
            };
            if let Some(row) = commands::find(self.name, action) {
                if self.name == MEMORY && matches!(act.agent, Agent::Thread(_)) {
                    return ToolResult::error("In a thread, use project_memory for your project's memory.")
                        .into();
                }
                return agent::passthrough(act, row, &arguments).await;
            }
            match (self.name, action) {
                (SWARM, "list") => swarms(act).await,
                (SWARM, "peers") => peers(act).await,
                // Batches (H10)
                (SWARM, "launch") => crate::swarm::tool::launch(act, &arguments).await,
                (SWARM, "status") => crate::swarm::tool::status(act, &arguments).await,
                (SWARM, "cancel") => crate::swarm::tool::cancel(act, &arguments).await,
                (SWARM, "report") => crate::swarm::tool::report(act, &arguments).await,
                (QUEUE, "list") => queue(act).await,
                (AUTOMATION, "list") => automations(act).await,
                (GIT, "status") => git_status(act, &arguments).await,
                (GIT, "pr") => git_pr(act, &arguments).await,
                (FILES, "grep") => grep(act, &arguments).await,
                (ACCOUNT, "list") => accounts(act, &arguments).await,
                _ => ToolResult::error(format!(
                    "{} has no action {action:?}; its description lists them.",
                    self.name
                ))
                .into(),
            }
        })
    }
}

/// Return only the current orchestrator of each other active swarm in this project.
/// Read and send still check the target in the thread tool, including its hop and rate bounds.
async fn peers(act: &Act) -> Done {
    let denied = || ToolResult::error("Only a named swarm's current orchestrator can list its peers.");
    let Some(caller) = act.agent.thread() else {
        return denied().into();
    };
    let thread = caller.id().clone();
    let project = caller.project().clone();
    let result = act
        .commander
        .read(move |core| -> crate::Result<Option<Value>> {
            let conn = core.conn();
            let args = [project.as_str(), thread.as_str()];
            let active: bool = conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM captains WHERE project=?1 AND thread=?2 AND archived=0)",
                args,
                |row| row.get(0),
            )?;
            if !active {
                return Ok(None);
            }
            let mut query = conn.prepare(
                "SELECT id, name, thread FROM captains
                 WHERE project = ?1 AND archived = 0 AND thread IS NOT NULL AND thread <> ?2
                 ORDER BY name, id LIMIT 101",
            )?;
            let rows = query.query_map(args, |r| {
                let captain: String = r.get(0)?;
                let name: String = r.get(1)?;
                let thread: String = r.get(2)?;
                Ok(json!({ "captain": captain, "name": name, "thread": thread }))
            })?;
            let mut peers = rows.collect::<rusqlite::Result<Vec<_>>>()?;
            let more = peers.len() > 100;
            peers.truncate(100);
            Ok(Some(json!({ "peers": peers, "more": more })))
        })
        .await;
    match result {
        Ok(Some(list)) => ToolResult::json(&list).into(),
        Ok(None) => denied().into(),
        Err(e) => failed(e),
    }
}

async fn swarms(act: &Act) -> Done {
    match act
        .commander
        .read(|core| crate::hub::snapshot(core, ftll_store::now()))
        .await
    {
        Ok(hubs) => {
            ToolResult::json(&agent::redacted(serde_json::to_value(&hubs).unwrap_or_default())).into()
        }
        Err(error) => failed(error),
    }
}

async fn queue(act: &Act) -> Done {
    match act
        .commander
        .read(|core| crate::queue::snapshot(core, ftll_store::now()))
        .await
    {
        Ok((queue, _)) => {
            ToolResult::json(&agent::redacted(serde_json::to_value(&queue).unwrap_or_default())).into()
        }
        Err(error) => failed(error),
    }
}

async fn automations(act: &Act) -> Done {
    match act
        .commander
        .read(|core| crate::scheduler::snapshot(core, None))
        .await
    {
        Ok(all) => ToolResult::json(&agent::redacted(serde_json::to_value(&all).unwrap_or_default())).into(),
        Err(error) => failed(error),
    }
}

/// The `thread` argument, and the thread if the agent may read it.
async fn readable(act: &Act, arguments: &Value) -> Result<ThreadId, ToolResult> {
    let thread = arguments
        .get("thread")
        .and_then(Value::as_str)
        .map(|t| ThreadId(t.to_owned()))
        .ok_or_else(|| ToolResult::error("Give the `thread` whose workspace it is."))?;
    super::thread::reach(act, &thread, Need::Read).await?;
    Ok(thread)
}

async fn git_status(act: &Act, arguments: &Value) -> Done {
    let thread = match readable(act, arguments).await {
        Ok(thread) => thread,
        Err(result) => return result.into(),
    };
    let wanted = thread.clone();
    let machine = match act.commander.read(move |core| core.thread_machine(&wanted)).await {
        Ok(machine) => machine,
        Err(error) => return agent::refused(error).into(),
    };
    let request = Request::SubscribeLive {
        thread: thread.clone(),
    };
    let deadline = Instant::now() + STATUS_WAIT;
    match agents::collect(
        &act.commander,
        &machine,
        &act.request,
        request,
        deadline,
        |item| !matches!(item, StreamItem::Git(_)),
    )
    .await
    {
        Ok(items) => match items.into_iter().find_map(|item| match item {
            StreamItem::Git(status) => Some(status),
            _ => None,
        }) {
            Some(status) => {
                ToolResult::json(&json!({ "thread": thread, "machine": machine, "git": status })).into()
            }
            None => ToolResult::error(format!(
                "{machine} sent no git status for {thread} in time. Try again."
            ))
            .into(),
        },
        Err(error) => agent::refused(error).into(),
    }
}

async fn git_pr(act: &Act, arguments: &Value) -> Done {
    let thread = match readable(act, arguments).await {
        Ok(thread) => thread,
        Err(result) => return result.into(),
    };
    let wanted = thread.clone();
    let found = act
        .commander
        .read(move |core| {
            core.thread_log(&wanted)
                .and_then(|log| core.mirror_store(log))
                .and_then(|store| store.thread(&wanted).ok().flatten())
        })
        .await;
    match found {
        Some(found) => match found.pr {
            Some(pr) => ToolResult::json(&json!({ "thread": thread, "pr": pr })).into(),
            None => ToolResult::json(&json!({
                "thread": thread,
                "pr": null,
                "note": "No pull request is linked. `link_pr` links one; `act` with create_pr opens one.",
            }))
            .into(),
        },
        None => ToolResult::error(format!("There is no thread {thread}.")).into(),
    }
}

async fn grep(act: &Act, arguments: &Value) -> Done {
    let FilesAction::Grep {
        scope,
        pattern,
        regex,
        case_sensitive,
        limit,
    } = match parse::<FilesAction>(arguments, FILES_USAGE) {
        Ok(action) => action,
        Err(result) => return result.into(),
    };
    if pattern.trim().is_empty() || pattern.len() > 1024 {
        return ToolResult::error("`pattern` is 1 to 1024 bytes.").into();
    }
    let limit = limit.unwrap_or(200).clamp(1, GREP_MAX) as usize;
    // The same reach as reading files there.
    let probe = Command::Files(ftll_protocol::files::Command::Editors { scope: scope.clone() });
    if let Err(result) = agent::allow(act, &probe).await {
        return result.into();
    }
    let at = scope.clone();
    let machine = act
        .commander
        .read(move |core| match at {
            Scope::Thread(thread) => core.thread_machine(&thread),
            Scope::Project(project) => core.project_machine(&project),
        })
        .await;
    let machine = match machine {
        Ok(machine) => machine,
        Err(error) => return agent::refused(error).into(),
    };
    let request = Request::SubscribeGrep {
        scope,
        query: GrepQuery {
            pattern,
            regex,
            case_sensitive,
        },
    };
    let mut lines = 0usize;
    let deadline = Instant::now() + GREP_WAIT;
    let items = agents::collect(
        &act.commander,
        &machine,
        &act.request,
        request,
        deadline,
        |item| match item {
            StreamItem::Grep(batch) => {
                lines += batch.files.iter().map(|f| f.matches.len()).sum::<usize>();
                batch.done.is_none() && lines < limit
            }
            _ => true,
        },
    )
    .await;
    let items = match items {
        Ok(items) => items,
        Err(error) => return agent::refused(error).into(),
    };
    let mut files = Vec::new();
    let mut shown = 0usize;
    let mut done = None;
    for item in items {
        let StreamItem::Grep(batch) = item else { continue };
        for mut file in batch.files {
            if shown >= limit {
                break;
            }
            file.matches.truncate(limit - shown);
            shown += file.matches.len();
            files.push(json!({
                "path": file.path,
                "lines": file.matches.iter().map(|m| json!({ "line": m.line, "text": m.text })).collect::<Vec<_>>(),
            }));
        }
        if batch.done.is_some() {
            done = batch.done;
        }
    }
    ToolResult::json(&json!({
        "files": files,
        "lines": shown,
        "complete": done.is_some_and(|d| d.stopped.is_none() && !d.partial) && shown < limit,
    }))
    .into()
}

async fn accounts(act: &Act, arguments: &Value) -> Done {
    let machine = arguments
        .get("machine")
        .and_then(Value::as_str)
        .map(|m| ftll_protocol::MachineId(m.to_owned()));
    let command = Command::Provider(ftll_protocol::provider::Command::List { machine });
    if let Err(result) = agent::allow(act, &command).await {
        return result.into();
    }
    match router::command(&act.commander, act.derived("accounts"), command, Delivery::Now).await {
        Ok(Reply::Provider(ftll_protocol::provider::Reply::Catalog { catalog })) => {
            // Names and states only.
            let providers: Vec<Value> = catalog
                .providers
                .iter()
                .map(|provider| {
                    json!({
                        "provider": provider.id,
                        "name": provider.name,
                        "ready": provider.ready,
                        "disabled": provider.disabled,
                        "accounts": provider.accounts.iter().map(|account| json!({
                            "account": account.id,
                            "label": account.label,
                            "in_use": account.active,
                            "problem": account.problem,
                        })).collect::<Vec<_>>(),
                    })
                })
                .collect();
            ToolResult::json(&json!({
                "machine": catalog.machine,
                "harness": catalog.harness,
                "default_model": catalog.default_model,
                "providers": providers,
            }))
            .into()
        }
        Ok(other) => failed(format!("provider.list answered {other:?}")),
        Err(error) => agent::refused(error).into(),
    }
}
