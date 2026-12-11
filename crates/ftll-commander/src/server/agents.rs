//! A stream read once, for agents' tools (unit M1): subscribe on a machine's link the way the app's
//! relays do (`subscribe_live`, `subscribe_grep`), take items until the caller has what it needs
//! or a deadline passes, and unsubscribe. Dropping the relay unsubscribes on the machine, which
//! stops a search there.

use std::sync::Arc;
use std::time::Instant;

use ftll_protocol::{ClientRequest, ErrorCode, MachineId, Reply, Request, RequestId, RpcError, StreamItem};
use tokio::sync::mpsc;

use super::subscriptions::Relay;
use super::{Commander, lock};

/// Items of `request` (a subscription) on `machine`'s link, until `more` says enough or
/// `deadline` passes.
pub(crate) async fn collect(
    commander: &Arc<Commander>,
    machine: &MachineId,
    id: &RequestId,
    request: Request,
    deadline: Instant,
    mut more: impl FnMut(&StreamItem) -> bool,
) -> Result<Vec<StreamItem>, RpcError> {
    let Some(linked) = commander.linked(machine).filter(|l| !l.link.is_closed()) else {
        return Err(RpcError::new(
            ErrorCode::Unreachable,
            format!("{machine} is offline."),
        ));
    };
    let subscription = RequestId(format!("agent:{id}:{}", linked.generation.0));
    let (tx, mut rx) = mpsc::unbounded_channel();
    lock(&linked.relays).insert(subscription.clone(), tx);
    let _relay = Relay {
        relays: linked.relays.clone(),
        subscription: subscription.clone(),
        link: linked.link.clone(),
    };
    let request = ClientRequest::new(subscription, request);
    let subscribed =
        tokio::time::timeout_at(deadline.into(), linked.link.request::<_, Reply>(&request)).await;
    match subscribed {
        Ok(Ok(Reply::Subscribed)) => {}
        Ok(Ok(other)) => {
            return Err(RpcError::new(
                ErrorCode::Internal,
                format!("the machine answered {other:?}"),
            ));
        }
        Ok(Err(ftll_link::LinkError::Remote(error))) => return Err(error),
        Ok(Err(other)) => return Err(RpcError::new(ErrorCode::Unreachable, other.to_string())),
        Err(_) => {
            return Err(RpcError::new(
                ErrorCode::Unreachable,
                format!("{machine} didn't answer in time."),
            ));
        }
    }
    let mut items = Vec::new();
    while let Ok(Some(item)) = tokio::time::timeout_at(deadline.into(), rx.recv()).await {
        let go_on = more(&item);
        items.push(item);
        if !go_on {
            break;
        }
    }
    Ok(items)
}
