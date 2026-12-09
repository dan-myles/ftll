//! A satellite's link to the commander.
//!
//! 1. The satellite registers ([`Uplink::Register`]). The commander makes this link the
//!    machine's newest, closing any older one, records the machine online, and opens a mirror for
//!    a log it hasn't seen.
//! 2. The commander subscribes to the satellite's log after its mirror's cursor.
//! 3. Events arrive in order and are mirrored in batches: whatever has arrived by the time the
//!    previous batch is written goes in the next one, so a burst costs one transaction and a lone
//!    delta adds one write. Heartbeats update the machine's load.
//! 4. When the link ends, the machine goes offline, unless a newer link has taken over.
//!
//! A feed resumes from the mirror's durable cursor, and only the newest link of a machine may
//! write to its mirror, so the mirror never has a gap or a repeat whatever drops when.

use std::sync::Arc;
use std::time::Duration;

use ftll_link::{Inbound, Incoming, Link, LinkError, Payload};
use ftll_protocol::link::Hello;
use ftll_protocol::machine::{Registration, Uplink, UplinkNotice};
use ftll_protocol::{
    ClientRequest, ErrorCode, EventRecord, LogId, MachineId, Notification, Reply, Request, RequestId,
    RpcError, StreamItem,
};
use futures_util::FutureExt;

use super::{Commander, Inner, closed_cleanly};
use crate::core::Registered;
use crate::mirror;

/// How long a satellite has to register once linked.
const REGISTER: Duration = Duration::from_secs(10);
/// The most events mirrored in one transaction.
const BATCH: usize = 512;

/// `bound` is the machine a paired satellite paired as, the only one it may register.
pub async fn serve(
    commander: Arc<Commander>,
    link: Link,
    mut incoming: Incoming,
    hello: Hello,
    bound: Option<String>,
) -> Result<(), LinkError> {
    let first = tokio::time::timeout(REGISTER, incoming.next()).await;
    let request = match first {
        Ok(Some(Inbound::Request(request))) => request,
        Ok(Some(Inbound::Notify(_))) | Err(_) => {
            link.close("register first");
            return Err(LinkError::closed("the satellite did not register"));
        }
        Ok(None) => return Ok(()),
    };
    let registration = match request.decode::<Uplink>() {
        Ok(Uplink::Register(registration)) => registration,
        Err(error) => {
            let _ = request.fail(RpcError::new(ErrorCode::BadRequest, error.to_string()));
            link.close("register first");
            return Err(LinkError::closed("the satellite did not register"));
        }
    };
    // Trust: a paired satellite registers only as the machine it paired as.
    if let Some(bound) = bound.filter(|bound| *bound != registration.machine.0) {
        let error = RpcError::new(
            ErrorCode::Forbidden,
            format!(
                "this satellite paired as {bound}, so it can't register as {}",
                registration.machine
            ),
        );
        let _ = request.fail(error.clone());
        link.close("registered as another machine");
        return Err(LinkError::Remote(error));
    }
    let machine = registration.machine.clone();
    let log = registration.log.clone();
    let registered = match register(&commander, &link, registration, hello.name).await {
        Ok(registered) => registered,
        Err(error) => {
            let _ = request.fail(error.clone());
            link.close("registration failed");
            return Err(LinkError::Remote(error));
        }
    };
    let _ = request.reply(&Reply::Accepted);
    tracing::info!(%machine, %log, peer = %link.remote().peer, "satellite online");

    let fed = feed(&commander, &link, &mut incoming, &machine, &log, registered).await;
    link.close("the mirror stopped");
    let (gone, generation) = (machine.clone(), registered.generation);
    let offline = commander
        .with(move |inner| {
            if inner
                .links
                .get(&gone)
                .is_some_and(|(current, _)| *current == generation)
            {
                inner.links.remove(&gone);
            }
            inner.core.disconnect(&gone, &log, generation, ftll_store::now())
        })
        .await;
    match offline {
        Ok(true) => tracing::info!(%machine, "satellite offline"),
        Ok(false) => tracing::debug!(%machine, "an old link of the satellite ended"),
        Err(error) => tracing::error!(%machine, %error, "could not record the machine offline"),
    }
    fed.and(match link.error() {
        Some(error) if !closed_cleanly(&error) => Err(error),
        _ => Ok(()),
    })
}

/// Records the registration and makes this link the machine's newest, closing any older one.
async fn register(
    commander: &Commander,
    link: &Link,
    registration: Registration,
    name: String,
) -> Result<Registered, RpcError> {
    if let Err(error) = mirror::path(std::path::Path::new(""), &registration.log) {
        return Err(RpcError::new(ErrorCode::BadRequest, error.to_string()));
    }
    let link = link.clone();
    commander
        .with(move |inner: &mut Inner| {
            let machine = registration.machine.clone();
            let registered = inner.core.register(registration, name, ftll_store::now())?;
            if let Some((_, old)) = inner.links.insert(machine, (registered.generation, link)) {
                old.close("the machine linked again");
            }
            Ok::<_, crate::Error>(registered)
        })
        .await
        .map_err(|error| {
            tracing::error!(%error, "could not register a satellite");
            RpcError::new(ErrorCode::Internal, error.to_string())
        })
}

/// Subscribes to the satellite's log and mirrors it until the link ends, a newer link of the
/// machine takes over, or the mirror fails.
async fn feed(
    commander: &Commander,
    link: &Link,
    incoming: &mut Incoming,
    machine: &MachineId,
    log: &LogId,
    registered: Registered,
) -> Result<(), LinkError> {
    let Registered { generation, cursor } = registered;
    let subscription = RequestId(format!("mirror:{log}:{}", generation.0));
    let subscribe = ClientRequest {
        id: subscription.clone(),
        request: Request::SubscribeLog { after: Some(cursor) },
    };
    match link.request::<_, Reply>(&subscribe).await {
        Ok(Reply::Subscribed) => {}
        Ok(other) => {
            return Err(LinkError::closed(format!(
                "the satellite answered subscribe_log with {other:?}"
            )));
        }
        Err(error) => {
            tracing::error!(%machine, %log, %error, "could not follow the satellite's log");
            return Err(error);
        }
    }
    loop {
        let Some(first) = incoming.next().await else {
            return Ok(());
        };
        let mut batch = Vec::new();
        let mut load = None;
        take(first, &subscription, &mut batch, &mut load);
        while batch.len() < BATCH {
            match incoming.next().now_or_never() {
                Some(Some(next)) => take(next, &subscription, &mut batch, &mut load),
                _ => break,
            }
        }
        let (log, machine) = (log.clone(), machine.clone());
        let ingested = commander
            .with(move |inner| {
                if !inner.core.is_current(&machine, generation) {
                    return Err(crate::Error::Superseded);
                }
                if let Some(load) = load {
                    inner.core.set_load(&machine, load);
                }
                if !batch.is_empty() {
                    inner.core.ingest(&log, generation, batch)?;
                }
                Ok(())
            })
            .await;
        match ingested {
            Ok(()) => {}
            Err(crate::Error::Superseded) => return Ok(()),
            Err(error) => {
                tracing::error!(%error, "could not mirror the satellite's log");
                return Err(LinkError::closed(format!("mirroring failed: {error}")));
            }
        }
    }
}

/// Sorts one message from the satellite into the batch or the load, and answers any request.
fn take(
    inbound: Inbound,
    subscription: &RequestId,
    batch: &mut Vec<EventRecord>,
    load: &mut Option<ftll_protocol::machine::Load>,
) {
    match inbound {
        Inbound::Notify(payload) => notice(payload, subscription, batch, load),
        Inbound::Request(request) => {
            // Uplink requests (an agent's hub tool call, a config fetch) arrive with their units.
            let _ = request.fail(RpcError::new(
                ErrorCode::Unsupported,
                "this commander takes no requests from satellites yet",
            ));
        }
    }
}

fn notice(
    payload: Payload,
    subscription: &RequestId,
    batch: &mut Vec<EventRecord>,
    load: &mut Option<ftll_protocol::machine::Load>,
) {
    if let Ok(Notification::Stream {
        subscription: id,
        item,
    }) = payload.decode()
    {
        match item {
            StreamItem::Event(record) if id == *subscription => batch.push(record),
            other => tracing::debug!(?other, "ignored a stream item from a satellite"),
        }
        return;
    }
    match payload.decode::<UplinkNotice>() {
        Ok(UplinkNotice::Load(reported)) => *load = Some(reported),
        Err(error) => tracing::debug!(%error, "ignored a notification from a satellite"),
    }
}
