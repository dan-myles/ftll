//! Shell and thread subscriptions: a snapshot or a replay from the client's cursor, then live
//! events, as link notifications. A subscriber that falls behind the live buffer catches up from
//! the store.

use std::sync::Arc;
use std::time::Duration;

use ftll_backend::Backend;
use ftll_link::{Link, LinkError, Payload};
use ftll_protocol::{ErrorCode, EventRecord, Notification, RequestId, RpcError, Seq, StreamItem, ThreadId};
use tokio::sync::broadcast;

/// How long a subscription waits before trying again when the link's queue is full: the client
/// is reading slower than events arrive. Meanwhile the live buffer may lag, and then the
/// subscription catches up from the store.
const BACKED_UP: Duration = Duration::from_millis(20);

use crate::orchestrator::Orchestrator;

/// What a subscription follows.
#[derive(Debug, Clone)]
pub enum Topic {
    Shell,
    Thread(ThreadId),
}

impl Topic {
    fn wants(&self, record: &EventRecord) -> bool {
        match self {
            Topic::Shell => record.event.in_shell(),
            Topic::Thread(thread) => record.event.thread() == Some(thread),
        }
    }

    fn thread(&self) -> Option<&ThreadId> {
        match self {
            Topic::Shell => None,
            Topic::Thread(thread) => Some(thread),
        }
    }
}

/// The first items of a subscription and the cursor they leave it at. `after` resumes when it's a
/// cursor this log has reached; anything else starts from a snapshot.
pub async fn start<B: Backend>(
    orchestrator: &Orchestrator<B>,
    topic: &Topic,
    after: Option<Seq>,
) -> Result<(Vec<StreamItem>, Seq), RpcError> {
    enum Start {
        Ready(Vec<StreamItem>, Seq),
        /// Folded after the store lock is released.
        Thread(Box<crate::store::RawThread>, Seq),
    }
    let internal = |e: crate::store::StoreError| RpcError::new(ErrorCode::Internal, e.to_string());
    let not_found =
        |thread: &ThreadId| RpcError::new(ErrorCode::NotFound, format!("no such thread {thread}"));
    let topic = topic.clone();
    let start = orchestrator
        .read(move |store| {
            let last = store.last_seq().map_err(internal)?;
            if let Topic::Thread(thread) = &topic
                && store.thread(thread).map_err(internal)?.is_none()
            {
                return Err(not_found(thread));
            }
            if let Some(after) = after.filter(|after| *after <= last) {
                let records = store.events_after(after, topic.thread()).map_err(internal)?;
                return Ok(Start::Ready(
                    records.into_iter().map(StreamItem::Event).collect(),
                    last,
                ));
            }
            match &topic {
                Topic::Shell => Ok(Start::Ready(
                    vec![StreamItem::Shell(store.shell_snapshot().map_err(internal)?)],
                    last,
                )),
                Topic::Thread(thread) => match store.thread_snapshot_raw(thread).map_err(internal)? {
                    Some(raw) => Ok(Start::Thread(Box::new(raw), last)),
                    None => Err(not_found(thread)),
                },
            }
        })
        .await?;
    match start {
        Start::Ready(items, last) => Ok((items, last)),
        Start::Thread(raw, last) => {
            let snapshot = raw.fold().map_err(internal)?;
            // The snapshot is as of its own read; follow on from there.
            let seq = snapshot.seq.max(last);
            Ok((vec![StreamItem::Thread(snapshot)], seq))
        }
    }
}

/// Encodes a subscription's first items, refusing the subscription when one is too large for the
/// client to read.
pub fn encode(id: &RequestId, items: Vec<StreamItem>, link: &Link) -> Result<Vec<Payload>, RpcError> {
    let limit = link.peer_max_frame() as usize - 1;
    items
        .into_iter()
        .map(|item| {
            let payload = notification(id, item)
                .map_err(|error| RpcError::new(ErrorCode::Internal, error.to_string()))?;
            if payload.len() > limit {
                return Err(RpcError::new(
                    ErrorCode::Internal,
                    format!(
                        "the snapshot is {} bytes, over the client's {limit}-byte frame limit",
                        payload.len()
                    ),
                ));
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

/// Sends `payload`, waiting while the link is backed up. False once the link is gone or the
/// payload can't be sent at all.
pub(crate) async fn send(link: &Link, payload: Payload) -> bool {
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

/// Sends `initial`, then follows the log from `cursor` until the client goes away.
pub async fn follow<B: Backend>(
    orchestrator: Arc<Orchestrator<B>>,
    mut live: broadcast::Receiver<EventRecord>,
    topic: Topic,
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
            Err(broadcast::error::RecvError::Lagged(_)) => {
                let thread = topic.thread().cloned();
                let replay = orchestrator.read(move |store| store.events_after(cursor, thread.as_ref()));
                match replay.await {
                    Ok(records) => records,
                    Err(error) => {
                        tracing::error!(%error, "could not catch a subscriber up");
                        return;
                    }
                }
            }
            Err(broadcast::error::RecvError::Closed) => return,
        };
        for record in records {
            if record.seq <= cursor {
                continue;
            }
            cursor = record.seq;
            if !topic.wants(&record) {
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

// Commander
/// Events a log subscription reads from the store at a time while it catches up.
const LOG_PAGE: usize = 512;

/// Where a log subscription starts: `after`, or the beginning. Refused when `after` is past the
/// end of this log: the subscriber holds a cursor this log never issued.
/// Recovery: a cursor past this log's end, or one whose event here was written at another time
/// than `at` says (the mirror's), means this log was restored from an older backup: refused with
/// [`ErrorCode::Conflict`], so the commander stops following it rather than mirror a history that
/// isn't the one it holds.
pub async fn start_log<B: Backend>(
    orchestrator: &Orchestrator<B>,
    after: Option<Seq>,
    at: Option<ftll_protocol::Millis>,
) -> Result<Seq, RpcError> {
    let after = after.unwrap_or_default();
    let (last, there) = orchestrator
        .read(move |store| {
            let last = store.last_seq()?;
            let there = match after.0.checked_sub(1) {
                Some(before) if after <= last => store.log_after(Seq(before), 1)?.into_iter().next(),
                _ => None,
            };
            Ok::<_, ftll_store::StoreError>((last, there))
        })
        .await
        .map_err(|e| RpcError::new(ErrorCode::Internal, e.to_string()))?;
    if after > last {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            format!(
                "this machine's log ends at {}, before the {} events the commander mirrored: it was restored from an older backup",
                last.0, after.0
            ),
        ));
    }
    if let (Some(at), Some(there)) = (at, there)
        && there.seq == after
        && there.at != at
    {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            format!(
                "this machine's log was rewritten at event {}, which the commander mirrored before: it was restored from an older backup",
                after.0
            ),
        ));
    }
    Ok(after)
}

/// Sends every event after `cursor` in order, then live events, until the subscriber goes away:
/// the replication feed a commander mirrors this log from. `live` was subscribed before `cursor`
/// was read, so catching up from the store and then following it leaves no gap; anything at or
/// before the cursor is a repeat and skipped.
pub async fn follow_log<B: Backend>(
    orchestrator: Arc<Orchestrator<B>>,
    mut live: broadcast::Receiver<EventRecord>,
    id: RequestId,
    mut cursor: Seq,
    link: Link,
) {
    'catch_up: loop {
        loop {
            let after = cursor;
            let page = match orchestrator
                .read(move |store| store.log_after(after, LOG_PAGE))
                .await
            {
                Ok(page) => page,
                Err(error) => {
                    tracing::error!(%error, "could not read the log for a subscriber");
                    return;
                }
            };
            let Some(last) = page.last().map(|record| record.seq) else {
                break;
            };
            for record in page {
                if !send_event(&link, &id, record).await {
                    return;
                }
            }
            cursor = last;
        }
        loop {
            let record = match live.recv().await {
                Ok(record) => record,
                Err(broadcast::error::RecvError::Lagged(_)) => continue 'catch_up,
                Err(broadcast::error::RecvError::Closed) => return,
            };
            if record.seq <= cursor {
                continue;
            }
            cursor = record.seq;
            if !send_event(&link, &id, record).await {
                return;
            }
        }
    }
}

async fn send_event(link: &Link, id: &RequestId, record: EventRecord) -> bool {
    match notification(id, StreamItem::Event(record)) {
        Ok(payload) => send(link, payload).await,
        Err(error) => {
            tracing::error!(%error, "could not encode an event");
            false
        }
    }
}
