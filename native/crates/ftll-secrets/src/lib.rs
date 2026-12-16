//! Secrets the commander keeps, by reference (`docs/SECRETS.md`).
//!
//! A [`SecretRef`] names a secret: which kind of store holds it, its name there, its version and
//! some metadata. It never holds the value, so it can live in ordinary commander state, in a
//! backup and on the wire. A [`SecretStore`] turns a reference into its [`SecretValue`].
//!
//! - **Fail closed.** A locked, unavailable or unauthorised store answers with a typed
//!   [`SecretError`]. Callers show that error ("the vault is locked") and never fall back to
//!   another store or a cached copy.
//! - **Values stay inside.** A [`SecretValue`] zeroes its memory on drop, prints as
//!   `SecretValue(redacted)` and has no `Display` or `Serialize`. Reading it takes an explicit
//!   [`SecretValue::expose`].
//! - **Blocking.** Every store call may ask the OS or run a program. In async code, call it from
//!   `spawn_blocking`.
//!
//! Stores: [`keychain::KeychainStore`] (the OS keychain, or the 0600 file store under
//! `FTLL_KEYCHAIN=file`), [`helper::HelperStore`] (the operator's vault, through a program they
//! chose), and [`memory::MemoryStore`] for tests (it can be locked, made
//! unavailable or revoked on demand).

pub mod deadbolt;
pub mod helper;
pub mod keychain;
pub mod memory;
mod process;
// The FTLL Vault (K3)
#[cfg(unix)]
pub mod vault;

use std::fmt;

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// The longest secret name.
pub const MAX_NAME: usize = 128;
/// The largest secret value a store takes.
pub const MAX_VALUE: usize = 64 * 1024;

/// The kind of store a reference points into. A reference resolves only in a store of its own
/// scheme: a commander never reads a keychain reference from an operator's vault or the other way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scheme {
    /// This machine's OS keychain. Doesn't survive a commander move.
    Keychain,
    /// A 0600 file in the commander's folder (`FTLL_KEYCHAIN=file`): tests and headless boxes.
    File,
    /// A program the operator configured (`docs/SECRETS.md`, "the operator vault").
    Helper,
    /// Deadbolt, through its CLI. Opt-in, alpha.
    Deadbolt,
    /// In memory, for tests.
    Memory,
    /// The FTLL Vault (K3): FTLL's own, opened unattended, the commander's default.
    Vault,
}

impl Scheme {
    pub fn as_str(self) -> &'static str {
        match self {
            Scheme::Keychain => "keychain",
            Scheme::File => "file",
            Scheme::Helper => "helper",
            Scheme::Deadbolt => "deadbolt",
            Scheme::Memory => "memory",
            Scheme::Vault => "vault",
        }
    }

    /// Whether a secret here is still readable after the commander moves to another machine,
    /// once the new commander is authorised on the vault.
    pub fn survives_a_move(self) -> bool {
        matches!(self, Scheme::Helper | Scheme::Deadbolt)
    }
}

impl fmt::Display for Scheme {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A secret's name in its store: `boat/api-key`, or a loadout's `GITHUB_TOKEN`. ASCII letters,
/// digits and `._-/`,
/// starting with a letter, digit or underscore, no empty or dot-only segments, at most [`MAX_NAME`] bytes. The
/// same rule holds in every store, so a name can be a file name, a keychain account or a helper's
/// argument without quoting.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct SecretName(String);

impl SecretName {
    pub fn new(name: impl Into<String>) -> Result<Self, SecretError> {
        let name = name.into();
        let valid = !name.is_empty()
            && name.len() <= MAX_NAME
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/'))
            && name
                .split('/')
                .all(|segment| !segment.is_empty() && segment.bytes().any(|b| b != b'.'))
            && (name.as_bytes()[0].is_ascii_alphanumeric() || name.starts_with('_'));
        if valid {
            Ok(Self(name))
        } else {
            Err(SecretError::InvalidName { name })
        }
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for SecretName {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let name = String::deserialize(deserializer)?;
        SecretName::new(name).map_err(serde::de::Error::custom)
    }
}

impl fmt::Display for SecretName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// What a reference says about its secret, for lists and audits. Never the value, nor anything
/// derived from it (no hash, no length).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Metadata {
    /// What the secret is, for people: "Boat API key".
    pub label: String,
    /// The part of FTLL that owns it: `boat`, `accounts`.
    pub owner: String,
    /// When it was first put, in ms since the Unix epoch.
    pub created_ms: u64,
    /// When its value last changed (put or rotate), in ms since the Unix epoch.
    pub updated_ms: u64,
}

/// A stable, non-secret reference to a secret. Keep it in ordinary state; resolve it with a store
/// of the same [`Scheme`]. Rotating changes `version` and `metadata.updated_ms`, never the scheme
/// or the name, so whoever holds the reference keeps working.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretRef {
    pub scheme: Scheme,
    pub name: SecretName,
    /// 1 when put, one more at each rotation.
    pub version: u64,
    pub metadata: Metadata,
}

impl SecretRef {
    /// Whether `other` names the same secret (any version).
    pub fn same_secret(&self, other: &SecretRef) -> bool {
        self.scheme == other.scheme && self.name == other.name
    }
}

impl fmt::Display for SecretRef {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}@{}", self.scheme, self.name, self.version)
    }
}

/// A secret's value. Zeroed on drop; redacted in `Debug`; no `Display`, `Serialize` or `Clone`.
pub struct SecretValue(Zeroizing<String>);

impl SecretValue {
    pub fn new(value: impl Into<String>) -> Self {
        Self(Zeroizing::new(value.into()))
    }

    /// The value itself. Every call site is a place the secret leaves the store: keep them few,
    /// and never log, format or persist what this returns.
    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<String> for SecretValue {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl fmt::Debug for SecretValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretValue(redacted)")
    }
}

/// Whether a store can answer now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum Status {
    Ok,
    /// It's there but won't answer until the operator unlocks it. `hint` says how.
    Locked {
        hint: String,
    },
    /// It can't be reached at all: the program is missing, the keychain is gone.
    Unavailable {
        reason: String,
    },
    /// It answers, but not to this commander: it was never authorised there, or was revoked.
    /// `hint` says how to authorise it.
    NotAuthorized {
        hint: String,
    },
}

impl Status {
    pub fn is_ok(&self) -> bool {
        matches!(self, Status::Ok)
    }
}

/// Why a store didn't do what was asked. Messages are for people and never carry a value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SecretError {
    #[error("the vault is locked: {hint}")]
    Locked { hint: String },
    #[error("the vault is unavailable: {reason}")]
    Unavailable { reason: String },
    #[error("this construct isn't authorised on the vault: {hint}")]
    NotAuthorized { hint: String },
    #[error("the secret {name} isn't in the vault")]
    NotFound { name: SecretName },
    #[error("the secret {name} is already in the vault; rotate it instead")]
    Exists { name: SecretName },
    #[error("{reference} belongs in a {wanted} store, and this one is {store}")]
    WrongStore {
        reference: String,
        wanted: Scheme,
        store: Scheme,
    },
    #[error("{name:?} isn't a valid secret name (lowercase letters, digits and ._-/)")]
    InvalidName { name: String },
    #[error("a secret value must be 1 to {MAX_VALUE} bytes")]
    InvalidValue,
    #[error("the vault failed: {reason}")]
    Failed { reason: String },
}

impl SecretError {
    /// The store is shut to this commander (locked, unreachable or unauthorised): retrying the
    /// same call won't help until the operator acts.
    pub fn is_access(&self) -> bool {
        matches!(
            self,
            SecretError::Locked { .. } | SecretError::Unavailable { .. } | SecretError::NotAuthorized { .. }
        )
    }

    /// The error a non-`Ok` status means for any call.
    pub fn from_status(status: Status) -> Option<Self> {
        match status {
            Status::Ok => None,
            Status::Locked { hint } => Some(SecretError::Locked { hint }),
            Status::Unavailable { reason } => Some(SecretError::Unavailable { reason }),
            Status::NotAuthorized { hint } => Some(SecretError::NotAuthorized { hint }),
        }
    }
}

/// Somewhere secrets live. Every method blocks; see the crate docs.
pub trait SecretStore: Send + Sync {
    /// The scheme of every reference this store makes and takes.
    fn scheme(&self) -> Scheme;

    /// For people: "the macOS Keychain", "your vault (op-helper)".
    fn describe(&self) -> String;

    /// Whether it answers now. Cheap enough to poll for a settings page.
    fn status(&self) -> Status;

    /// The value `reference` names. Its current one: a reference with an older version still
    /// resolves, to the newest value.
    fn resolve(&self, reference: &SecretRef) -> Result<SecretValue, SecretError>;

    /// Files a new secret. Refuses a name that is already there ([`SecretError::Exists`]).
    fn put(
        &self,
        name: &SecretName,
        value: &SecretValue,
        metadata: Metadata,
    ) -> Result<SecretRef, SecretError>;

    /// Replaces the value behind `reference`, keeping its name. Returns the reference with the next
    /// version. A secret that isn't there is [`SecretError::NotFound`].
    fn rotate(&self, reference: &SecretRef, value: &SecretValue) -> Result<SecretRef, SecretError>;

    /// Forgets the secret. Forgetting one that isn't there is fine.
    fn delete(&self, reference: &SecretRef) -> Result<(), SecretError>;

    /// Whether this store answers `reference`. Its own scheme; the Vault also answers the
    /// keychain and file references it copied in (`docs/SECRETS.md` §8.6). Every check of whether
    /// a reference belongs here goes through this, never a comparison of schemes.
    fn accepts(&self, reference: &SecretRef) -> bool {
        reference.scheme == self.scheme()
    }
}

/// Checks that `reference` belongs in `store`.
pub fn check_scheme(store: &dyn SecretStore, reference: &SecretRef) -> Result<(), SecretError> {
    if store.accepts(reference) {
        Ok(())
    } else {
        Err(SecretError::WrongStore {
            reference: reference.to_string(),
            wanted: reference.scheme,
            store: store.scheme(),
        })
    }
}

/// Checks a value's size.
pub fn check_value(value: &SecretValue) -> Result<(), SecretError> {
    if value.is_empty() || value.expose().len() > MAX_VALUE {
        Err(SecretError::InvalidValue)
    } else {
        Ok(())
    }
}

/// Now, in ms since the Unix epoch.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}
