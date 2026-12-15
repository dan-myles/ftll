//! 3D scenes from the app's side (B1, docs/FLEET.md §9.4): one driver task per watched thread,
//! as F1's device mirrors are ([`crate::screen`]). It asks for the thread's scene on every link,
//! passes takes and frames to the app as they come, and sends the viewer's size and orbit up the
//! same lane. Dropping the [`StageHandle`] ends the driver, which drops the lane, which stops the
//! machine rendering.

use std::time::Duration;

use ftll_link::LinkError;
use ftll_protocol::fleet::Reply as FleetReply;
use ftll_protocol::scene::{Down, FrameHead, Stage, Up};
use ftll_protocol::{ErrorCode, Reply, Request, RpcError, ThreadId};
use tokio::sync::mpsc;

use crate::terminal::{Links, ask, next_link};

/// Messages the app hasn't taken yet before the driver stops reading the lane.
pub const EVENTS: usize = 8;
/// How long to wait before asking again after a link failed mid-ask.
const RETRY: Duration = Duration::from_millis(500);

/// What a watched scene reports, in order.
#[derive(Debug, Clone, PartialEq)]
pub enum StageEvent {
    /// The machine is sending the scene, on a new link or the first.
    Watching,
    /// The takes so far and what runs now.
    Stage(Stage),
    /// A frame: its head and its PNG.
    Frame(FrameHead, Vec<u8>),
    /// The link dropped; a new link asks again.
    Interrupted,
    /// It can't be watched (no scene, or refused). Nothing follows.
    Failed(RpcError),
}

pub type StageEvents = mpsc::Receiver<StageEvent>;

/// Sends the viewer's size and orbit to a watched scene. Dropping it stops watching.
#[derive(Debug, Clone)]
pub struct StageHandle {
    ops: mpsc::UnboundedSender<Up>,
}

impl StageHandle {
    pub fn channel() -> (Self, mpsc::UnboundedReceiver<Up>) {
        let (ops, rx) = mpsc::unbounded_channel();
        (Self { ops }, rx)
    }

    pub fn send(&self, up: Up) {
        let _ = self.ops.send(up);
    }
}

pub(crate) async fn drive(
    thread: ThreadId,
    events: mpsc::Sender<StageEvent>,
    mut ops: mpsc::UnboundedReceiver<Up>,
    mut links: Links,
) {
    // The viewer's last size, sent again on each new lane so a new link renders at it.
    let mut view: Option<Up> = None;
    loop {
        let link = loop {
            tokio::select! {
                link = next_link(&mut links) => match link {
                    Some(link) => break link,
                    None => return,
                },
                op = ops.recv() => match op {
                    None => return,
                    Some(up @ Up::View { .. }) => view = Some(up),
                    Some(_) => {}
                },
            }
        };
        let ticket = match ask(
            &link,
            Request::SceneWatch {
                thread: thread.clone(),
            },
        )
        .await
        {
            Ok(Reply::Fleet(FleetReply::Watching { ticket })) => ticket,
            Ok(other) => {
                let error = RpcError::new(ErrorCode::Internal, format!("unexpected reply {other:?}"));
                let _ = events.send(StageEvent::Failed(error)).await;
                return;
            }
            Err(LinkError::Remote(error)) => {
                let _ = events.send(StageEvent::Failed(error)).await;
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
        if events.send(StageEvent::Watching).await.is_err() {
            return;
        }
        let (mut up, mut down) = lane.split();
        if let Some(view) = &view {
            let _ = up.send(&view.framed()).await;
        }
        let mut buffer = Vec::new();
        let ended = loop {
            tokio::select! {
                chunk = down.recv() => match chunk {
                    Ok(Some(bytes)) => {
                        buffer.extend(bytes);
                        loop {
                            match Down::take(&mut buffer) {
                                Ok(Some(Down::Stage(stage))) => {
                                    if events.send(StageEvent::Stage(stage)).await.is_err() {
                                        return;
                                    }
                                }
                                Ok(Some(Down::Frame(head, png))) => {
                                    if events.send(StageEvent::Frame(head, png)).await.is_err() {
                                        return;
                                    }
                                }
                                Ok(None) => break,
                                Err(why) => {
                                    let error = RpcError::new(ErrorCode::Internal, why);
                                    let _ = events.send(StageEvent::Failed(error)).await;
                                    return;
                                }
                            }
                        }
                    }
                    Ok(None) | Err(_) => break true,
                },
                op = ops.recv() => match op {
                    // The app stopped watching: the lane drops with this task.
                    None => return,
                    Some(message) => {
                        if matches!(message, Up::View { .. }) {
                            view = Some(message.clone());
                        }
                        let _ = up.send(&message.framed()).await;
                    }
                },
            }
        };
        if ended && events.send(StageEvent::Interrupted).await.is_err() {
            return;
        }
        // The scene ended on a live link (the agent closed it): wait for a new link rather than
        // asking again at once.
        if !link.is_closed() {
            let _ = events
                .send(StageEvent::Failed(RpcError::new(
                    ErrorCode::NotFound,
                    "the scene was closed",
                )))
                .await;
            return;
        }
    }
}
