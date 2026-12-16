//! `ask_user`: an agent's question for the user, answered from any client.
//!
//! The question goes in the commander's log (`tool.asked`) with its thread, machine and project,
//! and is kept in the `questions` table, its projection. A client lists the waiting ones with
//! `tool.questions` and answers with `tool.answer` (`tool.answered`), which wakes the call waiting
//! for it. A question's id comes from the call's request id, so a resent call asks once.
//!
//! TODO(approvals follow-up): `UserInputRequest` items, the question card and `question.respond`
//! are on main (approvals #3), but a question here lives in the commander's log and a card is an
//! item in its thread's satellite log. Show it as the thread's question card (one option list,
//! free text allowed), answered with `tool.answer`, and set the thread to `needs_input` while it
//! waits: either the commander projects it into the thread's stream, or the app merges waiting
//! questions into the thread view. The decision queue (`crate::queue`) lists the waiting ones
//! and answers them here.

use std::time::{Duration, Instant};

use ftll_mcp::tools::ask::{Args, Ask, NAME, USAGE, WAIT_SECS};
use ftll_mcp::tools::parse;
use ftll_protocol::tool::{self, MAX_QUESTION, Question, QuestionId, ToolResult};
use ftll_protocol::{ErrorCode, Event, Reply, RpcError, RunId};
use rusqlite::{OptionalExtension, params};

use super::{BoxFuture, Ctx, Done, Handler};
use crate::Commander;
use crate::core::Core;

pub(crate) mod private;

pub struct AskTool;

impl Handler for AskTool {
    fn name(&self) -> &'static str {
        NAME
    }

    fn run<'a>(&'a self, ctx: &'a Ctx, arguments: serde_json::Value) -> BoxFuture<'a, Done> {
        Box::pin(async move {
            let ask = match parse::<Args>(&arguments, USAGE).and_then(Args::ask) {
                Ok(ask) => ask,
                Err(result) => return result.into(),
            };
            let (id, asked_now) = match ask {
                Ask::New { question, options } => {
                    let mut card = match arguments.get("decision_card") {
                        Some(value) => match parse::<ftll_protocol::queue::Decision>(
                            value,
                            ftll_mcp::tools::decision::USAGE,
                        ) {
                            Ok(card) => card,
                            Err(error) => return error.into(),
                        },
                        None => return ToolResult::error(ftll_mcp::tools::decision::USAGE).into(),
                    };
                    if let Err(error) = ftll_mcp::tools::decision::check(&mut card, Some(&question), &options)
                    {
                        return error.into();
                    }
                    let question = Question {
                        id: QuestionId(format!("q:{}", ctx.request)),
                        thread: ctx.caller.id().clone(),
                        machine: ctx.caller.machine.clone(),
                        project: ctx.caller.project().clone(),
                        text: question,
                        options,
                        asked_at: ftll_store::now(),
                        answer: None,
                        answered_at: None,
                        decision_card: Some(Box::new(card)),
                        push_hooks: None,
                        secret_name: None,
                    };
                    let id = question.id.clone();
                    let run = ctx.caller.run.clone();
                    match ctx
                        .commander
                        .with(move |inner| asked(&mut inner.core, question, run))
                        .await
                    {
                        Ok(()) => (id, true),
                        Err(error) => return internal(error),
                    }
                }
                Ask::Wait(id) => (id, false),
            };
            wait(ctx, id, asked_now, Duration::from_secs(WAIT_SECS)).await
        })
    }
}

fn internal(error: impl std::fmt::Display) -> Done {
    Done::fresh(ToolResult::error(format!("FTLL's construct failed: {error}")))
}

/// Waits up to `limit` for question `id`'s answer. The answer is kept for the call that asked,
/// so a resend gets it; a call that only waits keeps nothing.
async fn wait(ctx: &Ctx, id: QuestionId, asked_now: bool, limit: Duration) -> Done {
    // A later turn can explicitly resume a wait. A normal follow-up must never inherit it.
    if !asked_now && let Some(run) = ctx.caller.run.clone() {
        let (read, caller) = (id.clone(), ctx.caller.id().clone());
        let bound = ctx
            .commander
            .with(move |inner| -> crate::Result<()> {
                let core = &inner.core;
                let changed = core.conn().execute(
                    "UPDATE questions SET run = ?1
                  WHERE id = ?2 AND thread = ?3 AND answered = 0 AND run IS NOT ?1",
                    params![run.as_str(), read.as_str(), caller.as_str()],
                )?;
                if changed > 0 {
                    core.hub_signal().bump();
                }
                Ok(())
            })
            .await;
        if let Err(error) = bound {
            return internal(error);
        }
    }
    let deadline = Instant::now() + limit;
    let mut answers = ctx.commander.tools().answers.subscribe();
    loop {
        let (read, caller) = (id.clone(), ctx.caller.id().clone());
        let found = ctx.commander.read(move |core| question(core, &read)).await;
        let question = match found {
            Ok(Some(question)) if question.thread == caller => question,
            Ok(_) => {
                return ToolResult::error(format!("There is no question {id} from this thread. {USAGE}"))
                    .into();
            }
            Err(error) => return internal(error),
        };
        if let Some(answer) = question.answer {
            let result = ToolResult::ok(format!("The user answered: {answer}"));
            return if asked_now {
                Done::kept(result)
            } else {
                Done::fresh(result)
            };
        }
        let changed = tokio::time::timeout_at(deadline.into(), answers.changed()).await;
        if !matches!(changed, Ok(Ok(()))) {
            return ToolResult::ok(format!(
                "The user hasn't answered yet; the question waits for them in FTLL. To keep waiting, call \
                 this tool with `wait_for` set to \"{id}\"."
            ))
            .into();
        }
    }
}

// Push hooks (N3)
/// Use the durable Inbox and its answer signal. The model never supplies the decision.
/// A replay after a restart reads the same answer and the satellite's same action receipt.
pub(super) async fn approve_push(
    act: &super::agent::Act,
    caller: &super::Caller,
    hooks: &ftll_protocol::git::PushHooks,
) -> Result<ftll_protocol::git::HookChoice, ToolResult> {
    use ftll_protocol::git::HookChoice;
    let choices = [HookChoice::Once, HookChoice::Skip, HookChoice::Always];
    let id = QuestionId(format!("push:{}:{}", act.request, hooks.digest));
    let ask = Question {
        id: id.clone(),
        thread: caller.id().clone(),
        machine: caller.machine.clone(),
        project: caller.project().clone(),
        text: format!(
            "Run Git hooks for the push to {}?\n{}",
            hooks.destination,
            hooks.names.join("\n")
        ),
        options: std::iter::once("Decline".into())
            .chain(choices.map(|choice| choice.label().to_owned()))
            .collect(),
        asked_at: ftll_store::now(),
        answer: None,
        answered_at: None,
        decision_card: None,
        push_hooks: Some(Box::new(hooks.clone())),
        secret_name: None,
    };
    let failed = |e: crate::Error| ToolResult::error(e.to_string());
    let mut answers = act.commander.tools().answers.subscribe();
    let run = caller.run.clone();
    act.commander
        .with(move |inner| asked(&mut inner.core, ask, run))
        .await
        .map_err(failed)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(WAIT_SECS);
    loop {
        let key = id.clone();
        let request = act
            .commander
            .read(move |core| question(core, &key))
            .await
            .map_err(failed)?
            .ok_or_else(|| ToolResult::error("The push request is missing."))?;
        if let Some(answer) = request.answer {
            return choices
                .into_iter()
                .find(|choice| choice.label() == answer)
                .ok_or_else(|| ToolResult::error("The user declined the push."));
        }
        if !matches!(
            tokio::time::timeout_at(deadline, answers.changed()).await,
            Ok(Ok(()))
        ) {
            let _ = act
                .commander
                .with(move |inner| answer(&mut inner.core, &id, "Expired".into()))
                .await;
            return Err(ToolResult::error("Push approval expired. Nothing was pushed."));
        }
    }
}

/// Records `question` unless it is already recorded.
#[doc(hidden)]
pub fn asked(core: &mut Core, question: Question, run: Option<RunId>) -> crate::Result<()> {
    let known: bool = core
        .conn()
        .query_row(
            "SELECT 1 FROM questions WHERE id = ?1",
            [question.id.as_str()],
            |_| Ok(()),
        )
        .optional()?
        .is_some();
    if known {
        return Ok(());
    }
    let json = serde_json::to_string(&question)?;
    let (id, thread) = (question.id.clone(), question.thread.clone());
    core.write(
        vec![Event::Tool(tool::Event::Asked {
            question: question.clone(),
        })],
        |tx| {
            tx.execute(
                "INSERT INTO questions (id, thread, answered, json, run) VALUES (?1, ?2, 0, ?3, ?4)",
                params![
                    id.as_str(),
                    thread.as_str(),
                    json,
                    run.as_ref().map(RunId::as_str)
                ],
            )?;
            crate::captain::inbox::question(tx, &question)?;
            Ok(())
        },
    )?;
    core.queue_signal().bump();
    core.hub_signal().bump();
    tracing::info!(question = %id, %thread, "an agent asked the user a question");
    Ok(())
}

// Builds (F2)
/// Question `id`'s answer, once it has one.
pub(crate) fn answer_of(core: &Core, id: &QuestionId) -> crate::Result<Option<String>> {
    Ok(question(core, id)?.and_then(|q| q.answer))
}

// Outbox and the decision queue
/// Question `id`'s words, if there is one.
pub(crate) fn text_of(core: &Core, id: &QuestionId) -> crate::Result<Option<String>> {
    Ok(question(core, id)?.map(|q| q.text))
}

fn question(core: &Core, id: &QuestionId) -> crate::Result<Option<Question>> {
    let json: Option<String> = core
        .conn()
        .query_row("SELECT json FROM questions WHERE id = ?1", [id.as_str()], |row| {
            row.get(0)
        })
        .optional()?;
    Ok(json.map(|json| serde_json::from_str(&json)).transpose()?)
}

/// The questions waiting for an answer, oldest first.
pub fn waiting(core: &Core) -> crate::Result<Vec<Question>> {
    let mut statement = core
        .conn()
        .prepare("SELECT json FROM questions WHERE answered = 0 ORDER BY rowid")?;
    let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
    let mut questions = Vec::new();
    for json in rows {
        questions.push(serde_json::from_str(&json?)?);
    }
    Ok(questions)
}

/// Answers question `id` with `answer`. The same answer again is accepted; another is refused.
pub(crate) fn answer(core: &mut Core, id: &QuestionId, answer: String) -> Result<bool, RpcError> {
    let internal = |e: crate::Error| RpcError::new(ErrorCode::Internal, e.to_string());
    let Some(mut question) = question(core, id).map_err(internal)? else {
        return Err(RpcError::new(ErrorCode::NotFound, format!("no question {id}")));
    };
    if question.secret_name.is_some() && answer != "The user dismissed the question without an answer." {
        return Err(RpcError::new(
            ErrorCode::BadRequest,
            "Use the private field in the Inbox.",
        ));
    }
    match &question.answer {
        Some(given) if *given == answer => return Ok(false),
        Some(_) => {
            return Err(RpcError::new(
                ErrorCode::Conflict,
                format!("question {id} was already answered"),
            ));
        }
        None => {}
    }
    let now = ftll_store::now();
    question.answer = Some(answer.clone());
    question.answered_at = Some(now);
    let json = serde_json::to_string(&question).map_err(|e| internal(e.into()))?;
    let event = Event::Tool(tool::Event::Answered {
        question: id.clone(),
        answer,
    });
    core.write(vec![event], |tx| {
        tx.execute(
            "UPDATE questions SET answered = 1, json = ?2 WHERE id = ?1",
            params![id.as_str(), json],
        )?;
        Ok(())
    })
    .map_err(internal)?;
    core.queue_signal().bump();
    core.hub_signal().bump();
    Ok(true)
}

/// A client's `tool.*` command.
pub async fn command(
    commander: &std::sync::Arc<Commander>,
    request: ftll_protocol::RequestId,
    command: tool::Command,
) -> Result<Reply, RpcError> {
    match command {
        tool::Command::SecretAnswer {
            question,
            value,
            one_password,
        } => private::save(commander, request, question, value, one_password).await,
        tool::Command::Questions => commander
            .read(waiting)
            .await
            .map(|questions| Reply::Questions { questions })
            .map_err(|e| RpcError::new(ErrorCode::Internal, e.to_string())),
        tool::Command::Answer {
            question,
            answer: text,
        } => {
            let text = text.trim().to_owned();
            if text.is_empty() || text.len() > MAX_QUESTION {
                return Err(RpcError::new(
                    ErrorCode::BadRequest,
                    format!("an answer is 1 to {MAX_QUESTION} bytes"),
                ));
            }
            let id = question.clone();
            let answered = commander
                .with(move |inner| answer(&mut inner.core, &id, text))
                .await?;
            if answered {
                tracing::info!(%question, "the user answered an agent's question");
                commander.tools().answers.send_modify(|n| *n = n.wrapping_add(1));
            }
            Ok(Reply::Accepted)
        }
        // MCP for everything: answered on the client's link, where its device is known.
        tool::Command::Call { .. } => Err(RpcError::new(
            ErrorCode::BadRequest,
            "tool.call is answered on a client's own link",
        )),
    }
}
