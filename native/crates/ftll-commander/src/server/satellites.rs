//! A satellite's link to the commander.
//!
//! 1. The satellite registers ([`Uplink::Register`]). The commander makes this link the
//!    machine's newest, closing any older one, records the machine online, and opens a mirror for
//!    a log it hasn't seen.
//! 2. The commander subscribes to the satellite's log after its mirror's cursor.
//! 3. Events arrive in order and are mirrored in batches: whatever has arrived by the time the
//!    previous batch is written goes in the next one, so a burst costs one transaction and a lone
//!    delta adds one write. Heartbeats update the machine's load.
//! 4. Commands queued for the machine while it was away go now, in order ([`router::deliver`]).
//! 5. Live items it streams for a client's thread (git status) are passed to that client's relay.
//! 6. When the link ends, the machine goes offline, unless a newer link has taken over.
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

use super::{Commander, Inner, Relays, closed_cleanly, lock, router};
use crate::core::Registered;
use crate::mirror;

/// How long a satellite has to register once linked.
const REGISTER: Duration = Duration::from_secs(10);
/// The most incoming messages handled in one turn, including non-event notices.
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
        Ok(
            Uplink::RepoCreate { .. }
            | Uplink::RepoReviewRead { .. }
            | Uplink::RepoIssueRead { .. }
            | Uplink::RepoPullRead { .. }
            | Uplink::RepoFetch { .. }
            | Uplink::RepoForge
            | Uplink::Publish(_)
            | Uplink::ToolCall(_)
            | Uplink::BuildSecrets { .. }
            | Uplink::Reach
            | Uplink::ConfigBlob { .. }
            | Uplink::ExecutorMcp(_)
            | Uplink::HubContext { .. }
            // BYOK (K1)
            | Uplink::Credential(_)
            // Artifacts (H5)
            | Uplink::ArtifactBlob { .. },
        ) => {
            let _ = request.fail(RpcError::new(ErrorCode::BadRequest, "register first"));
            link.close("register first");
            return Err(LinkError::closed("the satellite did not register"));
        }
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
    let relays = commander
        .linked(&machine)
        .filter(|linked| linked.generation == registered.generation)
        .map(|linked| linked.relays)
        .unwrap_or_default();
    tokio::spawn(router::deliver(commander.clone(), machine.clone()));
    // Loadouts: the machine's config, now and after every change, while this link is its newest.
    tokio::spawn(crate::loadout::push::follow(
        commander.clone(),
        machine.clone(),
        link.clone(),
        registered.generation,
    ));
    // BYOK (K1): the machine's accounts, now and after every change, while this link is newest.
    tokio::spawn(crate::credentials::push::follow(
        commander.clone(),
        machine.clone(),
        link.clone(),
        registered.generation,
    ));

    let fed = feed(
        &commander,
        &link,
        &mut incoming,
        &machine,
        &log,
        registered,
        &relays,
    )
    .await;
    // Recovery: the link goes, and is closed, in the same turn of the core that records the
    // machine offline, as `register` adds it in the turn that records it online. Closed or removed
    // before that turn, a reader of the registry could see the machine online with no link to
    // route to.
    let (gone, generation, unlinking, closing) = (
        machine.clone(),
        registered.generation,
        commander.clone(),
        link.clone(),
    );
    let offline = commander
        .with(move |inner| {
            let offline = inner.core.disconnect(&gone, &log, generation, ftll_store::now());
            closing.close("the mirror stopped");
            unlinking.remove_link(&gone, generation);
            offline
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

/// Records the registration, which makes this link the machine's newest in the core.
/// Recovery (from F1): the link is added in the same turn of the core as the registration, so
/// whatever sees the machine online (placement reads the registry, a client the `machine.online`
/// event, both through the core) finds its link too.
async fn register(
    commander: &Arc<Commander>,
    link: &Link,
    registration: Registration,
    name: String,
) -> Result<Registered, RpcError> {
    if let Err(error) = mirror::path(std::path::Path::new(""), &registration.log) {
        return Err(RpcError::new(ErrorCode::BadRequest, error.to_string()));
    }
    let (machine, runs) = (registration.machine.clone(), registration.load.running_runs);
    let (backend, labels) = (registration.backend.clone(), registration.labels.clone());
    // Fleet roles (F1): what its pairing granted, narrowed by what it joined for.
    let granted = commander.trust().fleet_of(registration.machine.as_str());
    let duties = ftll_protocol::fleet::settle(granted.as_deref(), registration.fleet.as_deref());
    let (linking, link) = (commander.clone(), link.clone());
    let (registered, roled) = commander
        .with(move |inner: &mut Inner| {
            let machine = registration.machine.clone();
            // Before it is online: placement never sees it without the roles it joined with.
            let roled = match &duties {
                Some(duties) => {
                    crate::settings::apply_duties(&mut inner.core, &machine, duties, &registration.labels)?
                }
                None => false,
            };
            let registered = inner.core.register(registration, name, ftll_store::now())?;
            linking.add_link(&machine, registered.generation, link);
            Ok::<_, crate::Error>((registered, roled))
        })
        .await
        .map_err(|error| {
            tracing::error!(%error, "could not register a satellite");
            RpcError::new(ErrorCode::Internal, error.to_string())
        })?;
    // Fleet UI: its first sample and its backend, once this link is the machine's newest, so an
    // older link's notice can't come after and put back what this one replaced.
    if let Some(health) = backend {
        commander.fleet().backend(&machine, health);
    }
    // Build hosts and device mirrors (F1)
    commander.fleet().labels(&machine, labels);
    commander.fleet().load(&machine, runs, ftll_store::now());
    if roled {
        commander.loadouts().changed();
        commander.fleet().touch();
    }
    Ok(registered)
}

/// Subscribes to the satellite's log and mirrors it until the link ends, a newer link of the
/// machine takes over, or the mirror fails.
async fn feed(
    commander: &Arc<Commander>,
    link: &Link,
    incoming: &mut Incoming,
    machine: &MachineId,
    log: &LogId,
    registered: Registered,
    relays: &Relays,
) -> Result<(), LinkError> {
    let Registered {
        generation,
        cursor,
        at,
        diverged,
    } = registered;
    let subscription = RequestId(format!("mirror:{log}:{}", generation.0));
    let subscribe = ClientRequest::new(
        subscription.clone(),
        Request::SubscribeLog {
            after: Some(cursor),
            at,
        },
    );
    // Recovery: a machine whose history went backwards stays linked (its tools, load and relays
    // go on), but nothing is mirrored until the user has it re-mirrored.
    if diverged {
        tracing::warn!(%machine, %log, "the machine's history went backwards; not mirroring it until it is re-mirrored");
    } else {
        match link.request::<_, Reply>(&subscribe).await {
            Ok(Reply::Subscribed) => {}
            Ok(other) => {
                return Err(LinkError::closed(format!(
                    "the satellite answered subscribe_log with {other:?}"
                )));
            }
            Err(LinkError::Remote(error)) if error.code == ErrorCode::Conflict => {
                tracing::error!(%machine, %log, reason = %error.message, "the machine's history went backwards");
                let (machine, log) = (machine.clone(), log.clone());
                commander
                    .with(move |inner| {
                        inner
                            .core
                            .diverge(&machine, &log, generation, error.message, ftll_store::now())
                    })
                    .await
                    .map_err(|error| {
                        LinkError::closed(format!("could not record the divergence: {error}"))
                    })?;
                // Fleet UI: the Machines screen shows it at once.
                commander.fleet().touch();
            }
            Err(error) => {
                tracing::error!(%machine, %log, %error, "could not follow the satellite's log");
                return Err(error);
            }
        }
    }
    loop {
        let Some(first) = incoming.next().await else {
            return Ok(());
        };
        let mut batch = Vec::new();
        let mut load = None;
        let mut feeding = Feeding {
            generation,
            commander,
            machine,
            subscription: &subscription,
            relays,
            batch: &mut batch,
            load: &mut load,
        };
        feeding.take(first);
        // Polling next() once per record can spend Tokio's cooperative budget
        // before the queue is empty, splitting a backlog into small commits.
        for next in incoming.ready(BATCH - 1) {
            feeding.take(next);
        }
        if batch.is_empty() && load.is_none() {
            // Even a continuous stream of relay notices must yield between batches.
            tokio::task::yield_now().await;
            continue;
        }
        let fresh = !batch.is_empty();
        let (log, linked) = (log.clone(), machine.clone());
        let ingested = commander
            .with(move |inner| {
                if !inner.core.is_current(&linked, generation) {
                    return Err(crate::Error::Superseded);
                }
                if let Some(load) = load {
                    inner.core.set_load(&linked, load);
                }
                if !batch.is_empty() {
                    inner.core.ingest(&log, generation, batch)?;
                }
                Ok(())
            })
            .await;
        // Fleet UI: the meter's sample, once the registry took it.
        if let (Ok(()), Some(load)) = (&ingested, load) {
            commander
                .fleet()
                .load(machine, load.running_runs, ftll_store::now());
        }
        match ingested {
            Ok(()) if fresh => commander.mirrored(),
            Ok(()) => {}
            Err(crate::Error::Superseded) => return Ok(()),
            Err(error) => {
                tracing::error!(%error, "could not mirror the satellite's log");
                return Err(LinkError::closed(format!("mirroring failed: {error}")));
            }
        }
    }
}

/// What one turn of the feed collects.
struct Feeding<'a> {
    generation: crate::core::Generation,
    commander: &'a Arc<Commander>,
    machine: &'a MachineId,
    subscription: &'a RequestId,
    relays: &'a Relays,
    batch: &'a mut Vec<EventRecord>,
    load: &'a mut Option<ftll_protocol::machine::Load>,
}

impl Feeding<'_> {
    /// Sorts one message from the satellite into the batch or the load, and answers any request.
    fn take(&mut self, inbound: Inbound) {
        match inbound {
            Inbound::Notify(payload) => self.notice(payload),
            Inbound::Request(request) => uplink(self.commander, self.machine, self.generation, request),
        }
    }

    fn notice(&mut self, payload: Payload) {
        // Most notifications are log events. Trying UplinkNotice first makes serde buffer
        // the entire event while looking for a top-level "notice" field that isn't there.
        if let Ok(Notification::Stream { subscription, item }) = payload.decode() {
            match item {
                StreamItem::Event(record) if subscription == *self.subscription => self.batch.push(record),
                // A live item for a client's relay ([`super::subscriptions`]).
                item => match lock(self.relays).get(&subscription) {
                    Some(relay) => {
                        let _ = relay.send(item);
                    }
                    None => tracing::debug!(%subscription, "a stream item for no relay"),
                },
            }
            return;
        }

        // The machine as it is now comes from its newest link only: an older one still draining
        // would put back what the newer one replaced.
        let current = || {
            self.commander
                .linked(self.machine)
                .is_some_and(|linked| linked.generation == self.generation)
        };
        match payload.decode::<UplinkNotice>() {
            Ok(UplinkNotice::Load(reported)) => *self.load = Some(reported),
            Ok(UplinkNotice::Backend(health)) if current() => {
                self.commander.fleet().backend(self.machine, health)
            }
            // Build hosts and device mirrors (F1)
            Ok(UplinkNotice::Labels { labels }) if current() => {
                self.commander.fleet().labels(self.machine, labels)
            }
            // Baku (B1)
            Ok(UplinkNotice::Tools { tools }) if current() => {
                self.commander.fleet().tools(self.machine, tools)
            }
            Ok(UplinkNotice::Backend(_) | UplinkNotice::Labels { .. } | UplinkNotice::Tools { .. }) => {
                tracing::debug!(machine = %self.machine, "ignored an older link's notice");
            }
            // A bundle that waited for OpenCode to go idle has now been taken.
            Ok(UplinkNotice::ConfigApplied { rev, hash, took }) => {
                let (commander, machine) = (self.commander.clone(), self.machine.clone());
                tokio::spawn(async move {
                    crate::loadout::push::record_applied(&commander, &machine, rev, &hash, took, None).await;
                    commander.fleet().touch();
                });
            }
            Err(error) => tracing::debug!(%error, "ignored a notification from a satellite"),
        }
    }
}

/// A request the satellite sent up its link: an agent's tool call, run on a task of its own so the
/// feed never waits on it. The machine is the link's, never the request's.
fn uplink(
    commander: &Arc<Commander>,
    machine: &MachineId,
    generation: crate::core::Generation,
    request: ftll_link::IncomingRequest,
) {
    match request.decode::<Uplink>() {
        Ok(
            Uplink::RepoCreate { .. }
            | Uplink::RepoReviewRead { .. }
            | Uplink::RepoIssueRead { .. }
            | Uplink::RepoPullRead { .. }
            | Uplink::RepoFetch { .. }
            | Uplink::RepoForge
            | Uplink::Publish(_),
        ) if commander
            .linked(machine)
            .is_none_or(|current| current.generation != generation) =>
        {
            let _ = request.fail(RpcError::new(ErrorCode::Forbidden, "This link was replaced."));
        }
        Ok(Uplink::RepoReviewRead { project, read }) => {
            let (commander, machine) = (commander.clone(), machine.clone());
            tokio::spawn(async move {
                let result = async {
                    let (key, _) = crate::repos::checkout(&commander, &machine, project).await?;
                    crate::repos::review::read(&commander.repos().github, &key, read).await
                }
                .await;
                let _ = match result {
                    Ok(data) => request.reply(&data),
                    Err(error) => request.fail(error),
                };
            });
        }
        Ok(Uplink::RepoIssueRead { thread, number }) => {
            let (commander, machine) = (commander.clone(), machine.clone());
            tokio::spawn(async move {
                let result = async {
                    let owner = machine.clone();
                    let project = commander
                        .read(move |core| {
                            crate::hub::mirrored(core, &thread)
                                .filter(|t| t.machine.as_ref() == Some(&owner))
                                .map(|t| t.project)
                        })
                        .await
                        .ok_or_else(|| {
                            RpcError::new(ErrorCode::Forbidden, "No such thread on this machine")
                        })?;
                    let (key, _) = crate::repos::checkout(&commander, &machine, project).await?;
                    crate::repos::issues::link(&commander.repos().github, &key, number).await
                }
                .await;
                let _ = match result {
                    Ok(issue) => request.reply(&issue),
                    Err(error) => request.fail(error),
                };
            });
        }
        Ok(Uplink::RepoPullRead {
            project,
            selector,
            fresh,
        }) => {
            let (commander, machine) = (commander.clone(), machine.clone());
            tokio::spawn(async move {
                let result = async {
                    let (key, _) = crate::repos::checkout(&commander, &machine, project).await?;
                    crate::repos::pulls::read(&commander.repos().github, &key, &selector, fresh).await
                }
                .await;
                let _ = match result {
                    Ok(read) => request.reply(&read),
                    Err(error) => request.fail(error),
                };
            });
        }
        Ok(Uplink::RepoFetch {
            project,
            reference,
            refresh,
        }) => {
            let (commander, machine) = (commander.clone(), machine.clone());
            tokio::spawn(async move {
                let _ = match crate::repos::carry::fetch(&commander, &machine, project, reference, refresh)
                    .await
                {
                    Ok(oid) => request.reply(&oid),
                    Err(error) => request.fail(error),
                };
            });
        }
        Ok(Uplink::RepoForge) => {
            let commander = commander.clone();
            tokio::spawn(async move {
                use ftll_protocol::git::Forge;
                let forge = if commander.repos().github.token().await.is_some() {
                    Forge::Ready { login: None }
                } else {
                    Forge::CommanderSignedOut
                };
                let _ = request.reply(&Reply::Forge { forge });
            });
        }
        Ok(Uplink::RepoCreate {
            request: id,
            project,
            step,
        }) => {
            let (commander, machine) = (commander.clone(), machine.clone());
            tokio::spawn(async move {
                let _ = match crate::repos::create::run(&commander, &machine, id, project, step).await {
                    Ok(key) => request.reply(&key),
                    Err(error) => request.fail(error),
                };
            });
        }
        Ok(Uplink::Publish(step)) => {
            let (commander, machine) = (commander.clone(), machine.clone());
            tokio::spawn(async move {
                let _ = match crate::repos::publish::run(&commander, &machine, step).await {
                    Ok(reply) => request.reply(&reply),
                    Err(error) => request.fail(error),
                };
            });
        }
        Ok(Uplink::BuildSecrets { build }) => {
            let (commander, machine) = (commander.clone(), machine.clone());
            tokio::spawn(async move {
                let env = commander
                    .read(move |core| {
                        if !core.is_current(&machine, generation) {
                            return Err(ftll_protocol::RpcError::new(
                                ftll_protocol::ErrorCode::Forbidden,
                                "This link was replaced.",
                            ));
                        }
                        crate::secrets::delivery::build(core, &machine, &build)
                    })
                    .await;
                let _ = match env {
                    Ok(env) => request.reply(&env),
                    Err(error) => request.fail(error),
                };
            });
        }
        Ok(Uplink::ToolCall(call)) => {
            let (commander, machine) = (commander.clone(), machine.clone());
            tokio::spawn(async move {
                let result = crate::tools::Tools::call(&commander, &machine, call).await;
                let _ = request.reply(&Reply::ToolResult { result });
            });
        }
        Ok(Uplink::Reach) => {
            let target = commander
                .trust()
                .iroh_advertised()
                .map(|(target, _)| target.to_string());
            let _ = request.reply(&Reply::Reach { target });
        }
        Ok(Uplink::Register(_)) => {
            let _ = request.fail(RpcError::new(
                ErrorCode::Conflict,
                "this link is already registered",
            ));
        }
        // Loadouts: a skill file the pushed bundle names. Only blobs some loadout names are served.
        Ok(Uplink::ConfigBlob { blob }) => {
            let commander = commander.clone();
            tokio::spawn(async move {
                let wanted = blob.clone();
                // Self-update (U6): the commander's own binary is any satellite's to fetch.
                let named = if crate::update::serves(&wanted) {
                    Ok(true)
                } else {
                    commander
                        .read(move |core| crate::loadout::names_blob(core, &wanted))
                        .await
                };
                match named {
                    Ok(true) => {
                        let link = request.link().clone();
                        commander.loadouts().blobs().get(request, link, blob);
                    }
                    Ok(false) => {
                        let _ = request.fail(RpcError::new(
                            ErrorCode::NotFound,
                            format!("no loadout names the blob {blob}"),
                        ));
                    }
                    Err(error) => {
                        let _ = request.fail(RpcError::new(ErrorCode::Internal, error.to_string()));
                    }
                }
            });
        }
        // Executor: an agent harness's request to the `executor` server, through the tunnel.
        Ok(Uplink::ExecutorMcp(mcp)) => {
            let (commander, machine) = (commander.clone(), machine.clone());
            tokio::spawn(async move {
                let link = request.link().clone();
                let response = crate::executor::proxy::forward(&commander, &machine, &link, mcp).await;
                let _ = request.reply(&Reply::ExecutorMcp { response });
            });
        }
        // Hub core: a thread's hub context, only for a thread of the machine whose link asks.
        Ok(Uplink::HubContext { thread }) => {
            let (commander, machine) = (commander.clone(), machine.clone());
            tokio::spawn(async move {
                let answer = commander
                    .read(move |core| crate::hub::context::context(core, &machine, &thread))
                    .await;
                let _ = match answer {
                    Ok(context) => request.reply(&Reply::HubContext { context }),
                    Err(error) => request.fail(RpcError::new(ErrorCode::Internal, error.to_string())),
                };
            });
        }
        // BYOK (K1): a login this machine hands up, refreshed or broken. The machine is the link's.
        Ok(Uplink::Credential(uplink)) => {
            let (commander, machine) = (commander.clone(), machine.clone());
            tokio::spawn(async move {
                let answer = crate::credentials::uplink(&commander, &machine, uplink).await;
                let _ = match answer {
                    Ok(reply) => request.reply(&reply),
                    Err(error) => request.fail(error),
                };
            });
        }
        // Artifacts (H5): a file an agent here publishes, up to the upload limit.
        Ok(Uplink::ArtifactBlob { blob, size, ticket }) => {
            if size > ftll_protocol::hub::artifact::MAX_UPLOAD {
                let _ = request.fail(RpcError::new(
                    ErrorCode::BadRequest,
                    format!(
                        "an artifact upload is at most {} bytes",
                        ftll_protocol::hub::artifact::MAX_UPLOAD
                    ),
                ));
                return;
            }
            let link = request.link().clone();
            commander
                .loadouts()
                .blobs()
                .put(request, link, blob, size, ticket);
        }
        Err(error) => {
            let _ = request.fail(RpcError::new(ErrorCode::BadRequest, error.to_string()));
        }
    }
}

#[cfg(test)]
mod tests;
