//! Shell and thread subscriptions for clients: a snapshot or a replay from the client's cursor,
//! then live events, as link notifications. The live feed is subscribed under the same lock as
//! the first read, so nothing falls between them; a subscriber that falls behind it catches up
//! from the store, and anything at or before its cursor is skipped.
//!
//! What a client sees is decorated ([`crate::placement`]): threads name their machine and projects
//! carry their checkouts. A thread subscription also carries the thread's live items that are not
//! in any log (its git status), relayed from its satellite while that is online: the commander
//! subscribes to them there (`subscribe_live`) and passes each one on, again on every new link.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use ftll_link::{IncomingRequest, Link, LinkError, Payload};
use ftll_protocol::{
    ClientRequest, ErrorCode, Event, EventRecord, LogId, MachineId, Notification, Reply, Request, RequestId,
    RpcError, Seq, StreamItem, ThreadId,
};
use tokio::sync::{broadcast, mpsc};
use tokio::task::AbortHandle;

use super::{Commander, Relays, lock};
use crate::core::{Core, ShellStart, ThreadStart};

/// How long a subscription waits before trying again when the link's queue is full.
const BACKED_UP: Duration = Duration::from_millis(20);

/// What a subscription follows.
#[derive(Debug, Clone)]
enum Feed {
    /// The commander's log, shell events only.
    Shell,
    /// One thread in the mirror of `log`, of `machine`.
    Thread {
        log: LogId,
        thread: ThreadId,
        machine: Option<MachineId>,
    },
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
                Feed::Thread { log, thread, .. } => core.thread_after(&log, &thread, after),
            })
            .await
    }

    /// `record` as the client sees it.
    async fn decorate(&self, commander: &Commander, mut record: EventRecord) -> EventRecord {
        if !Core::decorates(&record.event) {
            return record;
        }
        match self {
            Feed::Thread { machine, .. } => {
                if let Event::ThreadCreated { thread } | Event::ThreadImported { thread, .. } =
                    &mut record.event
                {
                    thread.machine.clone_from(machine);
                }
                record
            }
            Feed::Shell => {
                commander
                    .read(move |core| {
                        if let Err(error) = core.decorate(&mut record.event) {
                            tracing::warn!(%error, "could not fill in an event for a client");
                        }
                        record
                    })
                    .await
            }
        }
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
    let started = commander
        .read(move |core| {
            let (live, start, cursor) = core.shell_start(after)?;
            let items = match start {
                ShellStart::Events(records) => {
                    let mut items = Vec::with_capacity(records.len());
                    for mut record in records {
                        core.decorate(&mut record.event)?;
                        items.push(StreamItem::Event(record));
                    }
                    items
                }
                ShellStart::Snapshot(snapshot) => vec![StreamItem::Shell(snapshot)],
            };
            Ok::<_, crate::Error>((live, items, cursor))
        })
        .await;
    let (live, items, cursor) = match started {
        Ok(started) => started,
        Err(error) => {
            let _ = incoming.fail(internal(error));
            return None;
        }
    };
    begin(
        commander,
        incoming,
        link,
        id,
        Feed::Shell,
        live,
        items,
        cursor,
        None,
    )
}

pub async fn thread(
    commander: &Arc<Commander>,
    incoming: IncomingRequest,
    link: &Link,
    id: &RequestId,
    thread: ThreadId,
    after: Option<Seq>,
    // Thread transfer (H9)
    cursor_log: Option<LogId>,
) -> Option<AbortHandle> {
    let started = match start_thread(commander, &thread, after, cursor_log).await {
        Ok(Some(started)) => started,
        Ok(None) => {
            let error = RpcError::new(ErrorCode::NotFound, format!("no such thread {thread}"));
            let _ = incoming.fail(error);
            return None;
        }
        Err(error) => {
            let _ = incoming.fail(error);
            return None;
        }
    };
    let initial = match encode(id, started.items, link) {
        Ok(initial) => initial,
        Err(error) => {
            let _ = incoming.fail(error);
            return None;
        }
    };
    incoming.reply(&Reply::Subscribed).ok()?;
    let (commander, id, link) = (commander.clone(), id.clone(), link.clone());
    let task = tokio::spawn(async move {
        let (mut feed, mut live, mut initial, mut cursor) =
            (started.feed, started.live, initial, started.cursor);
        loop {
            let Feed::Thread { machine, .. } = &feed else {
                return;
            };
            // Only the mirror has the snapshot or replay. Queue it before starting the live
            // relay, even on a backed-up link. An unchanged git status is sent just once.
            for payload in initial {
                if !send(&link, payload).await {
                    return;
                }
            }
            let beside = machine.clone().map(|machine| {
                relay_live(
                    commander.clone(),
                    machine,
                    thread.clone(),
                    id.clone(),
                    link.clone(),
                )
            });
            let follow = follow(
                commander.clone(),
                feed.clone(),
                live,
                id.clone(),
                Vec::new(),
                cursor,
                link.clone(),
            );
            // The relay ends only with the link; the subscription ends with the feed.
            let followed = match beside {
                Some(beside) => tokio::select! { followed = follow => followed, () = beside => return },
                None => follow.await,
            };
            if followed != Followed::Moved {
                return;
            }
            // Thread transfer (H9): the thread runs on another machine now. Its subscriber starts
            // over from a snapshot of that machine's log, on the same subscription.
            let next = match start_thread(&commander, &thread, None, None).await {
                Ok(Some(next)) => next,
                _ => return,
            };
            initial = match encode(&id, next.items, &link) {
                Ok(initial) => initial,
                Err(error) => {
                    tracing::error!(%error, %thread, "could not follow a thread to its new machine");
                    return;
                }
            };
            (feed, live, cursor) = (next.feed, next.live, next.cursor);
        }
    });
    Some(task.abort_handle())
}

/// A thread subscription's first items, live feed and cursor, from the mirror that holds it.
struct ThreadStarted {
    feed: Feed,
    live: broadcast::Receiver<EventRecord>,
    items: Vec<StreamItem>,
    cursor: Seq,
}

async fn start_thread(
    commander: &Arc<Commander>,
    thread: &ThreadId,
    after: Option<Seq>,
    cursor_log: Option<LogId>,
) -> Result<Option<ThreadStarted>, RpcError> {
    let wanted = thread.clone();
    let started = commander
        .read(move |core| core.thread_start(&wanted, after, cursor_log.as_ref()))
        .await;
    let feed = match started {
        Ok(Some(feed)) => feed,
        Ok(None) => return Ok(None),
        Err(error) => return Err(internal(error)),
    };
    let machine = feed.machine.clone();
    let (items, cursor) = match feed.start {
        ThreadStart::Events(records) => {
            let items = records
                .into_iter()
                .map(|mut record| {
                    if let Event::ThreadCreated { thread } | Event::ThreadImported { thread, .. } =
                        &mut record.event
                    {
                        thread.machine.clone_from(&machine);
                    }
                    StreamItem::Event(record)
                })
                .collect();
            (items, feed.cursor)
        }
        ThreadStart::Raw(raw) => match raw.fold() {
            // The snapshot is as of its own read; follow on from there.
            Ok(mut snapshot) => {
                snapshot.thread.machine.clone_from(&machine);
                let cursor = snapshot.seq.max(feed.cursor);
                (vec![StreamItem::Thread(snapshot)], cursor)
            }
            Err(error) => return Err(internal(error)),
        },
    };
    Ok(Some(ThreadStarted {
        feed: Feed::Thread {
            log: feed.log,
            thread: thread.clone(),
            machine,
        },
        live: feed.live,
        items,
        cursor,
    }))
}

/// Answers the subscribe and starts following, with `beside` running alongside for as long. The
/// reply goes out before the first item: both queue on the same link.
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
    beside: Option<Pin<Box<dyn Future<Output = ()> + Send>>>,
) -> Option<AbortHandle> {
    let initial = match encode(id, items, link) {
        Ok(initial) => initial,
        Err(error) => {
            let _ = incoming.fail(error);
            return None;
        }
    };
    incoming.reply(&Reply::Subscribed).ok()?;
    let follow = follow(
        commander.clone(),
        feed,
        live,
        id.clone(),
        initial,
        cursor,
        link.clone(),
    );
    let task = tokio::spawn(async move {
        match beside {
            // The relay ends only with the link; the subscription ends with the feed.
            Some(beside) => tokio::select! { _ = follow => {}, () = beside => {} },
            None => {
                follow.await;
            }
        }
    });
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

/// How following a feed ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Followed {
    Ended,
    // Thread transfer (H9)
    /// The thread followed moved to another machine's log.
    Moved,
}

/// Thread transfer (H9): whether `feed`'s thread is held by another log now.
async fn moved_away(commander: &Commander, feed: &Feed) -> bool {
    let Feed::Thread { log, thread, .. } = feed else {
        return false;
    };
    let (log, thread) = (log.clone(), thread.clone());
    commander
        .read(move |core| core.thread_log(&thread).is_some_and(|holder| *holder != log))
        .await
}

async fn follow(
    commander: Arc<Commander>,
    feed: Feed,
    mut live: broadcast::Receiver<EventRecord>,
    id: RequestId,
    initial: Vec<Payload>,
    mut cursor: Seq,
    link: Link,
) -> Followed {
    for payload in initial {
        if !send(&link, payload).await {
            return Followed::Ended;
        }
    }
    // Thread transfer (H9): told when a thread switches machines.
    let mut moves = commander.transfers().moves();
    if matches!(feed, Feed::Thread { .. }) && moved_away(&commander, &feed).await {
        return Followed::Moved;
    }
    loop {
        let received = tokio::select! {
            received = live.recv() => received,
            changed = moves.changed(), if matches!(feed, Feed::Thread { .. }) => {
                if changed.is_ok() && moved_away(&commander, &feed).await {
                    return Followed::Moved;
                }
                continue;
            }
        };
        let records = match received {
            Ok(record) => vec![record],
            Err(broadcast::error::RecvError::Lagged(_)) => match feed.replay(&commander, cursor).await {
                Ok(records) => records,
                Err(error) => {
                    tracing::error!(%error, "could not catch a subscriber up");
                    return Followed::Ended;
                }
            },
            // Recovery: the mirror was started over ([`crate::Core::remirror`]). The client links
            // again and resubscribes; its cursor is the old mirror's, so it gets a snapshot.
            Err(broadcast::error::RecvError::Closed) => {
                link.close("this machine's mirror started over; subscribe again");
                return Followed::Ended;
            }
        };
        for record in records {
            if record.seq <= cursor {
                continue;
            }
            cursor = record.seq;
            if !feed.wants(&record) {
                continue;
            }
            // Thread transfer (H9): the source's copy going, once the thread runs elsewhere, is
            // the move, not a delete.
            if matches!(record.event, Event::ThreadDeleted { .. }) && moved_away(&commander, &feed).await {
                return Followed::Moved;
            }
            let record = feed.decorate(&commander, record).await;
            let payload = match notification(&id, StreamItem::Event(record)) {
                Ok(payload) => payload,
                Err(error) => {
                    tracing::error!(%error, "could not encode an event");
                    return Followed::Ended;
                }
            };
            if !send(&link, payload).await {
                return Followed::Ended;
            }
        }
    }
}

/// One relay's place in a satellite link's table, and its subscription there: both go when the
/// relay does.
pub(crate) struct Relay {
    pub relays: Relays,
    pub subscription: RequestId,
    pub link: Link,
}

impl Drop for Relay {
    fn drop(&mut self) {
        lock(&self.relays).remove(&self.subscription);
        if self.link.is_closed() {
            return;
        }
        let (link, subscription) = (self.link.clone(), self.subscription.clone());
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                let id = RequestId(format!("{subscription}:end"));
                let request = ClientRequest::new(id, Request::Unsubscribe { subscription });
                let _ = link.request::<_, Reply>(&request).await;
            });
        }
    }
}

/// Relays `thread`'s live items from `machine` to the client subscription `id` on `link`, from
/// each new link of the machine in turn, until the client's link goes.
async fn relay_live(
    commander: Arc<Commander>,
    machine: MachineId,
    thread: ThreadId,
    id: RequestId,
    link: Link,
) {
    let mut changes = commander.link_changes();
    let mut attempt = 0u64;
    loop {
        changes.borrow_and_update();
        if let Some(linked) = commander.linked(&machine).filter(|l| !l.link.is_closed()) {
            attempt += 1;
            let subscription = RequestId(format!("live:{id}:{}:{attempt}", linked.generation.0));
            let (tx, mut rx) = mpsc::unbounded_channel();
            lock(&linked.relays).insert(subscription.clone(), tx);
            let _relay = Relay {
                relays: linked.relays.clone(),
                subscription: subscription.clone(),
                link: linked.link.clone(),
            };
            let request = ClientRequest::new(
                subscription.clone(),
                Request::SubscribeLive {
                    thread: thread.clone(),
                },
            );
            match linked.link.request::<_, Reply>(&request).await {
                Ok(Reply::Subscribed) => {
                    while let Some(item) = rx.recv().await {
                        let payload = match notification(&id, item) {
                            Ok(payload) => payload,
                            Err(error) => {
                                tracing::error!(%error, "could not encode a live item");
                                return;
                            }
                        };
                        if !send(&link, payload).await {
                            return;
                        }
                    }
                }
                Ok(other) => tracing::debug!(?other, "a satellite answered subscribe_live oddly"),
                Err(error) => tracing::debug!(%error, %machine, %thread, "no live items from the satellite"),
            }
        }
        if link.is_closed() || changes.changed().await.is_err() {
            return;
        }
    }
}
