//! Hookdeck: the webhook gateway every vendor delivery arrives through.
//!
//! Hookdeck verifies each vendor's own signature when a delivery arrives, then
//! relays it to every stage signed with its project's secret, so Argo verifies
//! one signature whatever the vendor. Hookdeck's signature carries no
//! timestamp: its retries and replays arrive hours later and still verify.

use std::sync::Arc;

use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

use crate::config::Env;

#[derive(Clone)]
pub struct Hookdeck {
    secret: Arc<str>,
}

impl Hookdeck {
    pub fn new(env: &Env) -> Self {
        Self {
            secret: env.hookdeck_signing_secret.as_str().into(),
        }
    }

    /// Check a relayed delivery's signatures against its exact bytes.
    ///
    /// Each signature is the base64 HMAC-SHA256 of the body. While the project
    /// rolls its secret, Hookdeck also sends one under the previous secret, so
    /// either matching verifies the delivery.
    pub fn verify(&self, payload: &[u8], signatures: &[&str]) -> Result<()> {
        if signatures.is_empty() {
            bail!("no Hookdeck signature");
        }
        for signature in signatures {
            let expected = STANDARD
                .decode(signature)
                .context("signature is not base64")?;
            let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(self.secret.as_bytes())?;
            mac.update(payload);
            if mac.verify_slice(&expected).is_ok() {
                return Ok(());
            }
        }
        bail!("no signature matches the payload")
    }
}
