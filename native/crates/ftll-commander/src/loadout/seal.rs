//! Secrets at rest: AES-256-GCM under a key kept in the OS keychain (the macOS Keychain, the
//! Secret Service, or a 0600 file where there is neither; see `ftll-keychain`). SQLite holds only
//! `nonce || ciphertext || tag`, bound to the secret's name, so a sealed value can't be moved to
//! another name. The key is made on first use and never leaves the keychain and this process.

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use aws_lc_rs::rand::{SecureRandom, SystemRandom};

/// A key that seals and opens secrets.
pub struct Sealer {
    key: LessSafeKey,
}

impl std::fmt::Debug for Sealer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Sealer(..)")
    }
}

const KEY_LEN: usize = 32;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(text.get(at..at + 2)?, 16).ok())
        .collect()
}

impl Sealer {
    pub fn from_bytes(bytes: &[u8]) -> std::io::Result<Self> {
        let key = UnboundKey::new(&AES_256_GCM, bytes)
            .map_err(|_| std::io::Error::other("the secrets key has the wrong length"))?;
        Ok(Self {
            key: LessSafeKey::new(key),
        })
    }

    /// Read an old key for migration. Never create a replacement for a missing key.
    pub(crate) fn existing(
        keychain: &ftll_keychain::Keychain,
        account: &str,
    ) -> std::io::Result<Option<Self>> {
        let Some(stored) = keychain.get(account)? else {
            return Ok(None);
        };
        let stored = zeroize::Zeroizing::new(stored);
        let bytes = zeroize::Zeroizing::new(
            unhex(stored.trim())
                .filter(|bytes| bytes.len() == KEY_LEN)
                .ok_or_else(|| std::io::Error::other("The secrets key is damaged."))?,
        );
        Self::from_bytes(&bytes).map(Some)
    }

    /// The key filed as `account` in `keychain`, made and filed there first if there is none.
    /// Blocking: it may ask the OS.
    pub fn load(keychain: &ftll_keychain::Keychain, account: &str) -> std::io::Result<Self> {
        if let Some(key) = Self::existing(keychain, account)? {
            return Ok(key);
        }
        let mut bytes = [0u8; KEY_LEN];
        SystemRandom::new()
            .fill(&mut bytes)
            .map_err(|_| std::io::Error::other("no randomness for the secrets key"))?;
        keychain.set(account, &hex(&bytes))?;
        // Read back, so two commanders racing on a fresh keychain agree on the one that stuck.
        let stored = keychain
            .get(account)?
            .ok_or_else(|| std::io::Error::other("the secrets key did not stay in the keychain"))?;
        let bytes =
            unhex(stored.trim()).ok_or_else(|| std::io::Error::other("the secrets key is damaged"))?;
        Self::from_bytes(&bytes)
    }

    /// `value` sealed for the secret `name`.
    pub fn seal(&self, name: &str, value: &str) -> std::io::Result<Vec<u8>> {
        let mut nonce = [0u8; NONCE_LEN];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| std::io::Error::other("no randomness for a nonce"))?;
        let mut sealed = value.as_bytes().to_vec();
        self.key
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(name.as_bytes()),
                &mut sealed,
            )
            .map_err(|_| std::io::Error::other("sealing a secret failed"))?;
        let mut out = nonce.to_vec();
        out.extend_from_slice(&sealed);
        Ok(out)
    }

    /// The value sealed for `name`.
    pub fn open(&self, name: &str, sealed: &[u8]) -> std::io::Result<String> {
        if sealed.len() < NONCE_LEN {
            return Err(std::io::Error::other(format!("the secret {name} is damaged")));
        }
        let (nonce, body) = sealed.split_at(NONCE_LEN);
        let nonce = Nonce::try_assume_unique_for_key(nonce)
            .map_err(|_| std::io::Error::other(format!("the secret {name} is damaged")))?;
        let mut body = body.to_vec();
        let plain = self
            .key
            .open_in_place(nonce, Aad::from(name.as_bytes()), &mut body)
            .map_err(|_| {
                std::io::Error::other(format!(
                    "the secret {name} can't be opened with this commander's key; set it again"
                ))
            })?;
        String::from_utf8(plain.to_vec())
            .map_err(|_| std::io::Error::other(format!("the secret {name} is damaged")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sealed_value_opens_only_under_its_name_and_key() {
        let dir = tempfile::tempdir().unwrap();
        let keychain = ftll_keychain::Keychain::file(dir.path());
        let sealer = Sealer::load(&keychain, "config-secrets:test").unwrap();
        let sealed = sealer.seal("TOKEN", "hunter2-plaintext").unwrap();
        assert!(
            !sealed.windows("hunter2".len()).any(|window| window == b"hunter2"),
            "the plaintext shows through"
        );
        assert_eq!(sealer.open("TOKEN", &sealed).unwrap(), "hunter2-plaintext");
        assert!(sealer.open("OTHER", &sealed).is_err(), "moved to another name");
        // The same key comes back from the keychain.
        let again = Sealer::load(&keychain, "config-secrets:test").unwrap();
        assert_eq!(again.open("TOKEN", &sealed).unwrap(), "hunter2-plaintext");
        let other = Sealer::load(&keychain, "config-secrets:other").unwrap();
        assert!(other.open("TOKEN", &sealed).is_err());
        // Two seals of one value differ (fresh nonces).
        assert_ne!(
            sealer.seal("TOKEN", "v").unwrap(),
            sealer.seal("TOKEN", "v").unwrap()
        );
        let mut tampered = sealed.clone();
        *tampered.last_mut().unwrap() ^= 1;
        assert!(sealer.open("TOKEN", &tampered).is_err());
    }
}
