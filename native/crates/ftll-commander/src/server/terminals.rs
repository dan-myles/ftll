//! Terminals through the commander: an app's terminal requests go to the machine whose log holds
//! the thread, under the app's own request id, and an attach's lane is relayed.
//!
//! The satellite answers an attach with a lane on its uplink. The commander accepts that lane,
//! opens one of its own on the app's link, and answers the app with that ticket instead. Then
//! it copies chunks across, one at a time each way, so each side's credit window paces the other:
//! an app that stops reading stops the satellite's sending, and the satellite keeps the rest in
//! its history. Either lane ending or failing ends both. A device with only `read` scope sees a
//! terminal but its keystrokes stop here.

use std::sync::Arc;
use std::time::Duration;

use ftll_link::{IncomingRequest, Lane, Link, LinkError, Payload};
use ftll_protocol::lane::LaneKind;
use ftll_protocol::{ClientRequest, ErrorCode, Reply, Request, RequestId, RpcError, ThreadId};

use super::Commander;
use ftll_protocol::machine::Scope;

use crate::auth::Identity;

/// How long a terminal request waits for the satellite's answer.
const WAIT: Duration = Duration::from_secs(30);

fn internal(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

fn thread_of(request: &Request) -> Option<&ThreadId> {
    match request {
        Request::TerminalAttach { thread, .. }
        | Request::TerminalResize { thread, .. }
        | Request::TerminalClose { thread, .. }
        | Request::TerminalList { thread } => Some(thread),
        _ => None,
    }
}

/// The link to the machine `thread` lives on.
pub(super) async fn machine_link(commander: &Arc<Commander>, thread: &ThreadId) -> Result<Link, RpcError> {
    let wanted = thread.clone();
    let machine = commander.read(move |core| core.thread_machine(&wanted)).await?;
    match commander.linked(&machine) {
        Some(linked) if !linked.link.is_closed() => Ok(linked.link),
        _ => Err(RpcError::new(
            ErrorCode::Unreachable,
            format!("{machine} is offline."),
        )),
    }
}

/// Answers a terminal request from an app. Returns at once; the work runs on its own task.
pub fn handle(
    commander: &Arc<Commander>,
    identity: &Identity,
    incoming: IncomingRequest,
    link: &Link,
    id: RequestId,
    request: Request,
) {
    let commander = commander.clone();
    let typing = identity.has(Scope::Operate);
    let link = link.clone();
    tokio::spawn(async move {
        let Some(thread) = thread_of(&request).cloned() else {
            let _ = incoming.fail(internal("not a terminal request"));
            return;
        };
        let satellite = match machine_link(&commander, &thread).await {
            Ok(link) => link,
            Err(error) => {
                let _ = incoming.fail(error);
                return;
            }
        };
        let attach = matches!(request, Request::TerminalAttach { .. });
        let payload = match Payload::json(&ClientRequest::new(id, request)) {
            Ok(payload) => payload,
            Err(error) => {
                let _ = incoming.fail(internal(error));
                return;
            }
        };
        let reply = match satellite.request_raw(payload, WAIT).await {
            Ok(reply) => match reply.decode::<Reply>() {
                Ok(reply) => reply,
                Err(error) => {
                    let _ = incoming.fail(internal(error));
                    return;
                }
            },
            Err(LinkError::Remote(error)) => {
                let _ = incoming.fail(error);
                return;
            }
            Err(error) => {
                let _ = incoming.fail(RpcError::new(
                    ErrorCode::Unreachable,
                    format!("the machine's link failed: {error}"),
                ));
                return;
            }
        };
        if !attach {
            let _ = incoming.reply(&reply);
            return;
        }
        let Reply::TerminalAttached {
            terminal,
            ticket,
            from,
            reset,
        } = reply
        else {
            let _ = incoming.fail(internal("the machine answered an attach with something else"));
            return;
        };
        let upstream = match satellite.accept_lane(&ticket).await {
            Ok(lane) => lane,
            Err(error) => {
                let _ = incoming.fail(internal(error));
                return;
            }
        };
        let (ticket, pending) = match link.open_lane(LaneKind::Terminal, None) {
            Ok(opened) => opened,
            Err(error) => {
                let _ = incoming.fail(internal(error));
                return;
            }
        };
        let reply = Reply::TerminalAttached {
            terminal,
            ticket,
            from,
            reset,
        };
        if incoming.reply(&reply).is_err() {
            return;
        }
        let Ok(downstream) = pending.accepted().await else {
            return;
        };
        relay(upstream, downstream, typing).await;
    });
}

/// Copies the satellite's frames to the app and the app's input to the satellite until either
/// side ends.
async fn relay(upstream: Lane, downstream: Lane, typing: bool) {
    let (mut up_tx, mut up_rx) = upstream.split();
    let (mut down_tx, mut down_rx) = downstream.split();
    let output = async {
        loop {
            match up_rx.recv().await {
                Ok(Some(chunk)) => {
                    if down_tx.send(&chunk).await.is_err() {
                        return;
                    }
                }
                Ok(None) => {
                    let _ = down_tx.finish();
                    return;
                }
                Err(_) => return,
            }
        }
    };
    let input = async {
        loop {
            match down_rx.recv().await {
                Ok(Some(chunk)) => {
                    // Read-only devices watch; their keys go nowhere.
                    if typing && up_tx.send(&chunk).await.is_err() {
                        return;
                    }
                }
                Ok(None) => {
                    let _ = up_tx.finish();
                    // The app is done typing; output keeps flowing.
                    std::future::pending::<()>().await;
                }
                Err(_) => return,
            }
        }
    };
    tokio::select! {
        () = output => {}
        () = input => {}
    }
}
