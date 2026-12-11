//! `project_board`, run here for the thread the link named. Reads answer from the Board as it
//! stands; changes go through [`super::apply`] under the call's request id, so a call run again
//! (an uplink resend, a commander restart) replays its first outcome.

use ftll_mcp::tools::board::{Args, MAX_LIST, NAME, Seq, USAGE};
use ftll_mcp::tools::parse;
use ftll_protocol::hub::board::{BoardView, PostKind, Tab, TaskStatus};
use ftll_protocol::tool::ToolResult;
use ftll_protocol::{RpcError, ThreadId};
use serde_json::json;

use super::{Op, Outcome, Who, apply, view};
use crate::tools::{BoxFuture, Ctx, Done, Handler};

pub struct BoardTool;

impl Handler for BoardTool {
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

fn failed(error: impl std::fmt::Display) -> Done {
    Done::fresh(ToolResult::error(format!("FTLL's commander failed: {error}")))
}

fn refused(text: impl Into<String>) -> Done {
    Done::fresh(ToolResult::error(text.into()))
}

fn status(text: &str) -> Result<TaskStatus, Done> {
    TaskStatus::parse(text.trim()).ok_or_else(|| {
        refused(format!(
            "{text:?} is not a status: todo, in_progress, in_review, done or cancelled"
        ))
    })
}

fn seqs(list: Vec<Seq>) -> Vec<u64> {
    list.into_iter().map(|s| s.0).collect()
}

fn minutes(m: Option<u32>) -> Option<i64> {
    m.map(|m| i64::from(m) * 60_000)
}

/// What the agent reads back of a change: the outcome, or why it was refused.
fn answered(answer: Result<Outcome, RpcError>) -> Done {
    match answer {
        Ok(outcome) => Done::kept(ToolResult::json(&outcome)),
        Err(error) => Done::kept(ToolResult::error(error.message)),
    }
}

/// Runs one action for `ctx`'s caller, on its own project's Board.
pub async fn run(ctx: &Ctx, args: Args) -> Done {
    let project = ctx.caller.project().clone();
    let op = match args {
        Args::ListTasks {
            status: asked,
            label,
            limit,
            offset,
        } => {
            let status = match asked.as_deref().map(status).transpose() {
                Ok(s) => s,
                Err(done) => return done,
            };
            let view = BoardView {
                status,
                labels: label.into_iter().collect(),
                offset: offset.unwrap_or(0),
                limit: limit.unwrap_or(20).clamp(1, MAX_LIST),
                ..BoardView::tasks(project, MAX_LIST)
            };
            let read = ctx.commander.read(move |core| view::page(core, &view)).await;
            return match read {
                Ok(page) => {
                    let shown = page.view.offset + u32::try_from(page.tasks.len()).unwrap_or_default();
                    Done::fresh(ToolResult::json(&json!({
                        "tasks": page.tasks,
                        "total": page.total,
                        "next_offset": (shown < page.total).then_some(shown),
                        "counts": page.counts.iter().map(|(s, n)| (s.name(), n)).collect::<std::collections::BTreeMap<_, _>>(),
                    })))
                }
                Err(error) => failed(error),
            };
        }
        Args::GetTask { task } => {
            let read = ctx
                .commander
                .read(move |core| view::detail(core.conn(), &project, task.0))
                .await;
            return match read {
                Ok(Some(detail)) => Done::fresh(ToolResult::json(&detail)),
                Ok(None) => refused(format!("There is no task #{} on this Board.", task.0)),
                Err(error) => failed(error),
            };
        }
        Args::Channels => {
            let view = BoardView {
                tab: Tab::Posts,
                ..BoardView::tasks(project, 1)
            };
            let read = ctx.commander.read(move |core| view::page(core, &view)).await;
            return match read {
                Ok(page) => {
                    let mut channels = page.channels;
                    if !channels.iter().any(|c| c == ftll_protocol::hub::board::GENERAL) {
                        channels.insert(0, ftll_protocol::hub::board::GENERAL.to_owned());
                    }
                    Done::fresh(ToolResult::json(&json!({ "channels": channels })))
                }
                Err(error) => failed(error),
            };
        }
        Args::ReadChannel {
            channel,
            limit,
            offset,
        } => {
            let (limit, offset) = (limit.unwrap_or(20).clamp(1, MAX_LIST), offset.unwrap_or(0));
            let read = ctx
                .commander
                .read(move |core| view::posts(core.conn(), &project, channel.as_deref(), offset, limit))
                .await;
            return match read {
                Ok((posts, total)) => {
                    let shown = offset + u32::try_from(posts.len()).unwrap_or_default();
                    Done::fresh(ToolResult::json(&json!({
                        "posts": posts,
                        "total": total,
                        "next_offset": (shown < total).then_some(shown),
                    })))
                }
                Err(error) => failed(error),
            };
        }
        Args::CreateTask {
            title,
            body,
            priority,
            mut labels,
            depends_on,
            artifacts,
        } => {
            // Named swarms (H7): a named swarm's tasks are its issues, by its label.
            if let Some(label) = crate::captain::label_for(&ctx.commander, ctx.caller.id()).await
                && !labels.contains(&label)
            {
                labels.push(label);
            }
            Op::Create {
                title,
                body: body.unwrap_or_default(),
                priority,
                labels,
                depends_on: seqs(depends_on),
                artifacts,
            }
        }
        Args::UpdateTask {
            task,
            title,
            body,
            priority,
            labels,
            depends_on,
            artifacts,
            status: asked,
        } => match asked {
            Some(asked) => {
                let to = match status(&asked) {
                    Ok(s) => s,
                    Err(done) => return done,
                };
                if title.is_some()
                    || body.is_some()
                    || priority.is_some()
                    || labels.is_some()
                    || depends_on.is_some()
                    || artifacts.is_some()
                {
                    return refused("Change `status` in a call of its own.");
                }
                if !matches!(to, TaskStatus::Todo | TaskStatus::Cancelled) {
                    return refused(
                        "update_task sets status to todo or cancelled; use claim_task, complete_task or land_task for the rest.",
                    );
                }
                Op::SetStatus {
                    seq: task.0,
                    status: to,
                }
            }
            None => Op::Update {
                seq: task.0,
                title,
                body,
                priority,
                labels,
                depends_on: depends_on.map(seqs),
                artifacts,
            },
        },
        Args::ClaimTask { task, lease_minutes } => Op::Claim {
            seq: task.map(|t| t.0),
            lease_ms: minutes(lease_minutes),
        },
        Args::RenewLease { task, lease_minutes } => Op::Renew {
            seq: task.0,
            lease_ms: minutes(lease_minutes),
        },
        Args::ReleaseLease { task } => Op::Release { seq: task.0 },
        Args::CompleteTask {
            task,
            summary,
            branch,
            head,
            pr,
        } => Op::Complete {
            seq: task.0,
            summary,
            branch: branch.filter(|b| !b.trim().is_empty()),
            head: head.filter(|h| !h.trim().is_empty()),
            pr: pr.filter(|p| !p.trim().is_empty()),
        },
        Args::LandTask { task, summary } => Op::Land { seq: task.0, summary },
        Args::ReopenTask { task, summary } => Op::Reopen { seq: task.0, summary },
        Args::FailTask { task, summary } => Op::Fail { seq: task.0, summary },
        Args::Post {
            body,
            kind,
            channel,
            task,
            mentions,
        } => {
            let kind = match kind.as_deref().map(str::trim) {
                None | Some("") => PostKind::Note,
                Some(k) => match PostKind::parse(k) {
                    Some(k) => k,
                    None => {
                        return refused(format!(
                            "{k:?} is not a post kind: note, status, decision, handoff, question or review"
                        ));
                    }
                },
            };
            Op::Post {
                channel,
                kind,
                body,
                task: task.map(|t| t.0),
                mentions: mentions
                    .into_iter()
                    .map(|m| ThreadId(m.trim().to_owned()))
                    .collect(),
                answers: None,
            }
        }
    };
    let who = Who::Agent {
        thread: ctx.caller.id().clone(),
        machine: ctx.caller.machine.clone(),
        title: ctx.caller.thread.title.clone(),
    };
    let request = ctx.request.clone();
    let answer = ctx
        .commander
        .with(move |inner| apply(&mut inner.core, &request, &who, &project, op))
        .await;
    answered(answer)
}
