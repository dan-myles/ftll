//! `ftll_thread`: launch threads on any machine, and follow them.
//!
//! - `launch` places the thread once per call (the machine is written down before anything is
//!   sent, so a rerun goes to the same machine), creates it there under `<request>/create` and
//!   sends the brief under `<request>/brief`, so a rerun after a crash makes nothing twice. The
//!   create needs the machine online now: with nothing created there is nothing to send the brief
//!   to later. The brief and follow-ups go `when_online`, as every agent's routed command does.
//! - `read` and `wait` read the mirror, so they work while the thread's machine is offline.
//! - A brief or follow-up queued for an offline machine is noted by its outbox request id
//!   (`tool_children.pending`), so `wait` waits for it to be delivered and its run to finish, not
//!   for the run before it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use ftll_mcp::tools::thread::{
    Action, Launch, Launched, NAME, READ_DEFAULT, READ_MAX, Read, Send, USAGE, WAIT_DEFAULT, WAIT_MAX, Wait,
};
use ftll_mcp::tools::{parse, text};
use ftll_protocol::placement::{self, Delivery, Place};
use ftll_protocol::tool::ToolResult;
use ftll_protocol::{
    Command, ErrorCode, ItemStatus, MachineId, ProjectId, Reply, RequestId, RpcError, RunId, Thread,
    ThreadId, ThreadStatus, TurnItem, TurnItemBody, TurnItemId,
};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use serde_json::json;

use super::access::{self, Need};
use super::{BoxFuture, Ctx, Done, Handler};
use crate::Commander;
use crate::core::Core;
use crate::outbox::State;
use crate::server::router;

/// How long an agent's routed command may wait for its machine: a day.
pub const AGENT_TTL: u64 = 24 * 60 * 60 * 1000;
/// The most threads `list` shows.
const LIST_MAX: usize = 50;
/// The most characters of one transcript entry `read` shows.
const ENTRY_MAX: usize = 2_000;

fn agent_delivery() -> Delivery {
    Delivery::WhenOnline { ttl: AGENT_TTL }
}

pub struct ThreadTool;

impl Handler for ThreadTool {
    fn name(&self) -> &'static str {
        NAME
    }

    fn run<'a>(&'a self, ctx: &'a Ctx, arguments: serde_json::Value) -> BoxFuture<'a, Done> {
        Box::pin(async move {
            let action = match parse::<Action>(&arguments, USAGE) {
                Ok(action) => action,
                Err(result) => return result.into(),
            };
            match action {
                Action::Launch(launch) => self::launch(ctx, launch).await,
                Action::List => list(ctx).await,
                Action::Read(read) => self::read(ctx, read).await,
                Action::Wait(wait) => self::wait(ctx, wait).await,
                Action::Send(send) => self::send(ctx, send).await,
            }
        })
    }
}

fn failed(error: impl std::fmt::Display) -> Done {
    Done::fresh(ToolResult::error(format!("FTLL's commander failed: {error}")))
}

/// A routed command's error, for the agent.
fn refused(error: RpcError) -> Done {
    let text = match error.code {
        ErrorCode::Unreachable => format!(
            "{} Nothing new was started; call again in a moment.",
            error.message
        ),
        _ => error.message,
    };
    Done::fresh(ToolResult::error(text))
}

async fn launch(ctx: &Ctx, launch: Launch) -> Done {
    if let Err(result) = text("brief", &launch.brief) {
        return result.into();
    }
    let project = match access::launch_project(&ctx.caller, launch.project.as_ref()) {
        Ok(project) => project,
        Err(result) => return result.into(),
    };
    let machine = match placed(ctx, &project, launch.machine.clone()).await {
        Ok(machine) => machine,
        Err(error) => return refused(error),
    };
    let title = launch
        .title
        .as_deref()
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .map(|title| title.chars().take(120).collect());
    let create = Command::Placement(placement::Command::ThreadCreate {
        project: project.clone(),
        title,
        // A thread an agent launches runs on the agent's own model unless it names another.
        model: launch.model.clone().or_else(|| ctx.caller.thread.model.clone()),
        workspace: Default::default(),
        on: Place::Machine {
            machine: machine.clone(),
        },
    });
    let commander = &ctx.commander;
    let thread = match router::command(commander, ctx.derived("create"), create, Delivery::Now).await {
        Ok(Reply::Thread { thread }) => thread,
        Ok(other) => return failed(format!("thread.create answered {other:?}")),
        Err(error) if error.code == ErrorCode::Unreachable => {
            return Done::fresh(ToolResult::error(format!(
                "{machine} is offline, so no thread was started. Launch again without `machine` to let FTLL \
                 place it on a machine that is online, or later."
            )));
        }
        Err(error) => return refused(error),
    };
    let child = (
        thread.id.clone(),
        ctx.caller.id().clone(),
        project,
        machine.clone(),
    );
    let request = ctx.request.clone();
    let recorded = commander
        .with(move |inner| record_child(&inner.core, &child.0, &child.1, &child.2, &child.3, &request))
        .await;
    if let Err(error) = recorded {
        return failed(error);
    }
    let brief = Command::MessageSend {
        thread: thread.id.clone(),
        text: launch.brief,
        attachments: Vec::new(),
        delivery: ftll_protocol::composer::Delivery::Queue,
    };
    let (run, status) = match router::command(commander, ctx.derived("brief"), brief, agent_delivery()).await
    {
        Ok(Reply::MessageSent { run, .. }) => {
            if let Err(error) = set_run(commander, &thread.id, &run).await {
                return failed(error);
            }
            (Some(run), "running")
        }
        Ok(Reply::Queued { .. }) => {
            if let Err(error) = set_pending(commander, &thread.id, &ctx.derived("brief")).await {
                return failed(error);
            }
            (None, "queued until its machine is back")
        }
        Ok(other) => return failed(format!("message.send answered {other:?}")),
        Err(error) => return refused(error),
    };
    tracing::info!(caller = %ctx.caller.id(), thread = %thread.id, %machine, "an agent launched a thread");
    let launched = Launched {
        thread: thread.id,
        machine,
        run,
        status: status.into(),
    };
    Done::kept(ToolResult::json(&json!({
        "launched": launched,
        "next": "Call this tool with action `wait` and this thread to get its answer.",
    })))
}

/// The machine this call's launch goes to: chosen on its first run and kept, so a rerun after a
/// crash creates the thread where the first run may already have.
async fn placed(ctx: &Ctx, project: &ProjectId, asked: Option<MachineId>) -> Result<MachineId, RpcError> {
    let (request, project) = (ctx.request.clone(), project.clone());
    ctx.commander
        .with(move |inner| {
            let core = &inner.core;
            let internal = |e: rusqlite::Error| RpcError::new(ErrorCode::Internal, e.to_string());
            let chosen: Option<String> = core
                .conn()
                .query_row(
                    "SELECT machine FROM tool_launches WHERE request = ?1",
                    [request.as_str()],
                    |row| row.get(0),
                )
                .optional()
                .map_err(internal)?;
            if let Some(machine) = chosen {
                return Ok(MachineId(machine));
            }
            let on = match asked {
                Some(machine) => Place::Machine { machine },
                None => Place::Auto,
            };
            let machine = core.place(&project, &on)?;
            core.conn()
                .execute(
                    "INSERT INTO tool_launches (request, machine, at) VALUES (?1, ?2, ?3)",
                    params![request.as_str(), machine.as_str(), ftll_store::now()],
                )
                .map_err(internal)?;
            Ok(machine)
        })
        .await
}

fn record_child(
    core: &Core,
    thread: &ThreadId,
    parent: &ThreadId,
    project: &ProjectId,
    machine: &MachineId,
    request: &ftll_protocol::RequestId,
) -> crate::Result<()> {
    core.conn().execute(
        "INSERT OR IGNORE INTO tool_children (thread, parent, project, machine, request, at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            thread.as_str(),
            parent.as_str(),
            project.as_str(),
            machine.as_str(),
            request.as_str(),
            ftll_store::now()
        ],
    )?;
    Ok(())
}

/// Notes `run` as the one `wait` waits for in `thread`.
async fn set_run(commander: &Arc<Commander>, thread: &ThreadId, run: &RunId) -> crate::Result<()> {
    let (thread, run) = (thread.clone(), run.clone());
    commander
        .with(move |inner| {
            inner.core.conn().execute(
                "UPDATE tool_children SET run = ?2, pending = NULL WHERE thread = ?1",
                params![thread.as_str(), run.as_str()],
            )?;
            Ok(())
        })
        .await
}

/// Notes `request`, a message queued in the outbox for `thread`'s offline machine, as the one
/// `wait` waits for in `thread`: until it is delivered, and then until the run it starts finishes.
async fn set_pending(
    commander: &Arc<Commander>,
    thread: &ThreadId,
    request: &RequestId,
) -> crate::Result<()> {
    let (thread, request) = (thread.clone(), request.clone());
    commander
        .with(move |inner| {
            inner.core.conn().execute(
                "UPDATE tool_children SET pending = ?2 WHERE thread = ?1",
                params![thread.as_str(), request.as_str()],
            )?;
            Ok(())
        })
        .await
}

/// The outbox delivered queued `request`: if it is a message an agent's tool queued and it
/// started a run, that run is the one `wait` waits for now. [`summary`] reads the outbox too, so a
/// crash before this runs loses nothing.
pub(crate) fn follow_up_delivered(
    core: &Core,
    request: &RequestId,
    outcome: &Result<Reply, RpcError>,
) -> crate::Result<()> {
    if let Ok(Reply::MessageSent { run, .. }) = outcome {
        core.conn().execute(
            "UPDATE tool_children SET run = ?2, pending = NULL WHERE pending = ?1",
            params![request.as_str(), run.as_str()],
        )?;
    }
    Ok(())
}

/// One thread as `list`, `wait` and `send` describe it.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct Summary {
    thread: ThreadId,
    title: String,
    machine: MachineId,
    status: ThreadStatus,
    /// The run `wait` waits for, when one was started through these tools.
    #[serde(skip_serializing_if = "Option::is_none")]
    run: Option<RunId>,
    /// Whether that run finished.
    #[serde(skip_serializing_if = "Option::is_none")]
    finished: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_message: Option<String>,
    /// Why a message queued for the thread's machine never started a run.
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
}

impl Summary {
    /// Whether the thread's agent is done with its turn: the run `wait` waits for has finished,
    /// or, with none, nothing runs.
    fn settled(&self) -> bool {
        match self.finished {
            Some(finished) => finished,
            None => !matches!(
                self.status,
                ThreadStatus::Running | ThreadStatus::NeedsApproval | ThreadStatus::NeedsInput
            ),
        }
    }
}

/// `thread` as the mirror has it now.
fn summary(core: &Core, thread: &Thread, machine: &MachineId) -> crate::Result<Summary> {
    // An agent launched it: the run `wait` waits for, and the message queued for its machine that
    // hasn't started that run yet.
    let launched: Option<(Option<String>, Option<String>)> = core
        .conn()
        .query_row(
            "SELECT run, pending FROM tool_children WHERE thread = ?1",
            [thread.id.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let (mut run, pending) = match &launched {
        Some((run, pending)) => (run.clone().map(RunId), pending.clone().map(RequestId)),
        None => (None, None),
    };
    // The queued message, as the outbox has it now: still waiting for its machine, or delivered
    // (its run is the one to wait for), or never to start a run.
    let mut queued = false;
    let mut note = None;
    match pending
        .as_ref()
        .map(|request| core.outbox_state(request))
        .transpose()?
        .flatten()
    {
        Some(State::Queued { .. }) => queued = true,
        Some(State::Delivered(outcome)) => match *outcome {
            Ok(Reply::MessageSent { run: started, .. }) => run = Some(started),
            Ok(other) => note = Some(format!("The queued message was answered {other:?}.")),
            Err(error) => note = Some(format!("The queued message was refused: {}", error.message)),
        },
        Some(expired @ State::Expired { .. }) => {
            note = expired
                .answer()
                .err()
                .map(|error| format!("The queued message: {}.", error.message));
        }
        // Forgotten by the outbox long after it finished; the run noted before stands.
        None => {}
    }
    let log = core.thread_log(&thread.id).cloned();
    let store = log.as_ref().and_then(|log| core.mirror_store(log));
    let (finished, last_message) = match store {
        Some(store) => {
            let finished = match &run {
                _ if queued => Some(false),
                Some(run) => Some(
                    store
                        .conn()
                        .query_row("SELECT status FROM runs WHERE id = ?1", [run.as_str()], |row| {
                            row.get::<_, String>(0)
                        })
                        .optional()?
                        .is_some_and(|status| status != "running"),
                ),
                // Launched before follow-ups were noted (or a crash before its brief's answer was):
                // unsettled until a run shows up there.
                None if pending.is_none() && launched.is_some() => {
                    let any: Option<i64> = store
                        .conn()
                        .query_row(
                            "SELECT 1 FROM runs WHERE thread = ?1 LIMIT 1",
                            [thread.id.as_str()],
                            |row| row.get(0),
                        )
                        .optional()?;
                    any.is_none().then_some(false)
                }
                None => None,
            };
            (finished, last_message(store, &thread.id)?)
        }
        None => (queued.then_some(false), None),
    };
    Ok(Summary {
        thread: thread.id.clone(),
        title: thread.title.clone(),
        machine: machine.clone(),
        status: thread.status,
        run,
        finished,
        last_message,
        note,
    })
}

/// The text of the thread's last finished assistant message.
pub(crate) fn last_message(store: &ftll_store::Store, thread: &ThreadId) -> crate::Result<Option<String>> {
    let id: Option<String> = store
        .conn()
        .query_row(
            "SELECT id FROM items WHERE thread = ?1
               AND json_extract(json, '$.body.type') = 'assistant_message'
             ORDER BY ordinal DESC LIMIT 1",
            [thread.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    let Some(id) = id else {
        return Ok(None);
    };
    Ok(store.item(&TurnItemId(id))?.and_then(|item| match item.body {
        TurnItemBody::AssistantMessage { text, .. } => Some(text),
        _ => None,
    }))
}

async fn list(ctx: &Ctx) -> Done {
    let caller = ctx.caller.id().clone();
    let listed = ctx
        .commander
        .read(move |core| {
            let children: Vec<(String, String)> = {
                let mut statement = core.conn().prepare(
                    "SELECT thread, machine FROM tool_children WHERE parent = ?1 ORDER BY at DESC LIMIT ?2",
                )?;
                let rows = statement.query_map(params![caller.as_str(), LIST_MAX as i64], |row| {
                    Ok((row.get(0)?, row.get(1)?))
                })?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            let mut listed = Vec::new();
            for (thread, machine) in children {
                let thread = ThreadId(thread);
                let found = core
                    .thread_log(&thread)
                    .and_then(|log| core.mirror_store(log))
                    .and_then(|store| store.thread(&thread).ok().flatten());
                if let Some(found) = found {
                    let mut summary = summary(core, &found, &MachineId(machine))?;
                    summary.last_message = None;
                    listed.push(summary);
                }
            }
            Ok::<_, crate::Error>(listed)
        })
        .await;
    match listed {
        Ok(listed) => ToolResult::json(&json!({ "threads": listed })).into(),
        Err(error) => failed(error),
    }
}

async fn read(ctx: &Ctx, read: Read) -> Done {
    let last = read.last.unwrap_or(READ_DEFAULT).clamp(1, READ_MAX);
    let caller = ctx.caller.clone();
    let shown = ctx
        .commander
        .read(move |core| {
            let target = access::target(core, &caller, &read.thread, Need::Read)?;
            let store = core
                .thread_log(&read.thread)
                .and_then(|log| core.mirror_store(log))
                .ok_or_else(|| ToolResult::error("FTLL lost track of that thread's machine."))?;
            let items = last_items(store, &read.thread, last)
                .map_err(|error| ToolResult::error(format!("FTLL's commander failed: {error}")))?;
            let summary = summary(core, &target.thread, &target.machine)
                .map_err(|error| ToolResult::error(format!("FTLL's commander failed: {error}")))?;
            Ok::<_, ToolResult>(render(&summary, &items))
        })
        .await;
    match shown {
        Ok(text) => ToolResult::ok(text).into(),
        Err(result) => result.into(),
    }
}

/// The thread's last `count` transcript entries, oldest first.
fn last_items(store: &ftll_store::Store, thread: &ThreadId, count: u32) -> crate::Result<Vec<TurnItem>> {
    let ids: Vec<String> = {
        let mut statement = store
            .conn()
            .prepare("SELECT id FROM items WHERE thread = ?1 ORDER BY ordinal DESC LIMIT ?2")?;
        let rows = statement.query_map(params![thread.as_str(), i64::from(count)], |row| row.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let mut items = Vec::with_capacity(ids.len());
    for id in ids.into_iter().rev() {
        if let Some(item) = store.item(&TurnItemId(id))? {
            items.push(item);
        }
    }
    Ok(items)
}

fn clip(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= ENTRY_MAX {
        return text.to_owned();
    }
    let mut clipped: String = text.chars().take(ENTRY_MAX).collect();
    clipped.push_str(" …");
    clipped
}

/// A transcript as an agent reads it: one entry per item, the way a person would summarise it.
fn render(summary: &Summary, items: &[TurnItem]) -> String {
    let mut out = format!(
        "Thread {} \"{}\" on {} ({}).\n",
        summary.thread,
        summary.title,
        summary.machine,
        serde_json::to_value(summary.status)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default()
    );
    for item in items {
        let running = if item.status == ItemStatus::Running {
            " (running)"
        } else {
            ""
        };
        let entry = match &item.body {
            TurnItemBody::UserMessage { text, .. } => format!("User: {}", clip(text)),
            TurnItemBody::AssistantMessage { text, .. } => format!("Assistant{running}: {}", clip(text)),
            TurnItemBody::Reasoning { .. } => continue,
            TurnItemBody::CommandExecution {
                command, exit_code, ..
            } => match exit_code {
                Some(code) => format!("Ran `{}` (exit {code})", clip(command)),
                None => format!("Ran `{}`{running}", clip(command)),
            },
            TurnItemBody::FileChange { path, .. } => format!("Changed {path}"),
            TurnItemBody::Tool { name, output, .. } => match output {
                Some(output) => format!("Tool {name}: {}", clip(output)),
                None => format!("Tool {name}{running}"),
            },
            TurnItemBody::ApprovalRequest { action, decision, .. } => match decision {
                Some(decision) => format!("Asked to {action}: {decision:?}"),
                None => format!("Waiting for the user to approve: {action}"),
            },
            // Approvals
            TurnItemBody::UserInputRequest { title, answers, .. } => match answers {
                Some(_) => format!("Asked the user: {}", clip(title)),
                None if item.status == ItemStatus::Running => {
                    format!("Waiting for the user to answer: {}", clip(title))
                }
                None => format!("Asked the user, no answer: {}", clip(title)),
            },
            TurnItemBody::Error { message } => format!("Error: {}", clip(message)),
            TurnItemBody::SystemNotice { message } => format!("Notice: {}", clip(message)),
            TurnItemBody::TodoList { todos } => format!("Plan: {} steps", todos.len()),
            TurnItemBody::Subagent { description, .. } => format!("Subagent: {}", clip(description)),
            TurnItemBody::Compaction { .. } => "The conversation was summarised.".into(),
            TurnItemBody::Usage { .. } => continue,
        };
        out.push_str("- ");
        out.push_str(&entry);
        out.push('\n');
    }
    if items.is_empty() {
        out.push_str("No transcript yet.\n");
    }
    out
}

async fn wait(ctx: &Ctx, wait: Wait) -> Done {
    let seconds = wait.timeout_secs.unwrap_or(WAIT_DEFAULT).clamp(1, WAIT_MAX);
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let mut ingests = ctx.commander.ingests();
    loop {
        let (caller, thread) = (ctx.caller.clone(), wait.thread.clone());
        let now = ctx
            .commander
            .read(move |core| {
                let target = access::target(core, &caller, &thread, Need::Read)?;
                summary(core, &target.thread, &target.machine)
                    .map_err(|error| ToolResult::error(format!("FTLL's commander failed: {error}")))
            })
            .await;
        let summary = match now {
            Ok(summary) => summary,
            Err(result) => return result.into(),
        };
        if summary.settled() {
            return ToolResult::json(&summary).into();
        }
        let changed = tokio::time::timeout_at(deadline.into(), ingests.changed()).await;
        if !matches!(changed, Ok(Ok(()))) {
            return ToolResult::json(&json!({
                "thread": summary.thread,
                "status": summary.status,
                "note": format!("Still going after {seconds} s. Call wait again to keep waiting."),
            }))
            .into();
        }
    }
}

async fn send(ctx: &Ctx, send: Send) -> Done {
    if let Err(result) = text("text", &send.text) {
        return result.into();
    }
    let (caller, thread) = (ctx.caller.clone(), send.thread.clone());
    let target = ctx
        .commander
        .read(move |core| access::target(core, &caller, &thread, Need::Operate))
        .await;
    let target = match target {
        Ok(target) => target,
        Err(result) => return result.into(),
    };
    let command = Command::MessageSend {
        thread: send.thread.clone(),
        text: send.text,
        attachments: Vec::new(),
        delivery: ftll_protocol::composer::Delivery::Queue,
    };
    match router::command(&ctx.commander, ctx.derived("send"), command, agent_delivery()).await {
        Ok(Reply::MessageSent { run, .. }) => {
            if let Err(error) = set_run(&ctx.commander, &send.thread, &run).await {
                return failed(error);
            }
            Done::kept(ToolResult::json(&json!({
                "thread": send.thread,
                "run": run,
                "status": "running",
            })))
        }
        Ok(Reply::Queued { machine, .. }) => {
            if let Err(error) = set_pending(&ctx.commander, &send.thread, &ctx.derived("send")).await {
                return failed(error);
            }
            Done::kept(ToolResult::json(&json!({
                "thread": send.thread,
                "status": format!("queued: {machine} is offline, and gets the message when it is back"),
            })))
        }
        Ok(other) => failed(format!("message.send answered {other:?}")),
        Err(error) if error.code == ErrorCode::Conflict => Done::fresh(ToolResult::error(format!(
            "Thread {} on {} is still working on its last message. Wait for it, then send.",
            send.thread, target.machine
        ))),
        Err(error) => refused(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(status: ThreadStatus, finished: Option<bool>) -> Summary {
        Summary {
            thread: "t1".into(),
            title: "Ping".into(),
            machine: "studio".into(),
            status,
            run: finished.map(|_| "r1".into()),
            finished,
            last_message: None,
            note: None,
        }
    }

    #[test]
    fn a_thread_settles_when_the_run_waited_for_finishes() {
        assert!(
            !summary(ThreadStatus::Idle, Some(false)).settled(),
            "its run isn't mirrored yet"
        );
        assert!(summary(ThreadStatus::Idle, Some(true)).settled());
        assert!(!summary(ThreadStatus::Running, None).settled());
        assert!(!summary(ThreadStatus::NeedsInput, None).settled());
        assert!(summary(ThreadStatus::Failed, None).settled());
    }

    #[test]
    fn a_transcript_reads_as_entries() {
        let item = |ordinal, body| TurnItem {
            id: TurnItemId(format!("i{ordinal}")),
            thread: "t1".into(),
            run: None,
            ordinal,
            status: ItemStatus::Completed,
            body,
            parent: None,
            started_at: None,
            ended_at: None,
        };
        let items = [
            item(
                0,
                TurnItemBody::UserMessage {
                    text: "Reply with exactly: pong".into(),
                    attachments: Default::default(),
                },
            ),
            item(
                1,
                TurnItemBody::Reasoning {
                    text: "hm".into(),
                    streaming: false,
                },
            ),
            item(
                2,
                TurnItemBody::AssistantMessage {
                    text: "pong".into(),
                    streaming: false,
                },
            ),
        ];
        let text = render(&summary(ThreadStatus::Idle, None), &items);
        assert_eq!(
            text,
            "Thread t1 \"Ping\" on studio (idle).\n- User: Reply with exactly: pong\n- Assistant: pong\n"
        );
        assert!(clip(&"x".repeat(ENTRY_MAX + 5)).ends_with(" …"));
    }
}
