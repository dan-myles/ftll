//! Iron seals, byte-compatible with `iron-webcrypto` as AuthKit configures it.
//!
//! The web app's AuthKit middleware reads and refreshes the same session
//! cookie, so Argo seals exactly as it does: the `Fe26.2` format with password
//! id `1`, AES-256-CBC for the payload and HMAC-SHA256 over the rest, each
//! keyed by one round of PBKDF2-SHA1 over a random 256-bit hex salt, base64url
//! without padding, and the `~2` version suffix iron-session appends.

use aes::Aes256;
use anyhow::{Context, Result, bail, ensure};
use base64::Engine;
use base64::alphabet::URL_SAFE;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit};
use chrono::Utc;
use hmac::{Hmac, KeyInit, Mac};
use serde::Serialize;
use serde::de::DeserializeOwned;
use sha1::Sha1;
use sha2::Sha256;

const PREFIX: &str = "Fe26.2";
const PASSWORD_ID: &str = "1";
const VERSION: &str = "2";
const MIN_PASSWORD: usize = 32;
/// iron-webcrypto accepts seals up to a minute past their expiry.
const SKEW_MS: i64 = 60_000;

/// base64url, written without padding and read with or without it.
const BASE64: GeneralPurpose = GeneralPurpose::new(
    &URL_SAFE,
    GeneralPurposeConfig::new()
        .with_encode_padding(false)
        .with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

/// Seal `value` as JSON. `ttl_ms` of `None` never expires, as AuthKit seals sessions.
pub fn seal<T: Serialize>(value: &T, password: &str, ttl_ms: Option<i64>) -> Result<String> {
    ensure!(
        password.len() >= MIN_PASSWORD,
        "the cookie password is shorter than {MIN_PASSWORD} characters"
    );

    let plaintext = serde_json::to_string(value)?;

    let salt = hex::encode(rand::random::<[u8; 32]>());
    let iv: [u8; 16] = rand::random();
    let key = derive(password, &salt);
    let encrypted = cbc::Encryptor::<Aes256>::new(&key.into(), &iv.into())
        .encrypt_padded_vec::<Pkcs7>(plaintext.as_bytes());

    let expiration = ttl_ms
        .map(|ttl| (Utc::now().timestamp_millis() + ttl).to_string())
        .unwrap_or_default();
    let base = format!(
        "{PREFIX}*{PASSWORD_ID}*{salt}*{}*{}*{expiration}",
        BASE64.encode(iv),
        BASE64.encode(encrypted),
    );

    let mac_salt = hex::encode(rand::random::<[u8; 32]>());
    let digest = BASE64.encode(mac(password, &mac_salt, &base)?.finalize().into_bytes());

    Ok(format!("{base}*{mac_salt}*{digest}~{VERSION}"))
}

/// Verify and open a seal, failing on tampering, a wrong password, or expiry.
pub fn unseal<T: DeserializeOwned>(sealed: &str, password: &str) -> Result<T> {
    let (seal, version) = match sealed.split_once('~') {
        Some((seal, version)) => (seal, Some(version)),
        None => (sealed, None),
    };
    if version.is_some_and(|version| version != VERSION) {
        bail!("unsupported seal version");
    }

    let parts: Vec<&str> = seal.split('*').collect();
    let [
        prefix,
        id,
        salt,
        iv,
        encrypted,
        expiration,
        mac_salt,
        digest,
    ] = parts[..]
    else {
        bail!("incorrect number of sealed components");
    };
    ensure!(prefix == PREFIX, "wrong mac prefix");
    ensure!(id == PASSWORD_ID, "cannot find password {id:?}");

    if !expiration.is_empty() {
        let valid = expiration.starts_with(|first: char| ('1'..='9').contains(&first))
            && expiration
                .chars()
                .all(|character| character.is_ascii_digit());
        ensure!(valid, "invalid expiration");
        let expires: i64 = expiration.parse().context("invalid expiration")?;
        ensure!(
            expires > Utc::now().timestamp_millis() - SKEW_MS,
            "expired seal"
        );
    }

    let base = format!("{prefix}*{id}*{salt}*{iv}*{encrypted}*{expiration}");
    mac(password, mac_salt, &base)?
        .verify_slice(&BASE64.decode(digest).context("bad hmac encoding")?)
        .context("bad hmac value")?;

    let key = derive(password, salt);
    let iv: [u8; 16] = BASE64
        .decode(iv)
        .ok()
        .and_then(|bytes| bytes.try_into().ok())
        .context("bad iv")?;
    let plaintext = cbc::Decryptor::<Aes256>::new(&key.into(), &iv.into())
        .decrypt_padded_vec::<Pkcs7>(
            &BASE64
                .decode(encrypted)
                .context("bad ciphertext encoding")?,
        )
        .context("bad ciphertext")?;

    serde_json::from_slice(&plaintext).context("sealed value is not the expected JSON")
}

/// One round of PBKDF2-SHA1 over the hex salt's characters, as a 256-bit key.
fn derive(password: &str, salt: &str) -> [u8; 32] {
    pbkdf2::pbkdf2_hmac_array::<Sha1, 32>(password.as_bytes(), salt.as_bytes(), 1)
}

fn mac(password: &str, salt: &str, base: &str) -> Result<Hmac<Sha256>> {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(&derive(password, salt))
        .context("bad hmac key")?;
    mac.update(base.as_bytes());
    Ok(mac)
}
