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
    };
    match apply(commander, id, op).await? {
        Outcome::Refused { message } => Err(RpcError::new(ErrorCode::Conflict, message)),
        outcome => detail(commander, outcome.seq().unwrap_or_default()).await,
    }
}
