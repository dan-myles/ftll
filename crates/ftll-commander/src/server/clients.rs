//! An app's link to the commander. Apps send the same requests they send a satellite:
//!
//! - `subscribe_shell`: the commander's log, with every satellite's shell events re-emitted into
//!   it, so one sidebar covers every machine.
//! - `subscribe_thread`: the mirror of the thread's satellite, in that satellite's seq space; the
//!   snapshot names the log. Served also while the satellite is offline.
//! - `machine.list` and `project.list` the commander answers itself. Commands that a machine runs
//!   are refused until routing (unit C4b) carries them to the right satellite.

use std::collections::HashMap;
use std::sync::Arc;

use ftll_link::{Inbound, Incoming, IncomingRequest, Link, LinkError};
use ftll_protocol::machine;
use ftll_protocol::{ClientRequest, Command, ErrorCode, Reply, Request, RequestId, RpcError};
use tokio::task::AbortHandle;

use super::{Commander, closed_cleanly, subscriptions};
use crate::auth::{self, Identity};

/// A link's subscription tasks, stopped however the link ends.
#[derive(Default)]
struct Subscriptions(HashMap<RequestId, AbortHandle>);

impl Drop for Subscriptions {
    fn drop(&mut self) {
        for task in self.0.values() {
            task.abort();
        }
    }
}

pub async fn serve(
    commander: Arc<Commander>,
    link: Link,
    mut incoming: Incoming,
    identity: Identity,
) -> Result<(), LinkError> {
    tracing::info!(client = %link.remote().name, peer = %link.remote().peer, "client linked");
    let mut subscriptions = Subscriptions::default();
    while let Some(inbound) = incoming.next().await {
        match inbound {
            Inbound::Request(request) => {
                subscriptions.0.retain(|_, task| !task.is_finished());
                handle(&commander, &identity, request, &link, &mut subscriptions.0).await;
            }
            Inbound::Notify(payload) => tracing::debug!(?payload, "ignored a notification from a client"),
        }
    }
    drop(subscriptions);
    match link.error() {
        Some(error) if !closed_cleanly(&error) => Err(error),
        _ => Ok(()),
    }
}

async fn handle(
    commander: &Arc<Commander>,
    identity: &Identity,
    incoming: IncomingRequest,
    link: &Link,
    subscriptions: &mut HashMap<RequestId, AbortHandle>,
) {
    let ClientRequest { id, request } = match incoming.decode() {
        Ok(request) => request,
        Err(error) => {
            let _ = incoming.fail(RpcError::new(ErrorCode::BadRequest, error.to_string()));
            return;
        }
    };
    // Trust: every request is checked against the device's scopes first.
    if let Err(error) = identity.allow(&request) {
        let _ = incoming.fail(error);
        return;
    }
    let started = match request {
        Request::Command(command) => {
            let _ = answer(incoming, command_outcome(commander, identity, command).await);
            return;
        }
        Request::Unsubscribe { subscription } => {
            let result = match subscriptions.remove(&subscription) {
                Some(task) => {
                    task.abort();
                    Ok(Reply::Accepted)
                }
                None => Err(RpcError::new(ErrorCode::NotFound, "no such subscription")),
            };
            let _ = answer(incoming, result);
            return;
        }
        Request::BlobGet { .. } | Request::BlobPut { .. } => {
            let error = RpcError::new(ErrorCode::Unsupported, "this commander keeps no blobs yet");
            let _ = incoming.fail(error);
            return;
        }
        Request::SubscribeLog { .. } => {
            let error = RpcError::new(
                ErrorCode::BadRequest,
                "a commander's clients follow its shell and threads, not a machine's log",
            );
            let _ = incoming.fail(error);
            return;
        }
        _ if subscriptions.contains_key(&id) => {
            let error = RpcError::new(
                ErrorCode::Conflict,
                "that request id already names a subscription",
            );
            let _ = incoming.fail(error);
            return;
        }
        Request::SubscribeShell { after } => {
            subscriptions::shell(commander, incoming, link, &id, after).await
        }
        Request::SubscribeThread { thread, after } => {
            subscriptions::thread(commander, incoming, link, &id, thread, after).await
        }
    };
    if let Some(task) = started {
        subscriptions.insert(id, task);
    }
}

fn answer(incoming: IncomingRequest, result: Result<Reply, RpcError>) -> Result<(), LinkError> {
    match result {
        Ok(reply) => incoming.reply(&reply),
        Err(error) => incoming.fail(error),
    }
}

fn internal(error: crate::Error) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

/// What the commander answers itself. Reads only, so a repeat is as safe as the first.
async fn command_outcome(
    commander: &Commander,
    identity: &Identity,
    command: Command,
) -> Result<Reply, RpcError> {
    // Trust
    if let Command::Machine(machine) = &command
        && let Some(outcome) = auth::command(commander.trust(), identity, machine).await
    {
        return outcome;
    }
    match command {
        Command::Machine(machine::Command::List) => Ok(Reply::Machines {
            machines: commander.read(|core| core.machines()).await,
        }),
        Command::ProjectList => Ok(Reply::Projects {
            projects: commander.read(|core| core.projects()).await.map_err(internal)?,
        }),
        command if command.is_machine_command() => Err(RpcError::new(
            ErrorCode::Unsupported,
            "the commander does not route commands to machines yet (unit C4b); send it to the satellite",
        )),
        _ => Err(RpcError::new(
            ErrorCode::Unsupported,
            "this commander does not do that yet",
        )),
    }
}
