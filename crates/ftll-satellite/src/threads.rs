//! Threads, runs and turn items: constructors and the rule for closing a run.

use ftll_protocol::{
    ItemStatus, ProjectId, Run, RunId, RunOutcome, RunStatus, Thread, ThreadId, ThreadStatus, TurnItem,
    TurnItemBody, TurnItemId,
};

pub const DEFAULT_TITLE: &str = "New thread";

pub fn new_thread(
    project: ProjectId,
    backend: &str,
    model: Option<String>,
    title: Option<String>,
    now: i64,
) -> Thread {
    let title = title.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
    // Sidebar & thread management: a title given here is the user's; without one the backend
    // names the thread.
    let title_source = if title.is_some() {
        ftll_protocol::TitleSource::User
    } else {
        ftll_protocol::TitleSource::Auto
    };
    Thread {
        id: ThreadId(format!("thr_{}", uuid::Uuid::new_v4().simple())),
        project,
        title: title.unwrap_or_else(|| DEFAULT_TITLE.to_owned()),
        backend: backend.to_owned(),
        model,
        status: ThreadStatus::Idle,
        created_at: now,
        updated_at: now,
        sidebar: ftll_protocol::ThreadSidebar {
            title_source,
            ..Default::default()
        },
        // git
        workspace: None,
        // Commander: a satellite's threads are its own.
        machine: None,
    }
}

pub fn new_run(thread: ThreadId, now: i64) -> Run {
    Run {
        id: RunId(format!("run_{}", uuid::Uuid::new_v4().simple())),
        thread,
        status: RunStatus::Running,
        started_at: now,
        ended_at: None,
    }
}

pub fn new_item_id() -> TurnItemId {
    TurnItemId(format!("itm_{}", uuid::Uuid::new_v4().simple()))
}

/// What an item still running becomes when its run ends: text keeps what streamed and stops
/// streaming; anything else that never finished failed with the run.
pub fn close(mut item: TurnItem, outcome: &RunOutcome, now: i64) -> TurnItem {
    item.ended_at = item.ended_at.or(Some(now));
    match &mut item.body {
        TurnItemBody::AssistantMessage { streaming, .. } | TurnItemBody::Reasoning { streaming, .. } => {
            *streaming = false;
            item.status = ItemStatus::Completed;
        }
        _ => {
            item.status = match outcome {
                RunOutcome::Completed => ItemStatus::Completed,
                _ => ItemStatus::Failed,
            };
        }
    }
    item
}

/// An item's new body, keeping what the old one had and the new one lacks: a late or partial
/// update (a tool's result without its command, say) never erases detail already recorded.
pub fn merge_body(before: TurnItemBody, after: TurnItemBody) -> TurnItemBody {
    match (before, after) {
        (
            TurnItemBody::CommandExecution {
                command,
                output,
                exit_code,
            },
            TurnItemBody::CommandExecution {
                command: c,
                output: o,
                exit_code: e,
            },
        ) => TurnItemBody::CommandExecution {
            command: if c.is_empty() { command } else { c },
            output: o.or(output),
            exit_code: e.or(exit_code),
        },
        (
            TurnItemBody::Tool {
                name,
                input,
                output,
                images,
                metadata,
            },
            TurnItemBody::Tool {
                name: n,
                input: i,
                output: o,
                images: im,
                metadata: m,
            },
        ) => TurnItemBody::Tool {
            name: if n == "tool" { name } else { n },
            input: if i.is_null() { input } else { i },
            output: o.or(output),
            images: if im.is_empty() { images } else { im },
            metadata: if m.is_null() { metadata } else { m },
        },
        (TurnItemBody::FileChange { path, diffs }, TurnItemBody::FileChange { path: p, diffs: d }) => {
            TurnItemBody::FileChange {
                path: if p.is_empty() { path } else { p },
                diffs: if d.is_empty() { diffs } else { d },
            }
        }
        // Transcript: a card keeps its child and the call's details through a bare update.
        (
            TurnItemBody::Subagent {
                session,
                agent,
                description,
                prompt,
                result,
            },
            TurnItemBody::Subagent {
                session: s,
                agent: a,
                description: d,
                prompt: p,
                result: r,
            },
        ) => TurnItemBody::Subagent {
            session: if s.is_empty() { session } else { s },
            agent: if a.is_empty() { agent } else { a },
            description: if d.is_empty() { description } else { d },
            prompt: if p.is_empty() { prompt } else { p },
            result: r.or(result),
        },
        (
            TurnItemBody::ApprovalRequest {
                approval,
                action,
                resources,
                decision,
            },
            TurnItemBody::ApprovalRequest {
                action: a,
                resources: r,
                decision: d,
                ..
            },
        ) => TurnItemBody::ApprovalRequest {
            approval,
            action: if a.is_empty() { action } else { a },
            resources: if r.is_empty() { resources } else { r },
            decision: d.or(decision),
        },
        (
            TurnItemBody::AssistantMessage { text, .. },
            TurnItemBody::AssistantMessage { text: t, streaming },
        ) => TurnItemBody::AssistantMessage {
            text: if t.is_empty() { text } else { t },
            streaming,
        },
        (TurnItemBody::Reasoning { text, .. }, TurnItemBody::Reasoning { text: t, streaming }) => {
            TurnItemBody::Reasoning {
                text: if t.is_empty() { text } else { t },
                streaming,
            }
        }
        // A generic tool update (known only by its id) for a known command keeps the command.
        (
            TurnItemBody::CommandExecution {
                command,
                output,
                exit_code,
            },
            TurnItemBody::Tool { name, output: o, .. },
        ) if name == "tool" => TurnItemBody::CommandExecution {
            command,
            output: o.or(output),
            exit_code,
        },
        // So does one for a known file change: it keeps the file.
        (TurnItemBody::FileChange { path, diffs }, TurnItemBody::Tool { name, .. }) if name == "tool" => {
            TurnItemBody::FileChange { path, diffs }
        }
        // Anything else (a generic tool now known by what it is, say) is taken as it comes.
        (_, after) => after,
    }
}
