//! `feedback.*` from apps: reading the issues, and a person's triage, comments and merges.

use std::sync::Arc;

use ftll_protocol::feedback::{Command, Reply};
use ftll_protocol::{ErrorCode, RequestId, RpcError};

use super::{Op, Outcome, Who, apply};
use crate::Commander;

fn internal(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

/// The issue `seq` in full, as a reply.
async fn detail(commander: &Commander, seq: u64) -> Result<ftll_protocol::Reply, RpcError> {
    let found = commander
        .read(move |core| super::issue(core.conn(), seq))
        .await
        .map_err(internal)?;
    found
        .map(|issue| ftll_protocol::Reply::Feedback(Reply::Issue(Box::new(issue))))
        .ok_or_else(|| RpcError::new(ErrorCode::NotFound, format!("there is no issue #{seq}")))
}

pub async fn command(
    commander: &Arc<Commander>,
    id: RequestId,
    command: Command,
) -> Result<ftll_protocol::Reply, RpcError> {
    command
        .validate()
        .map_err(|why| RpcError::new(ErrorCode::BadRequest, why))?;
    let op = match command {
        Command::List { query } => {
            let page = commander
                .read(move |core| super::page(core.conn(), &query))
                .await
                .map_err(internal)?;
            return Ok(ftll_protocol::Reply::Feedback(Reply::Page(Box::new(page))));
        }
        Command::Get { seq } => return detail(commander, seq).await,
        Command::Triage { seq, triage } => Op::Triage { seq, triage },
        Command::Comment {
            seq,
            body,
            workaround,
        } => Op::Comment {
            seq,
            who: Who::Person,
            body: body.trim().to_owned(),
            workaround,
        },
        Command::Merge { seq, into } => Op::Merge { seq, into },
        Command::Task { seq, project } => return make_task(commander, seq, project).await,
    };
    match apply(commander, id, op).await? {
        Outcome::Refused { message } => Err(RpcError::new(ErrorCode::Conflict, message)),
        outcome => detail(commander, outcome.seq().unwrap_or_default()).await,
    }
}

/// Cuts `text` to at most `max` bytes, on a character boundary, marking the cut.
fn cut(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max.saturating_sub('…'.len_utf8());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}…", &text[..end])
}

/// Makes issue `seq` a task on `project`'s Board and links the two: once per issue. The Board
/// change runs under a request id made from the issue, so a second press, or a resend after a
/// crash between the task and the link, lands on the same task.
async fn make_task(
    commander: &Arc<Commander>,
    seq: u64,
    project: ftll_protocol::ProjectId,
) -> Result<ftll_protocol::Reply, RpcError> {
    use ftll_protocol::hub::board::{MAX_BODY, MAX_LABELS, MAX_TITLE};
    let issue = commander
        .read(move |core| super::issue(core.conn(), seq))
        .await
        .map_err(internal)?
        .ok_or_else(|| RpcError::new(ErrorCode::NotFound, format!("there is no issue #{seq}")))?;
    if issue.summary.task.is_some() {
        return detail(commander, seq).await;
    }
    let summary = &issue.summary;
    let mut body = format!(
        "From issue #{seq}, filed by {}.\n\nWhat it was doing: {}\n\nWhat happened:\n{}",
        summary.reporter, issue.intent, issue.details
    );
    if let Some(workaround) = &issue.workaround {
        body.push_str(&format!("\n\nWorkaround: {workaround}"));
    }
    let mut labels: Vec<String> = vec!["issue".into()];
    labels.extend(summary.tags.iter().cloned());
    labels.truncate(MAX_LABELS);
    let op = crate::hub::board::Op::Create {
        title: cut(&format!("Issue #{seq}: {}", summary.title), MAX_TITLE),
        body: cut(&body, MAX_BODY),
        priority: Some(summary.priority),
        labels,
        depends_on: Vec::new(),
        artifacts: Vec::new(),
    };
    let request = RequestId(format!("feedback-task/{seq}"));
    let on = project.clone();
    let made = commander
        .with(move |inner| {
            crate::hub::board::apply(&mut inner.core, &request, &crate::hub::board::Who::User, &on, op)
        })
        .await?;
    let task = made
        .task
        .ok_or_else(|| RpcError::new(ErrorCode::Conflict, "the Board didn't make the task"))?;
    let link = Op::Link {
        seq,
        project,
        task: task.seq,
    };
    match apply(commander, RequestId(format!("feedback-link/{seq}")), link).await? {
        Outcome::Refused { message } => Err(RpcError::new(ErrorCode::Conflict, message)),
        _ => detail(commander, seq).await,
    }
}
