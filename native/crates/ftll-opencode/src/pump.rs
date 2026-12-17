//! Reads OpenCode's event stream for as long as the backend lives, reconnecting when it drops, and
//! hands each event to its session's task ([`crate::session`]). Every session hears when the
//! stream goes and when it is live again, in order with its events.

use std::sync::Arc;
use std::time::Duration;

use ftll_retry::{Backoff, Retry};
use futures_util::StreamExt;
use serde_json::Value;
use tokio::sync::watch;

use crate::http::Client;
use crate::session::Shared;
use crate::sse::SseDecoder;

/// OpenCode sends a heartbeat every 10 to 15 seconds; this much silence means the stream is stuck.
const SILENCE: Duration = Duration::from_secs(45);
/// The waits before opening the stream again.
const REOPEN: Backoff = Backoff {
    first: Duration::from_millis(250),
    max: Duration::from_secs(5),
};

/// Runs until the daemon stops listening.
pub async fn run(shared: Arc<Shared>) {
    let mut reopen = Retry::new(REOPEN);
    while shared.listening() {
        let mut replaced = shared.servers.subscribe();
        replaced.borrow_and_update();
        let Some(client) = shared.client() else { return };
        match client.events().await {
            Ok(response) => {
                tracing::debug!(base = client.base(), "opencode event stream opened");
                reopen.reset();
                let ended = read(&shared, &client, response, &mut replaced).await;
                shared.stream_down().await;
                tracing::warn!(reason = %ended, "opencode event stream ended; reconnecting");
            }
            Err(error) => {
                tracing::warn!(base = client.base(), %error, "could not open the opencode event stream")
            }
        }
        tokio::time::sleep(reopen.next_wait()).await;
    }
}

async fn read(
    shared: &Arc<Shared>,
    client: &Client,
    response: reqwest::Response,
    replaced: &mut watch::Receiver<u64>,
) -> String {
    let mut body = response.bytes_stream();
    let mut decoder = SseDecoder::default();
    let mut silence = Box::pin(tokio::time::sleep(SILENCE));
    loop {
        tokio::select! {
            chunk = body.next() => {
                let chunk = match chunk {
                    Some(Ok(chunk)) => chunk,
                    Some(Err(error)) => return error.without_url().to_string(),
                    None => return "closed by the server".into(),
                };
                silence.as_mut().reset(tokio::time::Instant::now() + SILENCE);
                let Ok(events) = decoder.push(&chunk) else {
                    // Recovery: what it said comes back with the read-back that follows.
                    return format!("an event was larger than {} bytes", crate::sse::MAX_EVENT);
                };
                for data in events {
                    let Ok(event) = serde_json::from_str::<Value>(&data) else {
                        tracing::debug!("skipped an unreadable opencode event");
                        continue;
                    };
                    if event.get("type").and_then(Value::as_str) == Some("server.connected") {
                        tracing::debug!(base = client.base(), "opencode event stream is live");
                        shared.stream_up().await;
                        continue;
                    }
                    // Waits when a session's inbox is full: the stream slows down, nothing is lost.
                    shared.live(event).await;
                }
            }
            () = &mut silence => return format!("no events for {}s", SILENCE.as_secs()),
            // The old server may linger, still talking; the new one is the one that counts.
            Ok(()) = replaced.changed() => return "a restarted server replaced this one".into(),
        }
    }
}
