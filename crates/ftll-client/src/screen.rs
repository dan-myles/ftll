//! Device mirrors from the app's side (F1, docs/FLEET.md §5): one driver task per watched device,
//! on the connection's thread. It asks for the device's screen on every link, passes Simlock's
//! frames to the app as they come, and sends the app's input up the same lane. Dropping the
//! [`ScreenHandle`] ends the driver, which drops the lane, which stops the host's capture.
//!
//! Frames go to the app through a bounded channel: an app that decodes slowly stops the driver
//! reading the lane, and the lane's credit holds the host back. Input typed while no link is up
//! is dropped: a tap is only meaningful against the picture it was made on.

use std::time::Duration;

use ftll_link::LinkError;
use ftll_protocol::fleet::{Input, Reply as FleetReply};
use ftll_protocol::{ErrorCode, Reply, Request, RpcError};
use tokio::sync::mpsc;

use crate::terminal::{Links, ask, next_link};

/// Chunks the app hasn't taken yet before the driver stops reading the lane.
pub const EVENTS: usize = 32;
/// How long to wait before asking again after a link failed mid-ask.
const RETRY: Duration = Duration::from_millis(500);

/// What a watched screen reports, in order.
#[derive(Debug, Clone, PartialEq)]
pub enum ScreenEvent {
    /// The host is streaming, on a new link or the first: frames follow from a META frame.
    Watching,
    /// Bytes of Simlock's frame stream, cut anywhere.
    Bytes(Vec<u8>),
    /// The link dropped or the stream ended; a new link asks again.
    Interrupted,
    /// It can't be watched (the lease is gone, or it was refused). Nothing follows.
    Failed(RpcError),
}

pub type ScreenEvents = mpsc::Receiver<ScreenEvent>;

/// Sends input to a watched screen. Dropping it stops watching.
#[derive(Debug, Clone)]
pub struct ScreenHandle {
    ops: mpsc::UnboundedSender<Input>,
}

impl ScreenHandle {
    pub fn channel() -> (Self, mpsc::UnboundedReceiver<Input>) {
        let (ops, rx) = mpsc::unbounded_channel();
        (Self { ops }, rx)
    }

    pub fn input(&self, input: Input) {
        let _ = self.ops.send(input);
    }
}

pub(crate) async fn drive(
    lease: String,
    events: mpsc::Sender<ScreenEvent>,
    mut ops: mpsc::UnboundedReceiver<Input>,
    mut links: Links,
) {
    loop {
        let link = loop {
            tokio::select! {
                link = next_link(&mut links) => match link {
                    Some(link) => break link,
                    None => return,
                },
                op = ops.recv() => if op.is_none() { return },
            }
        };
        let ticket = match ask(&link, Request::DeviceWatch { lease: lease.clone() }).await {
            Ok(Reply::Fleet(FleetReply::Watching { ticket })) => ticket,
            Ok(other) => {
                let error = RpcError::new(ErrorCode::Internal, format!("unexpected reply {other:?}"));
                let _ = events.send(ScreenEvent::Failed(error)).await;
                return;
            }
            Err(LinkError::Remote(error)) => {
                let _ = events.send(ScreenEvent::Failed(error)).await;
                return;
            }
            Err(_) => {
                tokio::time::sleep(RETRY).await;
                continue;
            }
        };
        let Ok(lane) = link.accept_lane(&ticket).await else {
            continue;
        };
        if events.send(ScreenEvent::Watching).await.is_err() {
            return;
        }
        let (mut up, mut down) = lane.split();
        loop {
            tokio::select! {
                chunk = down.recv() => match chunk {
                    Ok(Some(bytes)) => {
                        if events.send(ScreenEvent::Bytes(bytes)).await.is_err() {
                            return;
                        }
                    }
                    Ok(None) | Err(_) => {
                        if events.send(ScreenEvent::Interrupted).await.is_err() {
                            return;
                        }
                        break;
                    }
                },
                op = ops.recv() => match op {
                    // The app stopped watching: the lane drops with this task.
                    None => return,
                    Some(input) => {
                        let _ = up.send(&input.framed()).await;
                    }
                },
            }
        }
        // The stream ended on a live link (its lease ended, say): wait for a new link rather
        // than asking again at once.
        if !link.is_closed() {
            let _ = events
                .send(ScreenEvent::Failed(RpcError::new(
                    ErrorCode::NotFound,
                    "the device's screen ended",
                )))
                .await;
            return;
        }
    }
}
