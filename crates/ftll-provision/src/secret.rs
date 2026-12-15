//! Where the provider key lives: behind a secret store, referenced from ordinary state by a
//! [`SecretRef`] that never holds the value.
//!
//! A local stand-in with exactly the shape K2 (portable secrets) is landing as `ftll-secrets`:
//! when that crate is on main, this module becomes `pub use ftll_secrets::*` and nothing else
//! changes. Values sit in zeroizing memory and print as `SecretValue(redacted)`. A locked or
//! unavailable store is a typed error every caller surfaces; nothing falls back.

use std::collections::BTreeMap;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct SecretName(String);

impl SecretName {
    pub fn new(name: &str) -> Result<Self, SecretError> {
        let ok = !name.is_empty()
            && name.len() <= 128
            && name
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._/-".contains(&b))
            && name
                .split('/')
                .all(|seg| !seg.is_empty() && seg.bytes().any(|b| b != b'.'));
        if ok {
            Ok(Self(name.to_owned()))
        } else {
            Err(SecretError::InvalidName {
                name: name.to_owned(),
            })
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for SecretName {
    type Error = SecretError;
    fn try_from(value: String) -> Result<Self, Self::Error> {
        SecretName::new(&value)
    }
}

impl From<SecretName> for String {
    fn from(name: SecretName) -> Self {
        name.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scheme {
    Keychain,
    File,
    Helper,
    Deadbolt,
    Memory,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Metadata {
    pub label: String,
    pub owner: String,
    pub created_ms: u64,
    pub updated_ms: u64,
}

/// A secret's name and metadata, never its value. Lives in the commander's database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretRef {
    pub scheme: Scheme,
    pub name: SecretName,
    pub version: u64,
    pub metadata: Metadata,
}

/// A secret's value. Its `Debug` names nothing; it is wiped when dropped. Not `Clone`.
pub struct SecretValue(Zeroizing<String>);

impl SecretValue {
    pub fn new(value: impl Into<String>) -> Self {
        Self(Zeroizing::new(value.into()))
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretValue(redacted)")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Ok,
    Locked { hint: String },
    Unavailable { reason: String },
    NotAuthorized { hint: String },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SecretError {
    #[error("the vault is locked: {hint}")]
    Locked { hint: String },
    #[error("the vault isn't available: {reason}")]
    Unavailable { reason: String },
    #[error("this commander isn't authorised on the vault: {hint}")]
    NotAuthorized { hint: String },
    #[error("the vault has no secret {name}")]
    NotFound { name: String },
    #[error("the vault already has a secret {name}")]
    Exists { name: String },
    #[error("{name:?} isn't a secret name")]
    InvalidName { name: String },
    #[error("the vault failed: {reason}")]
    Failed { reason: String },
}

impl SecretError {
    /// Whether the store refused access (locked, unavailable, not authorised).
    pub fn is_access(&self) -> bool {
        matches!(
            self,
            SecretError::Locked { .. } | SecretError::Unavailable { .. } | SecretError::NotAuthorized { .. }
        )
    }
}

/// A secret store. Every call may block: call from a blocking thread.
pub trait SecretStore: Send + Sync {
    fn scheme(&self) -> Scheme;
    fn status(&self) -> Status;
    fn resolve(&self, reference: &SecretRef) -> Result<SecretValue, SecretError>;
    /// Creates `name`. `Exists` when it is already there: use [`SecretStore::rotate`] to replace.
    fn put(
        &self,
        name: &SecretName,
        value: &SecretValue,
        metadata: Metadata,
    ) -> Result<SecretRef, SecretError>;
    /// Swaps the value in one step; the reference keeps its name and gains a version.
    fn rotate(&self, reference: &SecretRef, value: &SecretValue) -> Result<SecretRef, SecretError>;
    /// Removes the secret. Removing one that is gone is not an error.
    fn delete(&self, reference: &SecretRef) -> Result<(), SecretError>;
}

/// An in-memory store for tests, whose status can be forced.
type Values = BTreeMap<SecretName, (u64, Zeroizing<String>)>;

pub struct MemoryStore {
    inner: Mutex<(Values, Status)>,
}

impl Default for MemoryStore {
    fn default() -> Self {
        Self {
            inner: Mutex::new((BTreeMap::new(), Status::Ok)),
        }
    }
}

impl MemoryStore {
    pub fn set_status(&self, status: Status) {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).1 = status;
    }

    pub fn len(&self) -> usize {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn open(&self) -> Result<std::sync::MutexGuard<'_, (Values, Status)>, SecretError> {
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        match &inner.1 {
            Status::Ok => Ok(inner),
            Status::Locked { hint } => Err(SecretError::Locked { hint: hint.clone() }),
            Status::Unavailable { reason } => Err(SecretError::Unavailable {
                reason: reason.clone(),
            }),
            Status::NotAuthorized { hint } => Err(SecretError::NotAuthorized { hint: hint.clone() }),
        }
    }
}

impl SecretStore for MemoryStore {
    fn scheme(&self) -> Scheme {
        Scheme::Memory
    }

    fn status(&self) -> Status {
        self.inner.lock().unwrap_or_else(|e| e.into_inner()).1.clone()
    }

    fn resolve(&self, reference: &SecretRef) -> Result<SecretValue, SecretError> {
        let inner = self.open()?;
        inner
            .0
            .get(&reference.name)
            .map(|(_, value)| SecretValue::new(value.as_str()))
            .ok_or_else(|| SecretError::NotFound {
                name: reference.name.as_str().to_owned(),
            })
    }

    fn put(
        &self,
        name: &SecretName,
        value: &SecretValue,
        metadata: Metadata,
    ) -> Result<SecretRef, SecretError> {
        let mut inner = self.open()?;
        if inner.0.contains_key(name) {
            return Err(SecretError::Exists {
                name: name.as_str().to_owned(),
            });
        }
        inner
            .0
            .insert(name.clone(), (1, Zeroizing::new(value.expose().to_owned())));
        Ok(SecretRef {
            scheme: Scheme::Memory,
            name: name.clone(),
            version: 1,
            metadata,
        })
    }

    fn rotate(&self, reference: &SecretRef, value: &SecretValue) -> Result<SecretRef, SecretError> {
        let mut inner = self.open()?;
        let Some((version, slot)) = inner.0.get_mut(&reference.name) else {
            return Err(SecretError::NotFound {
                name: reference.name.as_str().to_owned(),
            });
        };
        *version += 1;
        *slot = Zeroizing::new(value.expose().to_owned());
        Ok(SecretRef {
            version: *version,
            ..reference.clone()
        })
    }

    fn delete(&self, reference: &SecretRef) -> Result<(), SecretError> {
        self.open()?.0.remove(&reference.name);
        Ok(())
    }
}
