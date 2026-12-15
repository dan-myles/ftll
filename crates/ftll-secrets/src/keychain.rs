//! The default store: this machine's OS keychain (`ftll-keychain`), or its 0600 file store under
//! `FTLL_KEYCHAIN=file`. Each secret is the keychain account `secret:<name>`.
//!
//! Unlike the device-token path, this never falls back: if the keychain fails, the call fails, and
//! nothing lands in a file the operator didn't choose. A keychain secret stays on this machine; a
//! commander move carries the reference, and the new commander reports it as missing
//! (`docs/SECRETS.md`).

use std::path::Path;

use ftll_keychain::{Keychain, Store};

use crate::{
    Metadata, Scheme, SecretError, SecretName, SecretRef, SecretStore, SecretValue, Status, check_scheme,
    check_value, now_ms,
};

/// Secrets in the OS keychain, or in the file store.
#[derive(Debug, Clone)]
pub struct KeychainStore {
    keychain: Keychain,
}

/// The account a secret is filed under.
fn account(name: &SecretName) -> String {
    format!("secret:{name}")
}

impl KeychainStore {
    /// The best store on this machine (see [`Keychain::open`]), with its file store under `dir`.
    pub fn open(dir: &Path) -> Self {
        Self {
            keychain: Keychain::open(dir),
        }
    }

    /// Only the file store under `dir`: tests.
    pub fn file(dir: &Path) -> Self {
        Self {
            keychain: Keychain::file(dir),
        }
    }

    fn failed(&self, error: std::io::Error) -> SecretError {
        SecretError::Unavailable {
            reason: format!("{} failed: {error}", self.keychain.store().describe()),
        }
    }

    fn read(&self, name: &SecretName) -> Result<Option<SecretValue>, SecretError> {
        self.keychain
            .get_strict(&account(name))
            .map(|value| value.map(SecretValue::new))
            .map_err(|error| self.failed(error))
    }
}

impl SecretStore for KeychainStore {
    fn scheme(&self) -> Scheme {
        match self.keychain.store() {
            Store::File => Scheme::File,
            Store::MacKeychain | Store::SecretService => Scheme::Keychain,
        }
    }

    fn describe(&self) -> String {
        self.keychain.store().describe().to_owned()
    }

    fn status(&self) -> Status {
        match self.keychain.get_strict("secret:probe") {
            Ok(_) => Status::Ok,
            Err(error) => Status::Unavailable {
                reason: format!("{} failed: {error}", self.keychain.store().describe()),
            },
        }
    }

    fn resolve(&self, reference: &SecretRef) -> Result<SecretValue, SecretError> {
        check_scheme(self, reference)?;
        self.read(&reference.name)?.ok_or_else(|| SecretError::NotFound {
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
        if self.read(name)?.is_some() {
            return Err(SecretError::Exists { name: name.clone() });
        }
        self.keychain
            .set_strict(&account(name), value.expose())
            .map_err(|error| self.failed(error))?;
        let now = now_ms();
        metadata.created_ms = now;
        metadata.updated_ms = now;
        Ok(SecretRef {
            scheme: self.scheme(),
            name: name.clone(),
            version: 1,
            metadata,
        })
    }

    fn rotate(&self, reference: &SecretRef, value: &SecretValue) -> Result<SecretRef, SecretError> {
        check_scheme(self, reference)?;
        check_value(value)?;
        if self.read(&reference.name)?.is_none() {
            return Err(SecretError::NotFound {
                name: reference.name.clone(),
            });
        }
        self.keychain
            .set_strict(&account(&reference.name), value.expose())
            .map_err(|error| self.failed(error))?;
        let mut next = reference.clone();
        next.version += 1;
        next.metadata.updated_ms = now_ms();
        Ok(next)
    }

    fn delete(&self, reference: &SecretRef) -> Result<(), SecretError> {
        check_scheme(self, reference)?;
        self.keychain
            .delete(&account(&reference.name))
            .map_err(|error| self.failed(error))
    }
}
