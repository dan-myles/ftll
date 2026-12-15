//! A store in memory, for tests: put fake credentials in, then lock it, make it unavailable or
//! revoke this commander with [`MemoryStore::set_status`] and check that callers fail closed.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use zeroize::Zeroizing;

use crate::{
    Metadata, Scheme, SecretError, SecretName, SecretRef, SecretStore, SecretValue, Status, check_scheme,
    check_value, now_ms,
};

#[derive(Debug)]
struct State {
    status: Status,
    values: BTreeMap<SecretName, Zeroizing<String>>,
}

/// Secrets in a map. Every call answers by the current [`Status`] first.
#[derive(Debug)]
pub struct MemoryStore {
    state: Mutex<State>,
}

impl Default for MemoryStore {
    fn default() -> Self {
        Self::new()
    }
}

impl MemoryStore {
    pub fn new() -> Self {
        Self {
            state: Mutex::new(State {
                status: Status::Ok,
                values: BTreeMap::new(),
            }),
        }
    }

    /// From now on, every call answers as `status` says.
    pub fn set_status(&self, status: Status) {
        self.lock().status = status;
    }

    /// The names it holds.
    pub fn names(&self) -> Vec<SecretName> {
        self.lock().values.keys().cloned().collect()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The state, if the store is open.
    fn open(&self) -> Result<std::sync::MutexGuard<'_, State>, SecretError> {
        let state = self.lock();
        match SecretError::from_status(state.status.clone()) {
            Some(error) => Err(error),
            None => Ok(state),
        }
    }
}

impl SecretStore for MemoryStore {
    fn scheme(&self) -> Scheme {
        Scheme::Memory
    }

    fn describe(&self) -> String {
        "a test store in memory".to_owned()
    }

    fn status(&self) -> Status {
        self.lock().status.clone()
    }

    fn resolve(&self, reference: &SecretRef) -> Result<SecretValue, SecretError> {
        check_scheme(self, reference)?;
        let state = self.open()?;
        state
            .values
            .get(&reference.name)
            .map(|value| SecretValue::new(value.as_str()))
            .ok_or_else(|| SecretError::NotFound {
                name: reference.name.clone(),
            })
    }

    fn put(
        &self,
        name: &SecretName,
        value: &SecretValue,
        mut metadata: Metadata,
    ) -> Result<SecretRef, SecretError> {
        check_value(value)?;
        let mut state = self.open()?;
        if state.values.contains_key(name) {
            return Err(SecretError::Exists { name: name.clone() });
        }
        state
            .values
            .insert(name.clone(), Zeroizing::new(value.expose().to_owned()));
        let now = now_ms();
        metadata.created_ms = now;
        metadata.updated_ms = now;
        Ok(SecretRef {
            scheme: Scheme::Memory,
            name: name.clone(),
            version: 1,
            metadata,
        })
    }

    fn rotate(&self, reference: &SecretRef, value: &SecretValue) -> Result<SecretRef, SecretError> {
        check_scheme(self, reference)?;
        check_value(value)?;
        let mut state = self.open()?;
        let Some(slot) = state.values.get_mut(&reference.name) else {
            return Err(SecretError::NotFound {
                name: reference.name.clone(),
            });
        };
        *slot = Zeroizing::new(value.expose().to_owned());
        let mut next = reference.clone();
        next.version += 1;
        next.metadata.updated_ms = now_ms();
        Ok(next)
    }

    fn delete(&self, reference: &SecretRef) -> Result<(), SecretError> {
        check_scheme(self, reference)?;
        self.open()?.values.remove(&reference.name);
        Ok(())
    }
}
