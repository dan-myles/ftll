//! Pushing config to a satellite: one task per satellite link, for as long as it is the machine's
//! newest.
//!
//! On link-up, and after every change, the task works out the machine's bundle. If the machine
//! already runs that hash (and no sync asked to rewrite it), nothing goes. Otherwise it sends
//! `config.apply` and records the answer: `config.applied` with what the satellite took, or
//! `config.apply_failed` with its error. A failed hash isn't sent again on the same link until
//! something changes or a sync asks; a link that drops mid-apply is retried on the next link,
//! where the satellite's answer for a hash it already applied is immediate.

use std::sync::Arc;
use std::time::Duration;

use ftll_link::{Link, LinkError};
use ftll_protocol::config::{self, Rev, Took};
use ftll_protocol::{ClientRequest, Command, Event, MachineId, Reply, Request, RequestId, RpcError};

use super::{plan, store};
use crate::Commander;
use crate::core::Generation;
use crate::push::{Push, Pushed};

/// How long a satellite may take to apply: fetching skill files, writing them, restarting
/// OpenCode when idle.
pub const APPLY_WAIT: Duration = Duration::from_secs(10 * 60);

enum Outcome {
    /// Applied, or nothing to send.
    Done,
    /// The satellite refused this hash.
    Failed(String),
    /// Couldn't be sent or answered; try again later on this link.
    Retry,
    /// The link is gone or no longer the machine's newest.
    Gone,
}

/// Keeps `machine` on its bundle while `link` (of `generation`) is its newest.
pub async fn follow(commander: Arc<Commander>, machine: MachineId, link: Link, generation: Generation) {
    let changes = commander.loadouts().subscribe();
    let bundle = Bundle { failed: None };
    crate::push::follow(commander, machine, link, generation, changes, bundle).await;
}

/// The bundle push, and the hash the satellite last refused on this link.
struct Bundle {
    failed: Option<String>,
}

impl Push for Bundle {
    fn changed(&mut self) {
        // Something changed: a hash that failed may work now.
        self.failed = None;
    }

    async fn push(
        &mut self,
        commander: &Arc<Commander>,
        machine: &MachineId,
        link: &Link,
        generation: Generation,
    ) -> Pushed {
        match push(commander, machine, link, generation, self.failed.as_deref()).await {
            Outcome::Done => Pushed::Done,
            Outcome::Failed(hash) => {
                self.failed = Some(hash);
                Pushed::Done
            }
            Outcome::Retry => Pushed::Retry,
            Outcome::Gone => Pushed::Gone,
        }
    }
}

async fn push(
    commander: &Arc<Commander>,
    machine: &MachineId,
    link: &Link,
    generation: Generation,
    failed: Option<&str>,
) -> Outcome {
    let force = commander.loadouts().take_force(machine);
    let wanted = machine.clone();
    let planned = commander
        .read(move |core| {
            let plan = plan(core, &wanted)?;
            let applied = store::applied(core.conn())
                .map_err(RpcError::internal)?
                .remove(&wanted)
                .unwrap_or_default();
            Ok::<_, RpcError>((plan, applied))
        })
        .await;
    let (plan, applied) = match planned {
        Ok(planned) => planned,
        Err(error) => {
            tracing::error!(%machine, %error, "could not work out a machine's config");
            return Outcome::Retry;
        }
    };
    let waiting = matches!(applied.took, Some(Took::RestartWaiting { .. }));
    if !force && !waiting && applied.hash.as_deref() == Some(plan.hash.as_str()) {
        return Outcome::Done;
    }
    if !force && failed == Some(plan.hash.as_str()) {
        return Outcome::Failed(plan.hash);
    }
    let wanted = machine.clone();
    let (rev, hash) = (plan.rev, plan.hash.clone());
    let bundle = match commander
        .read(move |core| {
            if !core.is_current(&wanted, generation)
                || store::rev(core.conn()).map_err(RpcError::internal)? != plan.rev
            {
                return Err(RpcError::new(
                    ftll_protocol::ErrorCode::Conflict,
                    "The loadout changed before delivery.",
                ));
            }
            plan.bundle(core, &wanted, force)
        })
        .await
    {
        Ok(bundle) => bundle,
        Err(error) => {
            record_failure(commander, machine, rev, &hash, &error.message).await;
            return Outcome::Failed(hash);
        }
    };
    let (rev, hash) = (bundle.rev, bundle.hash.clone());
    let id = RequestId(format!(
        "config:{machine}:{}:{}",
        &hash[..16.min(hash.len())],
        ftll_store::now()
    ));
    tracing::info!(%machine, %rev, hash = %&hash[..12.min(hash.len())], items = bundle.items.len(), "pushing config");
    let request = ClientRequest::new(
        id,
        Request::Command(Command::Config(config::Command::Apply { bundle })),
    );
    match link.request_within::<_, Reply>(&request, APPLY_WAIT).await {
        Ok(Reply::Config(config::Reply::Applied {
            rev,
            hash,
            took,
            deadbolt,
        })) => {
            tracing::info!(%machine, %rev, ?took, "config applied");
            record_applied(commander, machine, rev, &hash, took, Some(deadbolt)).await;
            Outcome::Done
        }
        Ok(other) => {
            let error = format!("the satellite answered config.apply with {other:?}");
            record_failure(commander, machine, rev, &hash, &error).await;
            Outcome::Failed(hash)
        }
        Err(LinkError::Remote(error)) => {
            tracing::warn!(%machine, %error, "the satellite could not apply its config");
            record_failure(commander, machine, rev, &hash, &error.message).await;
            Outcome::Failed(hash)
        }
        Err(LinkError::TooLarge { size, limit }) => {
            let error = format!(
                "this machine's config is {size} bytes, over its link's {limit}-byte limit; move large rules or prompts \
                 into skills, whose files travel separately"
            );
            record_failure(commander, machine, rev, &hash, &error).await;
            Outcome::Failed(hash)
        }
        Err(error) if link.is_closed() => {
            tracing::debug!(%machine, %error, "the link went while applying config");
            Outcome::Gone
        }
        Err(error) => {
            tracing::warn!(%machine, %error, "config.apply got no answer; trying again");
            Outcome::Retry
        }
    }
}

/// Records that `machine` runs `hash`, unless that is already recorded. `deadbolt` is `None` to
/// keep the deadbolt note recorded before.
pub async fn record_applied(
    commander: &Commander,
    machine: &MachineId,
    rev: Rev,
    hash: &str,
    took: Took,
    deadbolt: Option<Option<String>>,
) {
    let (machine, hash) = (machine.clone(), hash.to_owned());
    let recorded = commander
        .with(move |inner| {
            let core = &mut inner.core;
            let known = store::applied(core.conn())?.remove(&machine).unwrap_or_default();
            let note = deadbolt.clone().unwrap_or_else(|| known.deadbolt.clone());
            if known.hash.as_deref() == Some(hash.as_str())
                && known.rev == Some(rev)
                && known.took.as_ref() == Some(&took)
                && known.error.is_none()
                && known.deadbolt == note
            {
                return Ok(());
            }
            let now = ftll_store::now();
            let event = Event::Config(config::Event::Applied {
                machine: machine.clone(),
                rev,
                hash: hash.clone(),
                took: took.clone(),
                deadbolt: note.clone(),
            });
            core.write(vec![event], |tx| {
                store::record_applied(tx, &machine, rev, &hash, &took, Some(note.as_deref()), now)
            })?;
            Ok::<_, crate::Error>(())
        })
        .await;
    if let Err(error) = recorded {
        tracing::error!(%error, "could not record a machine's applied config");
    }
}

async fn record_failure(commander: &Commander, machine: &MachineId, rev: Rev, hash: &str, error: &str) {
    let (machine, hash, error) = (machine.clone(), hash.to_owned(), error.to_owned());
    let recorded = commander
        .with(move |inner| {
            let core = &mut inner.core;
            let known = store::applied(core.conn())?.remove(&machine).unwrap_or_default();
            if known.error_hash.as_deref() == Some(hash.as_str())
                && known.error.as_deref() == Some(error.as_str())
            {
                return Ok(());
            }
            let now = ftll_store::now();
            let event = Event::Config(config::Event::ApplyFailed {
                machine: machine.clone(),
                rev,
                hash: hash.clone(),
                error: error.clone(),
            });
            core.write(vec![event], |tx| {
                store::record_failure(tx, &machine, &hash, &error, now)
            })?;
            Ok::<_, crate::Error>(())
        })
        .await;
    if let Err(error) = recorded {
        tracing::error!(%error, "could not record a machine's config failure");
    }
}
