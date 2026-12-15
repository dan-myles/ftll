//! Device mirrors through the commander (F1, docs/FLEET.md §5.1): an app's `DeviceWatch` goes to
//! the device host holding the lease, and the host's screen lane is relayed, as a terminal's is.
//! Frames go down as they come, paced by the app's credit window; input goes up only from a
//! device with `operate` scope. Either lane ending ends both, which ends the host's capture.

use std::sync::Arc;
use std::time::Duration;

use ftll_link::{IncomingRequest, Lane, Link, LinkError, Payload};
use ftll_protocol::fleet::Reply as FleetReply;
use ftll_protocol::lane::LaneKind;
use ftll_protocol::machine::Scope;
use ftll_protocol::{ClientRequest, ErrorCode, Reply, Request, RequestId, RpcError};

use super::Commander;
use crate::auth::Identity;

/// How long the host may take to start the stream.
const WAIT: Duration = Duration::from_secs(30);

fn internal(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

/// Answers an app's `DeviceWatch`. Returns at once; the relay runs on its own task.
pub fn handle(
    commander: &Arc<Commander>,
    identity: &Identity,
    incoming: IncomingRequest,
    link: &Link,
    id: RequestId,
    lease: String,
) {
    let commander = commander.clone();
    let typing = identity.has(Scope::Operate);
    let link = link.clone();
    tokio::spawn(async move {
        let Some(held) = crate::devices::held(&commander)
            .await
            .into_iter()
            .find(|l| l.id == lease)
        else {
            let _ = incoming.fail(RpcError::new(
                ErrorCode::NotFound,
                format!("no device is leased as {lease}"),
            ));
            return;
        };
        let Some(host) = commander.linked(&held.host).filter(|l| !l.link.is_closed()) else {
            let _ = incoming.fail(RpcError::new(
                ErrorCode::Unreachable,
                format!("{} is offline.", held.host),
            ));
            return;
        };
        watch(
            &host.link,
            Request::DeviceWatch { lease },
            LaneKind::Screen,
            incoming,
            &link,
            id,
            typing,
        )
        .await;
    });
}

// Baku (B1)
/// Answers an app's `SceneWatch`: the thread's own machine renders its scene, and its stage lane
/// is relayed. Orbiting is looking, so `read` may send it.
pub fn scene(
    commander: &Arc<Commander>,
    incoming: IncomingRequest,
    link: &Link,
    id: RequestId,
    thread: ftll_protocol::ThreadId,
) {
    let commander = commander.clone();
    let link = link.clone();
    tokio::spawn(async move {
        let satellite = match super::terminals::machine_link(&commander, &thread).await {
            Ok(satellite) => satellite,
            Err(error) => {
                let _ = incoming.fail(error);
                return;
            }
        };
        watch(
            &satellite,
            Request::SceneWatch { thread },
            LaneKind::Stage,
            incoming,
            &link,
            id,
            true,
        )
        .await;
    });
}

/// Asks `host` for `request`'s lane, opens one of `kind` to the app on `link`, answers it, and
/// relays the two until either ends.
async fn watch(
    host: &Link,
    request: Request,
    kind: LaneKind,
    incoming: IncomingRequest,
    link: &Link,
    id: RequestId,
    typing: bool,
) {
    let payload = match Payload::json(&ClientRequest::new(id, request)) {
        Ok(payload) => payload,
        Err(error) => {
            let _ = incoming.fail(internal(error));
            return;
        }
    };
    let reply = match host.request_raw(payload, WAIT).await {
        Ok(reply) => reply.decode::<Reply>().map_err(internal),
        Err(LinkError::Remote(error)) => Err(error),
        Err(error) => Err(RpcError::new(
            ErrorCode::Unreachable,
            format!("the machine's link failed: {error}"),
        )),
    };
    let ticket = match reply {
        Ok(Reply::Fleet(FleetReply::Watching { ticket })) => ticket,
        Ok(_) => {
            let _ = incoming.fail(internal("the machine answered a watch with something else"));
            return;
        }
        Err(error) => {
            let _ = incoming.fail(error);
            return;
        }
    };
    let upstream = match host.accept_lane(&ticket).await {
        Ok(lane) => lane,
        Err(error) => {
            let _ = incoming.fail(internal(error));
            return;
        }
    };
    let (ticket, pending) = match link.open_lane(kind, None) {
        Ok(opened) => opened,
        Err(error) => {
            let _ = incoming.fail(internal(error));
            return;
        }
    };
    if incoming
        .reply(&Reply::Fleet(FleetReply::Watching { ticket }))
        .is_err()
    {
        return;
    }
    let Ok(downstream) = pending.accepted().await else {
        return;
    };
    relay(upstream, downstream, typing).await;
}

/// Copies the host's frames to the app and the app's input to the host until either side ends.
async fn relay(upstream: Lane, downstream: Lane, typing: bool) {
    let (mut up_tx, mut up_rx) = upstream.split();
    let (mut down_tx, mut down_rx) = downstream.split();
    let picture = async {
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
                // Watchers without `operate` see the device; their taps stop here.
                Ok(Some(chunk)) => {
                    if typing && up_tx.send(&chunk).await.is_err() {
                        return;
                    }
                }
                // The app stopped watching.
                Ok(None) | Err(_) => return,
            }
        }
    };
    tokio::select! {
        () = picture => {}
        () = input => {}
    }
}
