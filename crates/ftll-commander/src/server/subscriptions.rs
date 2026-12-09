//! Shell and thread subscriptions for clients: a snapshot or a replay from the client's cursor,
//! then live events, as link notifications. The live feed is subscribed under the same lock as
//! the first read, so nothing falls between them; a subscriber that falls behind it catches up
//! from the store, and anything at or before its cursor is skipped.

use std::sync::Arc;
use std::time::Duration;

use ftll_link::{IncomingRequest, Link, LinkError, Payload};
use ftll_protocol::{
    ErrorCode, EventRecord, LogId, Notification, Reply, RequestId, RpcError, Seq, StreamItem, ThreadId,
};
use tokio::sync::broadcast;
use tokio::task::AbortHandle;

use super::Commander;
use crate::core::{ShellStart, ThreadStart};

/// How long a subscription waits before trying again when the link's queue is full.
const BACKED_UP: Duration = Duration::from_millis(20);

/// What a subscription follows.
#[derive(Debug, Clone)]
enum Feed {
    /// The commander's log, shell events only.
    Shell,
    /// One thread in the mirror of `log`.
    Thread { log: LogId, thread: ThreadId },
}

impl Feed {
    fn wants(&self, record: &EventRecord) -> bool {
        match self {
            Feed::Shell => record.event.in_shell(),
            Feed::Thread { thread, .. } => record.event.thread() == Some(thread),
        }
    }

    /// The events after `after` this feed carries, from the store.
    async fn replay(&self, commander: &Commander, after: Seq) -> crate::Result<Vec<EventRecord>> {
        let feed = self.clone();
        commander
            .read(move |core| match feed {
                Feed::Shell => core.shell_after(after),
                Feed::Thread { log, thread } => core.thread_after(&log, &thread, after),
            })
            .await
    }
}

fn internal(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

pub async fn shell(
    commander: &Arc<Commander>,
    incoming: IncomingRequest,
    link: &Link,
    id: &RequestId,
    after: Option<Seq>,
) -> Option<AbortHandle> {
    let started = commander.read(move |core| core.shell_start(after)).await;
    let (live, start, cursor) = match started {
        Ok(started) => started,
        Err(error) => {
            let _ = incoming.fail(internal(error));
            return None;
        }
    };
    let items = match start {
        ShellStart::Events(records) => records.into_iter().map(StreamItem::Event).collect(),
        ShellStart::Snapshot(snapshot) => vec![StreamItem::Shell(snapshot)],
    };
    begin(commander, incoming, link, id, Feed::Shell, live, items, cursor)
}

pub async fn thread(
    commander: &Arc<Commander>,
    incoming: IncomingRequest,
    link: &Link,
    id: &RequestId,
    thread: ThreadId,
    after: Option<Seq>,
) -> Option<AbortHandle> {
    let wanted = thread.clone();
    let started = commander
        .read(move |core| core.thread_start(&wanted, after))
        .await;
    let feed = match started {
        Ok(Some(feed)) => feed,
        Ok(None) => {
            let error = RpcError::new(ErrorCode::NotFound, format!("no such thread {thread}"));
            let _ = incoming.fail(error);
            return None;
        }
        Err(error) => {
            let _ = incoming.fail(internal(error));
            return None;
        }
    };
    let (items, cursor) = match feed.start {
        ThreadStart::Events(records) => (records.into_iter().map(StreamItem::Event).collect(), feed.cursor),
        ThreadStart::Raw(raw) => match raw.fold() {
            // The snapshot is as of its own read; follow on from there.
            Ok(snapshot) => {
                let cursor = snapshot.seq.max(feed.cursor);
                (vec![StreamItem::Thread(snapshot)], cursor)
            }
            Err(error) => {
                let _ = incoming.fail(internal(error));
                return None;
            }
        },
    };
    let followed = Feed::Thread {
        log: feed.log,
        thread,
    };
    begin(commander, incoming, link, id, followed, feed.live, items, cursor)
}

/// Answers the subscribe and starts following. The reply goes out before the first item: both
/// queue on the same link.
#[allow(clippy::too_many_arguments)]
fn begin(
    commander: &Arc<Commander>,
    incoming: IncomingRequest,
    link: &Link,
    id: &RequestId,
    feed: Feed,
    live: broadcast::Receiver<EventRecord>,
    items: Vec<StreamItem>,
    cursor: Seq,
) -> Option<AbortHandle> {
    let initial = match encode(id, items, link) {
        Ok(initial) => initial,
        Err(error) => {
            let _ = incoming.fail(error);
            return None;
        }
    };
    incoming.reply(&Reply::Subscribed).ok()?;
    let task = tokio::spawn(follow(
        commander.clone(),
        feed,
        live,
        id.clone(),
        initial,
        cursor,
        link.clone(),
    ));
    Some(task.abort_handle())
}

/// Encodes a subscription's first items, refusing one too large for the client to read.
fn encode(id: &RequestId, items: Vec<StreamItem>, link: &Link) -> Result<Vec<Payload>, RpcError> {
    let limit = link.peer_max_frame() as usize - 1;
    items
        .into_iter()
        .map(|item| {
            let payload = notification(id, item).map_err(internal)?;
            if payload.len() > limit {
                return Err(internal(format!(
                    "the snapshot is {} bytes, over the client's {limit}-byte frame limit",
                    payload.len()
                )));
            }
            Ok(payload)
        })
        .collect()
}

fn notification(id: &RequestId, item: StreamItem) -> Result<Payload, LinkError> {
    Payload::json(&Notification::Stream {
        subscription: id.clone(),
        item,
    })
}

/// Sends `payload`, waiting while the link is backed up. False once the link is gone.
async fn send(link: &Link, payload: Payload) -> bool {
    loop {
        match link.notify_raw(payload.clone()) {
            Ok(()) => return true,
            Err(LinkError::Overloaded(_)) => tokio::time::sleep(BACKED_UP).await,
            Err(error) => {
                if !error.is_link_lost() {
                    tracing::error!(%error, "could not send a subscription item; ending it");
                }
                return false;
            }
        }
    }
}

async fn follow(
    commander: Arc<Commander>,
    feed: Feed,
    mut live: broadcast::Receiver<EventRecord>,
    id: RequestId,
    initial: Vec<Payload>,
    mut cursor: Seq,
    link: Link,
) {
    for payload in initial {
        if !send(&link, payload).await {
            return;
        }
    }
    loop {
        let records = match live.recv().await {
            Ok(record) => vec![record],
            Err(broadcast::error::RecvError::Lagged(_)) => match feed.replay(&commander, cursor).await {
                Ok(records) => records,
                Err(error) => {
                    tracing::error!(%error, "could not catch a subscriber up");
                    return;
                }
            },
            Err(broadcast::error::RecvError::Closed) => return,
        };
        for record in records {
            if record.seq <= cursor {
                continue;
            }
            cursor = record.seq;
            if !feed.wants(&record) {
                continue;
            }
            let payload = match notification(&id, StreamItem::Event(record)) {
                Ok(payload) => payload,
                Err(error) => {
                    tracing::error!(%error, "could not encode an event");
                    return;
                }
            };
            if !send(&link, payload).await {
                return;
            }
        }
    }
}
