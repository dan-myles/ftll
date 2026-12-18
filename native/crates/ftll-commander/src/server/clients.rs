//! An app's link to the commander. Apps send the same requests they send a satellite:
//!
//! - `subscribe_shell`: the commander's log, with every satellite's shell events re-emitted into
//!   it, so one sidebar covers every machine.
//! - `subscribe_thread`: the mirror of the thread's satellite, in that satellite's seq space; the
//!   snapshot names the log. Served also while the satellite is offline.
//! - Commands go through the [`router`]: the commander answers what is about the fleet and carries
//!   the rest to the satellite that runs them, each on a task of its own so a slow one holds up
//!   nothing else on the link.

use std::collections::HashMap;
use std::sync::Arc;

use ftll_link::{Inbound, Incoming, IncomingRequest, Link, LinkError};
use ftll_protocol::{ClientRequest, Command, ErrorCode, Reply, Request, RequestId, RpcError};
use tokio::task::AbortHandle;

use super::{Commander, closed_cleanly, router, subscriptions};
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
    let ClientRequest {
        id,
        request,
        delivery,
    } = match incoming.decode() {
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
            // The Chief of Staff (C1): what only the commander itself may send.
            if let Some(refusal) = crate::chief::outside_refusal(&command) {
                let _ = incoming.fail(refusal);
                return;
            }
            // Trust: the `device.*` commands.
            if let Command::Machine(machine) = &command
                && let Some(outcome) = auth::command(commander.trust(), identity, machine).await
            {
                // Fleet UI: a device paired, approved or revoked shows at once.
                if outcome.is_ok() {
                    commander.fleet().touch();
                }
                let _ = answer(incoming, outcome);
                return;
            }
            // MCP for everything: an outside agent's tool call runs as this link's device.
            if let Command::Tool(ftll_protocol::tool::Command::Call { tool, arguments }) = command {
                let (commander, identity, name) =
                    (commander.clone(), identity.clone(), link.remote().name.clone());
                tokio::spawn(async move {
                    let outcome =
                        crate::tools::outside::call(&commander, &identity, &name, id, tool, arguments).await;
                    let _ = answer(incoming, outcome);
                });
                return;
            }
            let commander = commander.clone();
            tokio::spawn(async move {
                let _ = answer(incoming, router::command(&commander, id, command, delivery).await);
            });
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
        // Backup downloads use a separate store even when the caller knows the digest.
        Request::BackupGet { blob } => {
            commander.backups().exports.get(incoming, link.clone(), blob);
            return;
        }
        // Loadouts: skill files go to the commander's blob store before a loadout names them.
        Request::BlobGet { blob } => {
            let link = link.clone();
            commander.loadouts().blobs().get(incoming, link, blob);
            return;
        }
        Request::BlobPut { blob, size, ticket } => {
            let link = link.clone();
            commander
                .loadouts()
                .blobs()
                .put(incoming, link, blob, size, ticket);
            return;
        }
        Request::SubscribeLive { .. } => {
            let error = RpcError::new(
                ErrorCode::BadRequest,
                "a thread's live items ride its subscription here",
            );
            let _ = incoming.fail(error);
            return;
        }
        Request::SubscribeLog { .. } => {
            let error = RpcError::new(
                ErrorCode::BadRequest,
                "a construct's clients follow its shell and threads, not a machine's log",
            );
            let _ = incoming.fail(error);
            return;
        }
        // terminal: to the thread's machine, the attach's lane relayed.
        request @ (Request::TerminalAttach { .. }
        | Request::TerminalResize { .. }
        | Request::TerminalClose { .. }
        | Request::TerminalList { .. }) => {
            super::terminals::handle(commander, identity, incoming, link, id, request);
            return;
        }
        // Build hosts and device mirrors (F1): a leased device's screen, relayed from its host.
        Request::DeviceWatch { lease } => {
            super::screens::handle(commander, identity, incoming, link, id, lease);
            return;
        }
        // Baku (B1): a thread's 3D scene, relayed from its own machine.
        Request::SceneWatch { thread } => {
            super::screens::scene(commander, incoming, link, id, thread);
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
        Request::SubscribeThread { thread, after, log } => {
            subscriptions::thread(commander, incoming, link, &id, thread, after, log).await
        }
        // Fleet UI
        Request::SubscribeFleet => super::fleet::subscribe(commander, identity, incoming, link, &id).await,
        // Hub core
        Request::SubscribeHub => crate::hub::subscribe(commander, incoming, link, &id).await,
        // Files panel: relayed from the machine that has the files.
        Request::SubscribeGrep { scope, query } => {
            super::files::grep(commander, incoming, link, &id, scope, query).await
        }
        // Automations
        Request::SubscribeAutomations => crate::scheduler::subscribe(commander, incoming, link, &id).await,
        // Outbox and the decision queue
        Request::SubscribeQueue => crate::queue::subscribe(commander, incoming, link, &id).await,
        // Board
        Request::SubscribeBoard { view } => {
            crate::hub::board::view::subscribe(commander, incoming, link, &id, view).await
        }
        // The fleet map (V2)
        Request::SubscribeFlows => crate::flows::subscribe(commander, identity, incoming, link, &id).await,
        // The generative canvas (G1)
        Request::SubscribeCanvas { .. } => {
            let _ = incoming.fail(RpcError::new(
                ErrorCode::Unsupported,
                "this Construct can't draw a canvas yet; update it",
            ));
            return;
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
