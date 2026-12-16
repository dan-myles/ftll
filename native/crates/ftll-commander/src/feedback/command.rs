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
        Command::Cleanup { project, enabled } => {
            commander
                .with(move |inner| super::cleanup::configure(&mut inner.core, &id, &project, enabled))
                .await?;
            return Ok(ftll_protocol::Reply::Accepted);
        }
        Command::Task { seq, project } => {
            commander
                .with(move |inner| make_task(&mut inner.core, seq, &project, false))
                .await?;
            return detail(commander, seq).await;
        }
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

/// A manual and an automatic assignment share a Board receipt and the same locked write.
pub(super) fn make_task(
    core: &mut crate::core::Core,
    seq: u64,
    project: &ftll_protocol::ProjectId,
    automatic: bool,
) -> Result<u64, RpcError> {
    let issue = super::issue(core.conn(), seq)
        .map_err(internal)?
        .ok_or_else(|| RpcError::new(ErrorCode::NotFound, format!("there is no issue #{seq}")))?;
    if core.project(project).map_err(internal)?.is_none() {
        return Err(RpcError::new(ErrorCode::NotFound, "Unknown project."));
    }
    if &issue.summary.project != project
        || issue.summary.merged_into.is_some()
        || !issue.summary.status.is_open()
    {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "Choose an open issue in this project.",
        ));
    }
    if let Some(task) = issue.summary.task {
        return Ok(task.seq);
    }
    if !automatic
        && matches!(
            issue.summary.cleanup,
            Some(ftll_protocol::feedback::Cleanup::NeedsYou { .. })
        )
    {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "Construct is waiting for your decision on this issue.",
        ));
    }
    let op = task_op(&issue, automatic);
    crate::hub::board::issue_task(core, seq, project, op, automatic)
}

fn task_op(issue: &ftll_protocol::feedback::Issue, automatic: bool) -> crate::hub::board::Op {
    use ftll_protocol::hub::board::{MAX_BODY, MAX_LABELS, MAX_TITLE};
    let seq = issue.summary.seq;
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
    crate::hub::board::Op::Create {
        title: cut(&format!("Issue #{seq}: {}", summary.title), MAX_TITLE),
        body: cut(&body, MAX_BODY),
        priority: Some(if automatic { 3 } else { summary.priority }),
        labels,
        depends_on: Vec::new(),
        artifacts: Vec::new(),
    }
}
