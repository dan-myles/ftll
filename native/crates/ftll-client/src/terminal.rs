//! Terminals from the app's side: one driver task per attached terminal, on the connection's
//! thread, that lives across reconnects.
//!
//! On every link the driver attaches with the offset it has read up to, so a reconnect brings
//! only what it missed (or a reset and the whole history). Output frames go to the app through a
//! bounded channel: an app that reads slowly makes the driver stop reading the lane, the lane's
//! credit runs out and the satellite keeps the rest in its history. Nothing about a terminal
//! waits on, or holds up, the connection's other traffic. Input bytes go on the lane as typed;
//! typed while no link is up, up to [`OFFLINE_INPUT`] bytes wait for the next one.

use std::collections::VecDeque;
use std::time::Duration;

use ftll_link::{Lane, Link, LinkError, Payload};
use ftll_protocol::terminal::{Decoder, Frame, Open, Size, TerminalId, TerminalInfo};
use ftll_protocol::{ClientRequest, ErrorCode, Reply, Request, RpcError, ThreadId};
use tokio::sync::{mpsc, oneshot, watch};

use crate::connection::new_request_id;

/// Events the app hasn't taken yet before the driver stops reading the lane.
pub const EVENTS: usize = 64;
/// Input kept while no link is up.
pub const OFFLINE_INPUT: usize = 64 * 1024;
/// How long a terminal request waits for its reply.
const WAIT: Duration = Duration::from_secs(30);
/// How long to wait before attaching again after an attach timed out.
const RETRY: Duration = Duration::from_millis(500);

/// What to attach to, and what to start when there is nothing there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalSpec {
    pub thread: ThreadId,
    pub id: TerminalId,
    pub size: Size,
    /// Start the terminal if it isn't running. `None` attaches only to one that is.
    pub open: Option<Open>,
}

/// What an attached terminal reports, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalEvent {
    /// Attached, on a new link or the first: the terminal as the machine reports it.
    Attached(TerminalInfo),
    /// Clear the screen, feed `preamble`, then the output that follows.
    Reset {
        preamble: Vec<u8>,
    },
    Output(Vec<u8>),
    /// Another app resized it.
    Resized(Size),
    /// The shell ended. Nothing follows.
    Exited {
        code: Option<i32>,
    },
    /// It was closed, by an app or with its thread. Nothing follows.
    Closed,
    /// It can't be attached (it's gone, or the request was refused). Nothing follows.
    Failed(RpcError),
    /// The link dropped; the driver attaches again on the next one.
    Detached,
}

/// What the app asks of an attached terminal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalOp {
    Write(Vec<u8>),
    Resize(Size),
    /// Stop it on the machine, not just here.
    Close,
}

/// The app's end of one attached terminal. Dropping it detaches; the terminal keeps running.
#[derive(Debug, Clone)]
pub struct TerminalHandle {
    ops: mpsc::UnboundedSender<TerminalOp>,
}

impl TerminalHandle {
    /// A handle whose ops land on the returned receiver: for tests, and for drivers.
    pub fn channel() -> (Self, mpsc::UnboundedReceiver<TerminalOp>) {
        let (ops, rx) = mpsc::unbounded_channel();
        (Self { ops }, rx)
    }

    pub fn write(&self, bytes: impl Into<Vec<u8>>) {
        let bytes = bytes.into();
        if !bytes.is_empty() {
            let _ = self.ops.send(TerminalOp::Write(bytes));
        }
    }

    pub fn resize(&self, size: Size) {
        let _ = self.ops.send(TerminalOp::Resize(size));
    }

    pub fn close(&self) {
        let _ = self.ops.send(TerminalOp::Close);
    }
}

pub type TerminalEvents = mpsc::Receiver<TerminalEvent>;
/// The answer to a terminal list.
pub type TerminalList = oneshot::Receiver<Result<Vec<TerminalInfo>, RpcError>>;
pub use tokio::sync::oneshot::error::TryRecvError;

/// The link a driver should use now: `None` while there is none.
pub(crate) type Links = watch::Receiver<Option<Link>>;

fn payload(request: Request) -> Payload {
    Payload::json(&ClientRequest::new(new_request_id(), request)).expect("requests encode")
}

pub(crate) async fn ask(link: &Link, request: Request) -> Result<Reply, LinkError> {
    link.request_raw(payload(request), WAIT).await?.decode()
}

/// The next usable link, waiting for one; `None` once the connection is gone.
pub(crate) async fn next_link(links: &mut Links) -> Option<Link> {
    loop {
        if let Some(link) = links.borrow_and_update().clone().filter(|link| !link.is_closed()) {
            return Some(link);
        }
        links.changed().await.ok()?;
    }
}

/// Lists a thread's terminals on the next link.
pub(crate) async fn list(
    mut links: Links,
    thread: ThreadId,
    done: oneshot::Sender<Result<Vec<TerminalInfo>, RpcError>>,
) {
    loop {
        let Some(link) = next_link(&mut links).await else {
            let _ = done.send(Err(RpcError::new(ErrorCode::Internal, "the connection closed")));
            return;
        };
        match ask(
            &link,
            Request::TerminalList {
                thread: thread.clone(),
            },
        )
        .await
        {
            Ok(Reply::Terminals { terminals }) => {
                let _ = done.send(Ok(terminals));
                return;
            }
            Ok(other) => {
                let _ = done.send(Err(RpcError::new(
                    ErrorCode::Internal,
                    format!("unexpected reply {other:?}"),
                )));
                return;
            }
            Err(LinkError::Remote(error)) => {
                let _ = done.send(Err(error));
                return;
            }
            Err(_) => tokio::time::sleep(RETRY).await,
        }
    }
}

/// How one attach on one link ended.
enum Ended {
    /// The terminal is done here: exited, closed, failed, or the app let go.
    Done,
    /// The link went: attach again on the next.
    Link,
}

/// Drives one terminal for the app until it ends or the app drops its handle.
pub(crate) async fn drive(
    mut spec: TerminalSpec,
    events: mpsc::Sender<TerminalEvent>,
    mut ops: mpsc::UnboundedReceiver<TerminalOp>,
    mut links: Links,
) {
    let mut offset: Option<u64> = None;
    let mut queued: VecDeque<Vec<u8>> = VecDeque::new();
    let mut queued_bytes = 0;
    let mut closing = false;
    loop {
        // Wait for a link, taking ops meanwhile.
        let link = loop {
            tokio::select! {
                link = next_link(&mut links) => match link {
                    Some(link) => break link,
                    None => return,
                },
                op = ops.recv() => match op {
                    None => return,
                    Some(TerminalOp::Write(bytes)) => {
                        if queued_bytes + bytes.len() <= OFFLINE_INPUT {
                            queued_bytes += bytes.len();
                            queued.push_back(bytes);
                        }
                    }
                    Some(TerminalOp::Resize(size)) => spec.size = size,
                    Some(TerminalOp::Close) => closing = true,
                },
            }
        };
        if closing {
            let _ = ask(
                &link,
                Request::TerminalClose {
                    thread: spec.thread.clone(),
                    terminal: spec.id.clone(),
                },
            )
            .await;
            let _ = events.send(TerminalEvent::Closed).await;
            return;
        }
        let attach = Request::TerminalAttach {
            thread: spec.thread.clone(),
            terminal: spec.id.clone(),
            size: spec.size,
            open: spec.open.clone(),
            after: offset,
        };
        let (info, ticket, from) = match ask(&link, attach).await {
            Ok(Reply::TerminalAttached {
                terminal,
                ticket,
                from,
                ..
            }) => (terminal, ticket, from),
            Ok(other) => {
                let error = RpcError::new(ErrorCode::Internal, format!("unexpected reply {other:?}"));
                let _ = events.send(TerminalEvent::Failed(error)).await;
                return;
            }
            Err(LinkError::Remote(error)) => {
                let _ = events.send(TerminalEvent::Failed(error)).await;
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
        offset = Some(from);
        if events.send(TerminalEvent::Attached(info)).await.is_err() {
            return;
        }
        // Once attached it exists: a later reconnect must not start a new one under this id.
        spec.open = None;
        let ended = serve(
            &link,
            lane,
            &mut spec,
            &events,
            &mut ops,
            &mut offset,
            (&mut queued, &mut queued_bytes),
            &mut closing,
        )
        .await;
        match ended {
            Ended::Done => return,
            Ended::Link => {
                if events.send(TerminalEvent::Detached).await.is_err() {
                    return;
                }
            }
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "the session's state across reconnects, owned by the loop that calls it"
)]
async fn serve(
    link: &Link,
    lane: Lane,
    spec: &mut TerminalSpec,
    events: &mpsc::Sender<TerminalEvent>,
    ops: &mut mpsc::UnboundedReceiver<TerminalOp>,
    offset: &mut Option<u64>,
    (queued, queued_bytes): (&mut VecDeque<Vec<u8>>, &mut usize),
    closing: &mut bool,
) -> Ended {
    let (mut tx, mut rx) = lane.split();
    while let Some(bytes) = queued.pop_front() {
        *queued_bytes -= bytes.len();
        if tx.send(&bytes).await.is_err() {
            return Ended::Link;
        }
    }
    let mut decoder = Decoder::default();
    loop {
        tokio::select! {
            chunk = rx.recv() => {
                let chunk = match chunk {
                    Ok(Some(chunk)) => chunk,
                    // The satellite ends its side only after an exit or a close, sent first.
                    Ok(None) => return Ended::Done,
                    Err(_) if link.is_closed() => return Ended::Link,
                    // The lane alone was reset: attach again on the same link.
                    Err(_) => return Ended::Link,
                };
                decoder.push(&chunk);
                loop {
                    let frame = match decoder.next_frame() {
                        Ok(Some(frame)) => frame,
                        Ok(None) => break,
                        Err(error) => {
                            tracing::warn!(%error, "an unreadable terminal frame");
                            return Ended::Link;
                        }
                    };
                    let (event, last) = match frame {
                        Frame::Output(bytes) => {
                            *offset = offset.map(|at| at + bytes.len() as u64);
                            (TerminalEvent::Output(bytes), false)
                        }
                        Frame::Reset { from, preamble } => {
                            *offset = Some(from);
                            (TerminalEvent::Reset { preamble }, false)
                        }
                        Frame::Resized(size) => {
                            spec.size = size;
                            (TerminalEvent::Resized(size), false)
                        }
                        Frame::Exited { code } => (TerminalEvent::Exited { code }, true),
                        Frame::Closed => (TerminalEvent::Closed, true),
                    };
                    if events.send(event).await.is_err() {
                        return Ended::Done;
                    }
                    if last {
                        return Ended::Done;
                    }
                }
            }
            op = ops.recv() => match op {
                None => return Ended::Done,
                Some(TerminalOp::Write(bytes)) => {
                    if tx.send(&bytes).await.is_err() {
                        return Ended::Link;
                    }
                }
                Some(TerminalOp::Resize(size)) => {
                    spec.size = size;
                    let request = Request::TerminalResize {
                        thread: spec.thread.clone(),
                        terminal: spec.id.clone(),
                        size,
                    };
                    // Answered or not, the next attach carries the size again.
                    if let Ok(reply) = link.start_request(payload(request), WAIT) {
                        tokio::spawn(reply.reply());
                    }
                }
                Some(TerminalOp::Close) => {
                    *closing = true;
                    let request = Request::TerminalClose {
                        thread: spec.thread.clone(),
                        terminal: spec.id.clone(),
                    };
                    return match ask(link, request).await {
                        // The lane carries the close to every attach, this one included, but
                        // this app is done with it either way.
                        Ok(_) | Err(LinkError::Remote(_)) => {
                            let _ = events.send(TerminalEvent::Closed).await;
                            Ended::Done
                        }
                        Err(_) => Ended::Link,
                    };
                }
            },
        }
    }
}
