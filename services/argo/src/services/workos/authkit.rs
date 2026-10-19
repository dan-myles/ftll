//! AuthKit's session flow, ported from `@workos/authkit-session` 0.7.1.
//!
//! The web app's AuthKit middleware shares the session cookie, so every
//! observable detail matches the library: the sealed session shape, the
//! per-flow PKCE verifier cookies named `wos-auth-verifier-<fnv1a>`, cookie
//! attributes, TTLs, and when a session refreshes. Each request builds its own
//! `AuthKit` for its public origin; nothing here is global.

use anyhow::{Context, Result, bail};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::Utc;
use http::request::Parts;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use super::Workos;
use super::client::{self, Client, User};
use super::{iron, keys};
use crate::shared::cookies::{self, Options, SameSite};

/// Session cookies last the most Chrome allows; the tokens inside expire far sooner.
const SESSION_MAX_AGE: u64 = 60 * 60 * 24 * 400;
/// A sign-in has ten minutes to come back through the callback.
const PKCE_MAX_AGE: u64 = 600;
const PKCE_PREFIX: &str = "wos-auth-verifier";
/// Tolerated clock skew for a verifier issued on another machine.
const PKCE_SKEW_MS: i64 = 60_000;

/// What the session cookie seals.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub access_token: String,
    pub refresh_token: String,
    pub user: User,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub impersonator: Option<Value>,
}

/// What the PKCE verifier cookie seals, and the OAuth `state` repeats.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct State {
    nonce: String,
    code_verifier: String,
    issued_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    return_pathname: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    custom_state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    redirect_uri: Option<String>,
}

/// The signed-in user of a request, and the cookie that refreshed their session, if any.
pub struct Auth {
    pub user: Option<User>,
    pub session_id: Option<String>,
    pub refreshed: Option<String>,
}

/// A completed sign-in: who signed in and the cookies to set.
pub struct Callback {
    pub user: User,
    pub cookies: Vec<String>,
}

pub struct AuthKit<'a> {
    workos: &'a Workos,
    redirect_uri: String,
    options: Options,
}

impl<'a> AuthKit<'a> {
    /// Configure AuthKit for a request whose public origin is `origin`.
    pub fn new(workos: &'a Workos, origin: &str) -> Self {
        let redirect_uri = format!("{origin}/api/v1/auth/callback");
        // Cookies are Secure whenever the callback is served over HTTPS.
        let secure = redirect_uri.starts_with("https:");
        Self {
            workos,
            redirect_uri,
            options: Options {
                max_age: SESSION_MAX_AGE,
                secure,
                same_site: SameSite::Lax,
            },
        }
    }

    /// Read the session cookie, refreshing expired tokens. Any failure reads as signed out.
    pub async fn with_auth(&self, parts: &Parts) -> Auth {
        let signed_out = Auth {
            user: None,
            session_id: None,
            refreshed: None,
        };
        let Some(sealed) = cookies::get(parts, &self.workos.cookie_name) else {
            return signed_out;
        };
        match self.validate(&sealed).await {
            Ok(auth) => auth,
            Err(error) => {
                tracing::debug!(error = format!("{error:#}"), "Session did not validate");
                signed_out
            }
        }
    }

    async fn validate(&self, sealed: &str) -> Result<Auth> {
        let session: Session = iron::unseal(sealed, &self.workos.cookie_password)?;

        if let Ok(claims) = self.workos.keys.verify(&session.access_token).await {
            return Ok(Auth {
                user: Some(session.user),
                session_id: claims.sid,
                refreshed: None,
            });
        }

        let refreshed = self.refresh(&session.refresh_token).await?;
        // WorkOS just issued the token, so its session id needs no second verification.
        let session_id = keys::unverified(&refreshed.access_token).and_then(|claims| claims.sid);
        let sealed = iron::seal(&refreshed, &self.workos.cookie_password, None)?;
        Ok(Auth {
            user: Some(refreshed.user),
            session_id,
            refreshed: Some(sealed),
        })
    }

    /// Trade the refresh token for fresh tokens, retrying once after a rate limit.
    async fn refresh(&self, refresh_token: &str) -> Result<Session> {
        let client = &self.workos.client;
        // WorkOS rate limits refreshes; wait as asked, at most ten seconds, and try once more.
        let result = match client.authenticate_with_refresh_token(refresh_token).await {
            Err(client::Error::RateLimited { retry_after }) => {
                let wait = retry_after.clamp(1, 10);
                tokio::time::sleep(std::time::Duration::from_secs(wait)).await;
                client.authenticate_with_refresh_token(refresh_token).await
            }
            other => other,
        };
        let authentication = result.context("failed to refresh tokens")?;
        Ok(Session {
            access_token: authentication.access_token,
            refresh_token: authentication.refresh_token,
            user: authentication.user,
            impersonator: authentication.impersonator,
        })
    }

    /// The `Set-Cookie` that stores a sealed session.
    pub fn save_session(&self, sealed: &str) -> String {
        cookies::set(&self.workos.cookie_name, sealed, self.options)
    }

    /// The `Set-Cookie` that removes the session.
    pub fn clear_session(&self) -> String {
        cookies::clear(&self.workos.cookie_name, self.options)
    }

    /// The AuthKit sign-in URL and the verifier cookie its callback will need.
    pub fn create_sign_in(&self, return_pathname: &str) -> Result<(String, String)> {
        let verifier = code_verifier();
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));

        let state = State {
            nonce: uuid::Uuid::new_v4().to_string(),
            code_verifier: verifier,
            issued_at: Utc::now().timestamp_millis(),
            return_pathname: Some(return_pathname.to_owned()),
            custom_state: None,
            redirect_uri: None,
        };
        let ttl_ms = i64::try_from(PKCE_MAX_AGE * 1000)?;
        let sealed = iron::seal(&state, &self.workos.cookie_password, Some(ttl_ms))?;

        let url = self
            .workos
            .client
            .authorization_url(&self.redirect_uri, &sealed, &challenge);
        let cookie = cookies::set(&verifier_cookie_name(&sealed), &sealed, self.pkce_options());
        Ok((url, cookie))
    }

    /// Verify the callback's state against its verifier cookie, exchange the
    /// code, and return the session cookie plus the verifier's deletion.
    pub async fn handle_callback(
        &self,
        parts: &Parts,
        code: &str,
        state: Option<&str>,
    ) -> Result<Callback> {
        let Some(state) = state else {
            bail!("missing state parameter from callback URL");
        };
        let name = verifier_cookie_name(state);
        let cookie = cookies::get(parts, &name).context("sign-in session could not be verified")?;
        if !bool::from(state.as_bytes().ct_eq(cookie.as_bytes())) {
            bail!("OAuth state mismatch");
        }

        let unsealed: State = iron::unseal(&cookie, &self.workos.cookie_password)
            .context("failed to unseal PKCE state")?;
        let age = Utc::now().timestamp_millis() - unsealed.issued_at;
        let limit = i64::try_from(PKCE_MAX_AGE * 1000)?;
        if age < -PKCE_SKEW_MS || age > limit {
            bail!("PKCE state expired");
        }

        let authentication = self
            .workos
            .client
            .authenticate_with_code(code, &unsealed.code_verifier)
            .await?;
        let session = Session {
            access_token: authentication.access_token,
            refresh_token: authentication.refresh_token,
            user: authentication.user.clone(),
            impersonator: authentication.impersonator,
        };
        let sealed = iron::seal(&session, &self.workos.cookie_password, None)?;

        Ok(Callback {
            user: authentication.user,
            cookies: vec![
                self.save_session(&sealed),
                cookies::clear(&name, self.pkce_options()),
            ],
        })
    }

    /// The WorkOS logout URL and the `Set-Cookie` that removes the session.
    pub fn sign_out(&self, session_id: &str, return_to: &str) -> Result<(String, String)> {
        let url = Client::logout_url(session_id, return_to)?;
        Ok((url, self.clear_session()))
    }

    fn pkce_options(&self) -> Options {
        Options {
            max_age: PKCE_MAX_AGE,
            ..self.options
        }
    }
}

/// `wos-auth-verifier-<fnv1a32 of the sealed state>`, one per concurrent sign-in.
fn verifier_cookie_name(state: &str) -> String {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in state.bytes() {
        hash = (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193);
    }
    format!("{PKCE_PREFIX}-{hash:08x}")
}

/// 43 base64url characters from 33 random bytes, as the WorkOS SDK generates them.
fn code_verifier() -> String {
    let mut verifier = URL_SAFE_NO_PAD.encode(rand::random::<[u8; 33]>());
    verifier.truncate(43);
    verifier
}
