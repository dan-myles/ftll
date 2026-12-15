//! Content search through the commander: an app's `subscribe_grep` goes to the machine that holds
//! the scope (a thread's machine, or one with a checkout of the project), as a subscription of
//! the commander's own on that machine's link, and its batches are relayed under the app's id.
//!
//! The app unsubscribing (or its link going) drops the relay, which unsubscribes on the machine,
//! and that stops the search there. If the machine's link goes first, the app gets a last batch
//! saying the search was cut off ([`GrepStop::Lost`]). File commands themselves need nothing
//! here: they route like any machine command.

use std::sync::Arc;

use ftll_link::{IncomingRequest, Link};
use ftll_protocol::files::{GrepBatch, GrepDone, GrepQuery, GrepStop, Scope};
use ftll_protocol::{
    ClientRequest, ErrorCode, MachineId, Notification, Reply, Request, RequestId, RpcError, StreamItem,
};
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

use super::subscriptions::{Relay, send};
use super::{Commander, lock};

async fn machine_of(commander: &Arc<Commander>, scope: &Scope) -> Result<MachineId, RpcError> {
    match scope.clone() {
        Scope::Thread(thread) => commander.read(move |core| core.thread_machine(&thread)).await,
        Scope::Project(project) => commander.read(move |core| core.project_machine(&project)).await,
    }
}

/// Starts relaying a content search; the handle stops it.
pub async fn grep(
    commander: &Arc<Commander>,
    incoming: IncomingRequest,
    link: &Link,
    id: &RequestId,
    scope: Scope,
    query: GrepQuery,
) -> Option<AbortHandle> {
    let machine = match machine_of(commander, &scope).await {
        Ok(machine) => machine,
        Err(error) => {
            let _ = incoming.fail(error);
            return None;
        }
    };
    let Some(linked) = commander.linked(&machine).filter(|l| !l.link.is_closed()) else {
        let _ = incoming.fail(RpcError::new(
            ErrorCode::Unreachable,
            format!("{machine} is offline."),
        ));
        return None;
    };
    let subscription = RequestId(format!("grep:{id}:{}", linked.generation.0));
    let (tx, mut rx) = mpsc::unbounded_channel();
    lock(&linked.relays).insert(subscription.clone(), tx);
    let relay = Relay {
        relays: linked.relays.clone(),
        subscription: subscription.clone(),
        link: linked.link.clone(),
    };
    let request = ClientRequest::new(subscription, Request::SubscribeGrep { scope, query });
    match linked.link.request::<_, Reply>(&request).await {
        Ok(Reply::Subscribed) => {}
        Ok(other) => {
            let _ = incoming.fail(RpcError::new(
                ErrorCode::Internal,
                format!("the machine answered a search with {other:?}"),
            ));
            return None;
        }
        Err(error) => {
            let error = match error {
                ftll_link::LinkError::Remote(error) => error,
                other => RpcError::new(ErrorCode::Unreachable, other.to_string()),
            };
            let _ = incoming.fail(error);
            return None;
        }
    }
    incoming.reply(&Reply::Subscribed).ok()?;
    let (id, link) = (id.clone(), link.clone());
    let task = tokio::spawn(async move {
        let _relay = relay;
        let notify = |item: StreamItem| {
            ftll_link::Payload::json(&Notification::Stream {
                subscription: id.clone(),
                item,
            })
        };
        while let Some(item) = rx.recv().await {
            let done = matches!(&item, StreamItem::Grep(batch) if batch.done.is_some());
            let Ok(payload) = notify(item) else { return };
            if !send(&link, payload).await || done {
                return;
            }
        }
        // The machine's link went before the search ended.
        let lost = GrepBatch {
            files: Vec::new(),
            done: Some(GrepDone {
                searched: 0,
                skipped: 0,
                stopped: Some(GrepStop::Lost),
                partial: false,
            }),
        };
        if let Ok(payload) = notify(StreamItem::Grep(Box::new(lost))) {
            let _ = send(&link, payload).await;
        }
    });
    Some(task.abort_handle())
}
