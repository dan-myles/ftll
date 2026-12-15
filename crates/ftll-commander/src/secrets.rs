//! The commander's secret store (K2, `docs/SECRETS.md`): where secrets kept by reference live.
//! Callers keep a [`ftll_secrets::SecretRef`] in their own state and resolve it here, from a
//! blocking thread, only for as long as one use needs it.

use std::path::Path;
use std::sync::{Arc, PoisonError, RwLock};

use ftll_secrets::SecretStore;
use ftll_secrets::keychain::KeychainStore;

/// The active store. The OS keychain unless something else is set.
pub struct Secrets {
    store: RwLock<Arc<dyn SecretStore>>,
}

impl Secrets {
    /// The OS keychain, or the file store in `dir` under `FTLL_KEYCHAIN=file`.
    pub fn new(dir: &Path) -> Self {
        Self {
            store: RwLock::new(Arc::new(KeychainStore::open(dir))),
        }
    }

    pub fn store(&self) -> Arc<dyn SecretStore> {
        self.store.read().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Makes `store` the active one: tests, and the operator choosing a vault.
    pub fn set(&self, store: Arc<dyn SecretStore>) {
        *self.store.write().unwrap_or_else(PoisonError::into_inner) = store;
    }
}
