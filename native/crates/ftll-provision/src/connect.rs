//! Connecting a provider: the user pastes a scoped key, FTLL checks it with the cheapest read-only
//! call, then keeps it in the vault and only its reference in the ledger.
//!
//! - **Connect** validates first and stores only a key that works.
//! - **Replace** validates the new key, then swaps it in the vault in one step; automation keeps
//!   running on the old key until the swap.
//! - **Disconnect** removes the key from the vault and the reference from the ledger, and stops
//!   automation. It never deletes a VM: it says how many FTLL-owned machines remain.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use crate::boat::KeySource;
use crate::ledger::{Connected, Intent, Ledger, LedgerError};
use crate::provider::{MachineProvider, ProviderError};
use crate::secret::{Metadata, SecretError, SecretName, SecretRef, SecretStore, SecretValue};

/// The vault name of the Boat key.
pub const BOAT_KEY: &str = "provider/boat/api-key";

/// Makes a provider that uses `key` for its calls.
pub type MakeProvider = Arc<dyn Fn(KeySource) -> Arc<dyn MachineProvider> + Send + Sync>;

#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error(
        "Boat refused the key: {0}. Check you pasted all of it and that it hasn't expired or been revoked."
    )]
    Refused(String),
    #[error(
        "The key works but lacks an action FTLL needs: {0}. Create a key with the actions in docs/BOAT.md."
    )]
    Scope(String),
    #[error("Boat didn't answer: {0}. Try again.")]
    Unreachable(String),
    #[error("{0}")]
    Vault(#[from] SecretError),
    #[error(transparent)]
    Ledger(#[from] LedgerError),
    #[error("That doesn't look like a Boat API key: they start with boat_.")]
    Malformed,
    #[error("Boat isn't connected.")]
    NotConnected,
}

/// What a disconnect left behind.
#[derive(Debug, Clone)]
pub struct Disconnected {
    /// FTLL-owned machines still at the provider: stopped, running or failed.
    pub remaining: Vec<Intent>,
}

impl Disconnected {
    pub fn message(&self) -> String {
        match self.remaining.len() {
            0 => "Boat is disconnected. No FTLL machines remain at Boat.".into(),
            n => format!(
                "Boat is disconnected. {n} FTLL machine{s} remain{verb} at Boat and keep{verb} running or billing as before: \
                 manage {them} at boat.dev (they carry the label ftll.commander), or connect again to manage {them} here.",
                s = if n == 1 { "" } else { "s" },
                verb = if n == 1 { "s" } else { "" },
                them = if n == 1 { "it" } else { "them" },
            ),
        }
    }
}

pub struct Connector {
    pub provider: &'static str,
    pub store: Arc<dyn SecretStore>,
    pub ledger: Arc<Mutex<Ledger>>,
    pub make: MakeProvider,
    pub clock: crate::drive::Clock,
}

async fn blocking<T: Send + 'static>(
    call: impl FnOnce() -> Result<T, SecretError> + Send + 'static,
) -> Result<T, SecretError> {
    tokio::task::spawn_blocking(call).await.unwrap_or_else(|e| {
        Err(SecretError::Failed {
            reason: e.to_string(),
        })
    })
}

impl Connector {
    fn ledger(&self) -> std::sync::MutexGuard<'_, Ledger> {
        self.ledger.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The provider on the connected key, or `None` when it isn't connected.
    pub fn provider(&self) -> Result<Option<Arc<dyn MachineProvider>>, LedgerError> {
        Ok(self.ledger().connected(self.provider)?.map(|connected| {
            (self.make)(KeySource::Stored {
                store: self.store.clone(),
                reference: connected.secret,
            })
        }))
    }

    /// Connects, or replaces the connected key. The key is checked before anything is stored.
    pub async fn connect(&self, key: SecretValue) -> Result<Connected, ConnectError> {
        let trimmed = SecretValue::new(key.expose().trim());
        drop(key);
        if !(trimmed.expose().starts_with("boat_") || trimmed.expose().starts_with("box_"))
            || trimmed.expose().len() < 12
            || trimmed
                .expose()
                .bytes()
                .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
        {
            return Err(ConnectError::Malformed);
        }
        let candidate = Arc::new(trimmed);
        let info = (self.make)(KeySource::Candidate(candidate.clone()))
            .validate()
            .await
            .map_err(|error| match error {
                ProviderError::Unauthorized(said) => ConnectError::Refused(said),
                ProviderError::Forbidden(said) => ConnectError::Scope(said),
                other => ConnectError::Unreachable(other.to_string()),
            })?;

        let existing = self.ledger().connected(self.provider)?;
        let store = self.store.clone();
        let name = SecretName::new(BOAT_KEY)?;
        let reference = blocking(move || {
            let value = SecretValue::new(candidate.expose());
            match existing {
                Some(connected) => store.rotate(&connected.secret, &value),
                None => match store.put(&name, &value, metadata()) {
                    // Left by a connect that crashed before its row was written: replace it.
                    Err(SecretError::Exists { .. }) => store.rotate(
                        &SecretRef {
                            scheme: store.scheme(),
                            name,
                            version: 1,
                            metadata: metadata(),
                        },
                        &value,
                    ),
                    other => other,
                },
            }
        })
        .await?;
        let connected = Connected {
            secret: reference,
            account: info.account,
            scope: info.scope,
            connected_at: (self.clock)(),
        };
        self.ledger().set_connected(self.provider, &connected)?;
        Ok(connected)
    }

    /// Removes the key and the reference. Never deletes a machine.
    pub async fn disconnect(&self) -> Result<Disconnected, ConnectError> {
        let connected = self.ledger().connected(self.provider)?;
        if let Some(connected) = connected {
            let store = self.store.clone();
            // A locked vault fails here, closed: the key stays connected and the user is told.
            blocking(move || store.delete(&connected.secret)).await?;
        }
        let mut ledger = self.ledger();
        ledger.clear_connected(self.provider)?;
        let remaining = ledger
            .live()?
            .into_iter()
            .filter(|intent| intent.provider == self.provider)
            .collect();
        Ok(Disconnected { remaining })
    }
}

fn metadata() -> Metadata {
    Metadata {
        label: "Boat API key".into(),
        owner: "provision".into(),
        ..Metadata::default()
    }
}

/// The non-secret facts about the connection, for Settings.
pub fn summary(connected: &Connected) -> BTreeMap<&'static str, String> {
    let mut out = BTreeMap::new();
    out.insert(
        "reference",
        format!("{:?}:{}", connected.secret.scheme, connected.secret.name.as_str()),
    );
    if let Some(account) = &connected.account {
        out.insert("account", account.clone());
    }
    out.insert(
        "scope",
        connected.scope.clone().unwrap_or_else(|| {
            "not reported (Boat shows a key's scope only to keys with account.read)".into()
        }),
    );
    out
}

/// The provider on whatever key is connected at the moment of each call: a replace takes effect
/// at once, and after a disconnect every call fails with "not connected" before reaching the
/// provider.
pub struct LiveProvider {
    pub connector: Arc<Connector>,
}

impl LiveProvider {
    fn current(&self) -> Result<Arc<dyn MachineProvider>, ProviderError> {
        match self.connector.provider() {
            Ok(Some(provider)) => Ok(provider),
            Ok(None) => Err(ProviderError::Vault(
                "Boat isn't connected. Connect it in Settings › Machines › Providers › Boat.".into(),
            )),
            Err(error) => Err(ProviderError::Vault(error.to_string())),
        }
    }
}

macro_rules! live {
    ($self:ident, |$p:ident| $call:expr) => {
        Box::pin(async move {
            let $p = $self.current()?;
            $call.await
        })
    };
}

impl MachineProvider for LiveProvider {
    fn name(&self) -> &'static str {
        self.connector.provider
    }
    fn validate(&self) -> crate::provider::BoxFuture<'_, crate::provider::Result<crate::provider::KeyInfo>> {
        live!(self, |p| p.validate())
    }
    fn create<'a>(
        &'a self,
        spec: &'a crate::provider::Spec,
        key: &'a str,
    ) -> crate::provider::BoxFuture<'a, crate::provider::Result<crate::provider::Vm>> {
        live!(self, |p| p.create(spec, key))
    }
    fn get<'a>(
        &'a self,
        id: &'a str,
    ) -> crate::provider::BoxFuture<'a, crate::provider::Result<crate::provider::Vm>> {
        live!(self, |p| p.get(id))
    }
    fn list_owned<'a>(
        &'a self,
        commander: &'a str,
    ) -> crate::provider::BoxFuture<'a, crate::provider::Result<Vec<crate::provider::Vm>>> {
        live!(self, |p| p.list_owned(commander))
    }
    fn stop<'a>(&'a self, id: &'a str) -> crate::provider::BoxFuture<'a, crate::provider::Result<()>> {
        live!(self, |p| p.stop(id))
    }
    fn resume<'a>(
        &'a self,
        id: &'a str,
        ttl: u64,
    ) -> crate::provider::BoxFuture<'a, crate::provider::Result<()>> {
        live!(self, |p| p.resume(id, ttl))
    }
    fn delete<'a>(&'a self, id: &'a str) -> crate::provider::BoxFuture<'a, crate::provider::Result<()>> {
        live!(self, |p| p.delete(id))
    }
    fn extend<'a>(
        &'a self,
        id: &'a str,
        ttl: u64,
    ) -> crate::provider::BoxFuture<'a, crate::provider::Result<()>> {
        live!(self, |p| p.extend(id, ttl))
    }
    fn exec<'a>(
        &'a self,
        id: &'a str,
        exec: crate::provider::Exec,
    ) -> crate::provider::BoxFuture<'a, crate::provider::Result<crate::provider::ExecOutcome>> {
        live!(self, |p| p.exec(id, exec))
    }
}
