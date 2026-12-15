//! A leased device's screen on a lane (F1, docs/FLEET.md §5.1). Simlock's framed stream
//! (`GET /v1/leases/{id}/stream`) is copied down a [`LaneKind::Screen`] lane unchanged; input
//! messages come up it, each a 4-byte big-endian length and an [`Input`]'s JSON, and go to
//! Simlock's input socket (`/v1/leases/{id}/input`), opened on the first one.
//!
//! Nothing is captured while nobody looks: the HTTP request to Simlock lives exactly as long as
//! the lane, and Simlock stops capturing when its last viewer goes.

use std::sync::Arc;

use ftll_link::{Lane, Link};
use ftll_protocol::fleet::{Input, MAX_INPUT};
use ftll_protocol::lane::{LaneKind, LaneTicket};
use ftll_protocol::{ErrorCode, RpcError};
use futures_util::SinkExt;

use super::Simlock;

/// Opens `lease`'s stream on Simlock and a lane on `link` for it, and copies one into the other
/// until either side ends. Answers the lane's ticket once Simlock started the stream.
pub async fn watch(simlock: Arc<Simlock>, link: &Link, lease: &str) -> Result<LaneTicket, RpcError> {
    let stream = simlock.stream(lease).await?;
    let (ticket, pending) = link
        .open_lane(LaneKind::Screen, None)
        .map_err(|error| RpcError::new(ErrorCode::Internal, error.to_string()))?;
    let lease = lease.to_owned();
    tokio::spawn(async move {
        let Ok(lane) = pending.accepted().await else {
            tracing::debug!(%lease, "nobody took the screen lane");
            return;
        };
        pump(simlock, &lease, stream, lane).await;
        tracing::debug!(%lease, "a screen stopped being watched");
    });
    Ok(ticket)
}

async fn pump(simlock: Arc<Simlock>, lease: &str, mut stream: reqwest::Response, lane: Lane) {
    let (mut down, mut up) = lane.split();
    let picture = async {
        loop {
            match stream.chunk().await {
                Ok(Some(chunk)) => {
                    if down.send(&chunk).await.is_err() {
                        return;
                    }
                }
                Ok(None) | Err(_) => {
                    let _ = down.finish();
                    return;
                }
            }
        }
    };
    let input = async {
        let mut socket = None;
        let mut buffer: Vec<u8> = Vec::new();
        loop {
            match up.recv().await {
                Ok(Some(chunk)) => buffer.extend(chunk),
                // The viewer sends no more input; the picture goes on until the lane closes.
                Ok(None) => std::future::pending::<()>().await,
                // The viewer went: stop, which drops the request to Simlock and its capture.
                Err(_) => return,
            }
            while buffer.len() >= 4 {
                let len = u32::from_be_bytes([buffer[0], buffer[1], buffer[2], buffer[3]]) as usize;
                if len > MAX_INPUT {
                    tracing::warn!(lease, len, "an input message past the limit; closing the screen");
                    return;
                }
                if buffer.len() < 4 + len {
                    break;
                }
                let message: Vec<u8> = buffer.drain(..4 + len).skip(4).collect();
                let Ok(input) = serde_json::from_slice::<Input>(&message) else {
                    continue;
                };
                if socket.is_none() {
                    match simlock.input(lease).await {
                        Ok(opened) => socket = Some(opened),
                        Err(error) => {
                            tracing::warn!(lease, %error, "the device takes no input");
                            std::future::pending::<()>().await;
                        }
                    }
                }
                let Some(open) = socket.as_mut() else { continue };
                if open
                    .send(tokio_websockets::Message::binary(input.simlock()))
                    .await
                    .is_err()
                {
                    socket = None;
                }
            }
        }
    };
    tokio::select! {
        () = picture => {}
        () = input => {}
    }
}
