//! The same write lock covers Vault apply, local alias publication and forget.

use std::collections::BTreeSet;
use std::sync::Arc;

use ftll_backend::{CredentialOp, StoredCredential};
use ftll_opencode::watchdog::Launch;
use ftll_protocol::credential::{Endpoint, Wanted};

use super::aliases::Routes;
use super::gateway::Gateway;
use super::{Credentials, Known};

pub(super) struct Pins {
    pub gateway: Gateway,
    existing: BTreeSet<String>,
}

impl Known {
    fn eligible(&self) -> Vec<(Wanted, &Endpoint)> {
        self.pin_targets
            .iter()
            .filter_map(|(id, target)| {
                let copy = self.copies.get(id)?;
                Some((
                    Wanted {
                        id: id.clone(),
                        version: copy.version,
                        integration: copy.integration.clone(),
                        label: String::new(),
                        kind: target.kind,
                        active: false,
                        value: copy.value.clone(),
                    },
                    &target.endpoint,
                ))
            })
            .collect()
    }
}

impl Credentials {
    pub(super) async fn dispatch_routes(&self) -> Result<Arc<Routes>, ftll_protocol::RpcError> {
        let unavailable = |_| {
            ftll_protocol::RpcError::new(
                ftll_protocol::ErrorCode::Backend,
                "The local login proxy isn't ready. Check the login and try again.",
            )
        };
        let existing = if self.known.read().await.pins.is_some() {
            BTreeSet::new()
        } else {
            self.store
                .alias_models()
                .await
                .map_err(unavailable)?
                .into_iter()
                .filter_map(|m| m.split_once('/').map(|(p, _)| p.to_owned()))
                .collect()
        };
        self.open_gateway(Launch::default(), existing)
            .await
            .map(|(_, routes)| routes)
            .map_err(unavailable)
    }

    /// Start on first use, after the machine has received its in-scope logins.
    pub async fn open_gateway(
        &self,
        watchdog: Launch,
        existing: BTreeSet<String>,
    ) -> Result<(u32, Arc<Routes>), String> {
        let mut known = self.known.write().await;
        if let Some(pins) = known.pins.as_mut()
            && pins.gateway.alive()
        {
            return Ok((pins.gateway.pid(), pins.gateway.routes()));
        }
        let existing = if let Some(pins) = known.pins.take() {
            let _ = pins.gateway.stop().await;
            pins.existing
        } else {
            existing
        };
        let applier = self
            .applier
            .as_ref()
            .ok_or("This machine has no managed provider config.")?;
        let data = applier.dir().parent().ok_or("No satellite data folder.")?;
        let accounts = known.eligible();
        let bindings = accounts.iter().map(|(a, e)| (a, *e)).collect::<Vec<_>>();
        let gateway = Gateway::start(
            data.to_owned(),
            super::proxy::Binary::Bundled,
            watchdog,
            &bindings,
            &existing,
        )
        .await
        .map_err(|e| e.to_string())?;
        let stored = self.list().await?;
        let keep = self.publish_aliases(&gateway, &stored).await?;
        for stale in stored
            .iter()
            .filter(|c| c.id.starts_with("ftll-pin-") && !keep.contains(&c.id))
        {
            self.run(CredentialOp::Delete { id: stale.id.clone() }).await?;
        }
        let ready = (gateway.pid(), gateway.routes());
        known.pins = Some(Pins { gateway, existing });
        Ok(ready)
    }

    pub(super) async fn update_pins(
        &self,
        pins: &mut Pins,
        next: &Known,
        stored: &[StoredCredential],
    ) -> Result<BTreeSet<String>, String> {
        let accounts = next.eligible();
        let bindings = accounts.iter().map(|(a, e)| (a, *e)).collect::<Vec<_>>();
        pins.gateway
            .reconcile(&bindings, &pins.existing)
            .await
            .map_err(|e| e.to_string())?;
        self.publish_aliases(&pins.gateway, stored).await
    }

    async fn publish_aliases(
        &self,
        gateway: &Gateway,
        stored: &[StoredCredential],
    ) -> Result<BTreeSet<String>, String> {
        let applier = self
            .applier
            .as_ref()
            .ok_or("This machine has no managed provider config.")?;
        let providers = gateway.providers();
        let mut keep = BTreeSet::new();
        for alias in providers.keys() {
            let op = gateway.credential(alias).ok_or("The login changed.")?;
            let CredentialOp::Create {
                ref id, ref value, ..
            } = op
            else {
                return Err("Missing alias credential.".into());
            };
            if let Some(old) = stored.iter().find(|c| {
                c.integration == *alias && c.id.starts_with("ftll-pin-") && c.active && c.value == *value
            }) {
                keep.insert(old.id.clone());
            } else {
                keep.insert(id.clone());
                self.run(op).await?;
            }
        }
        applier.set_aliases(providers).await.map_err(|e| e.message)?;
        // OpenCode reloads its file asynchronously. A retry immediately
        // after restoring a login must see the new provider.
        let expected = gateway.routes().catalog();
        tokio::time::timeout(std::time::Duration::from_secs(30), async {
            let mut tick = tokio::time::interval(std::time::Duration::from_millis(100));
            loop {
                tick.tick().await;
                if self.store.alias_models().await? == expected {
                    return Ok(keep);
                }
            }
        })
        .await
        .map_err(|_| "OpenCode did not load the thread logins.")?
    }
}

impl<B: ftll_backend::Backend> crate::Orchestrator<B> {
    /// Stop only the runs using these aliases. Both the terminal event and
    /// OpenCode's interrupt are conditional on the captured run ID.
    pub(super) async fn revoke_logins(&self, aliases: BTreeSet<String>) {
        let runs = self
            .with(move |inner, _| {
                let mut runs = Vec::new();
                for (thread, active) in &inner.active {
                    let Some(stored) = inner.store.thread(thread).ok().flatten() else {
                        continue;
                    };
                    if stored
                        .login
                        .pin
                        .is_some_and(|pin| aliases.contains(&super::aliases::alias(&pin.account)))
                    {
                        let waiting = inner.waiting.get(thread).into_iter().flatten();
                        for run in waiting.chain(std::iter::once(active)) {
                            runs.push((thread.clone(), run.clone()));
                        }
                    }
                }
                runs
            })
            .await;
        for (thread, run) in runs {
            self.fail_run(thread.clone(), run.clone(), super::LOGIN_GONE.into())
                .await;
            if let (Ok(backend), Ok(session)) = (self.backend(), self.session(&thread).await)
                && backend.interrupt(&session, &run).await.is_err()
            {
                tracing::warn!(%thread, "could not interrupt the revoked login's run");
            }
        }
    }
}
