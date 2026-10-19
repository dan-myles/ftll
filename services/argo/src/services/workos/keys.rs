//! Verifying WorkOS access tokens against an application's published signing keys.
//!
//! Each application has its own key set, named by its client ID. Keys are cached for the sandbox's lifetime and refreshed after ten
//! minutes, or sooner when a token names a key the cache has not seen, at most
//! once every thirty seconds, like `jose`'s remote key set.

use std::collections::HashSet;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::jwk::JwkSet;
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use serde::Deserialize;

use super::client::Client;
use crate::services::outbound;

const MAX_AGE: Duration = Duration::from_secs(600);
const COOLDOWN: Duration = Duration::from_secs(30);

/// The access token claims Argo reads.
#[derive(Debug, Clone, Deserialize)]
pub struct Claims {
    pub sub: String,
    #[serde(default)]
    pub sid: Option<String>,
    #[serde(default)]
    pub client_id: Option<String>,
}

/// The signing keys of one WorkOS application.
pub struct Keys {
    pub client_id: String,
    http: outbound::Client,
    url: String,
    cache: Mutex<Option<(Instant, JwkSet)>>,
}

/// A token's claims, read without verifying its signature or expiry.
///
/// Only for choosing how to verify a token, or for a token Argo just received
/// from WorkOS itself; never trust anything else it says.
pub fn unverified(token: &str) -> Option<Claims> {
    let payload = token.split('.').nth(1)?;
    serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()
}

impl Keys {
    pub fn new(http: outbound::Client, client_id: String) -> Self {
        Self {
            url: Client::jwks_url(&client_id),
            client_id,
            http,
            cache: Mutex::new(None),
        }
    }

    /// The token's claims when its signature and expiry verify.
    pub async fn verify(&self, token: &str) -> Result<Claims> {
        let header = decode_header(token)?;
        let kid = header.kid.context("the token names no signing key")?;

        let set = self.keys(&kid).await?;
        let jwk = set.find(&kid).context("no signing key matches the token")?;
        let key = DecodingKey::from_jwk(jwk)?;

        let mut validation = Validation::new(Algorithm::RS256);
        validation.leeway = 0;
        validation.validate_aud = false;
        validation.required_spec_claims = HashSet::from(["exp".to_owned()]);
        Ok(decode::<Claims>(token, &key, &validation)?.claims)
    }

    async fn keys(&self, kid: &str) -> Result<JwkSet> {
        let cached = self.cache.lock().ok().and_then(|cache| cache.clone());
        if let Some((fetched, set)) = &cached {
            let fresh = fetched.elapsed() < MAX_AGE;
            let known = set.find(kid).is_some();
            if (fresh && known) || fetched.elapsed() < COOLDOWN {
                return Ok(set.clone());
            }
        }

        let set: JwkSet = self
            .http
            .get(&self.url)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await
            .context("WorkOS signing keys are not a JWK set")?;
        if let Ok(mut cache) = self.cache.lock() {
            *cache = Some((Instant::now(), set.clone()));
        }
        Ok(set)
    }
}
