//! WorkOS: the API client, signing keys, and AuthKit sessions.
//!
//! The environment holds two applications sharing its users: web, whose
//! credentials Argo calls the API with and whose tokens the session cookie
//! seals, and native, whose tokens only arrive as bearer tokens. Credentials,
//! the HTTP client, and cached signing keys live for the sandbox's lifetime.
//! Each request builds its own `AuthKit` for its public origin instead of
//! sharing global configuration.

pub mod authkit;
pub mod client;
pub mod iron;
pub mod keys;

use std::sync::Arc;

use http::request::Parts;

use crate::config::Env;
use crate::services::outbound::Http;

pub use authkit::AuthKit;
pub use client::User;

#[derive(Clone)]
pub struct Workos(Arc<Inner>);

pub struct Inner {
    pub client: client::Client,
    /// The web application's signing keys.
    pub keys: keys::Keys,
    /// The native application's signing keys.
    pub native: keys::Keys,
    pub cookie_name: String,
    pub cookie_password: String,
}

impl std::ops::Deref for Workos {
    type Target = Inner;

    fn deref(&self) -> &Inner {
        &self.0
    }
}

impl Workos {
    pub fn new(env: &Env, http: &Http) -> Self {
        let client = client::Client::new(
            env.workos_web_api_key.clone(),
            env.workos_web_client_id.clone(),
            http,
        );
        let keys = keys::Keys::new(client.http().clone(), env.workos_web_client_id.clone());
        let native = keys::Keys::new(client.http().clone(), env.workos_native_client_id.clone());
        Self(Arc::new(Inner {
            client,
            keys,
            native,
            cookie_name: env.workos_cookie_name.clone(),
            cookie_password: env.workos_cookie_password.clone(),
        }))
    }

    /// AuthKit configured for the request's public origin.
    pub fn authkit(&self, origin: &str) -> AuthKit<'_> {
        AuthKit::new(self, origin)
    }

    /// The WorkOS user id of an explicit bearer token issued to either application.
    ///
    /// The token verifies against the keys of the application it names, which
    /// the verified claims must name again. Missing or malformed credentials,
    /// and tokens naming another application, never trigger a signing key lookup.
    pub async fn bearer(&self, parts: &Parts) -> Option<String> {
        let authorization = parts
            .headers
            .get(http::header::AUTHORIZATION)?
            .to_str()
            .ok()?;
        let token = authorization.strip_prefix("Bearer ")?;

        let issued = keys::unverified(token)?.client_id?;
        let keys = [&self.keys, &self.native]
            .into_iter()
            .find(|keys| keys.client_id == issued)?;

        let claims = keys.verify(token).await.ok()?;
        (claims.client_id.as_deref() == Some(keys.client_id.as_str())).then_some(claims.sub)
    }
}
