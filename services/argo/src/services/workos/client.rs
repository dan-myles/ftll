//! The WorkOS User Management API calls Argo makes, as `@workos-inc/node` makes them.
//!
//! Users are kept in the Node SDK's camelCase shape because they are sealed
//! into the session cookie the web app's AuthKit middleware also reads.

use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use url::Url;

use crate::services::outbound::{self, Http};

const BASE: &str = "https://api.workos.com";

/// A WorkOS user, serialized as `@workos-inc/node` deserializes it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    #[serde(default = "user_object")]
    pub object: String,
    pub id: String,
    pub email: String,
    #[serde(alias = "email_verified")]
    pub email_verified: bool,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default, alias = "first_name")]
    pub first_name: Option<String>,
    #[serde(default, alias = "profile_picture_url")]
    pub profile_picture_url: Option<String>,
    #[serde(default, alias = "last_name")]
    pub last_name: Option<String>,
    #[serde(default, alias = "last_sign_in_at")]
    pub last_sign_in_at: Option<String>,
    #[serde(default)]
    pub locale: Option<String>,
    #[serde(default, alias = "created_at")]
    pub created_at: String,
    #[serde(default, alias = "updated_at")]
    pub updated_at: String,
    #[serde(default, alias = "external_id")]
    pub external_id: Option<String>,
    #[serde(default)]
    pub metadata: Map<String, Value>,
}

fn user_object() -> String {
    "user".to_owned()
}

/// What `/user_management/authenticate` answers, for a code or a refresh token.
#[derive(Debug, Deserialize)]
pub struct Authentication {
    pub user: User,
    pub access_token: String,
    pub refresh_token: String,
    #[serde(default)]
    pub impersonator: Option<Value>,
}

#[derive(Clone)]
pub struct Client {
    http: outbound::Client,
    api_key: String,
    pub client_id: String,
}

/// Why a WorkOS call failed, for the callers that handle a failure.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// WorkOS rate limited the call; it may be repeated after `retry_after` seconds.
    #[error("WorkOS rate limited the call")]
    RateLimited { retry_after: u64 },
    /// Anything else: transport, timeouts, other statuses.
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

impl Client {
    pub fn new(api_key: String, client_id: String, http: &Http) -> Self {
        let http = http.client(Duration::from_secs(10));
        Self {
            http,
            api_key,
            client_id,
        }
    }

    /// Exchange an authorization code and its PKCE verifier for a session.
    pub async fn authenticate_with_code(
        &self,
        code: &str,
        code_verifier: &str,
    ) -> Result<Authentication, Error> {
        self.post(
            "/user_management/authenticate",
            json!({
                "grant_type": "authorization_code",
                "client_id": self.client_id,
                "client_secret": self.api_key,
                "code": code,
                "code_verifier": code_verifier,
            }),
        )
        .await
    }

    /// Trade a refresh token for fresh tokens.
    pub async fn authenticate_with_refresh_token(
        &self,
        refresh_token: &str,
    ) -> Result<Authentication, Error> {
        self.post(
            "/user_management/authenticate",
            json!({
                "grant_type": "refresh_token",
                "client_id": self.client_id,
                "client_secret": self.api_key,
                "refresh_token": refresh_token,
            }),
        )
        .await
    }

    pub async fn get_user(&self, id: &str) -> Result<User, Error> {
        let mut url = Url::parse(BASE).context("the WorkOS base URL is invalid")?;
        url.path_segments_mut()
            .map_err(|()| anyhow::anyhow!("WorkOS base URL cannot hold a path"))?
            .pop_if_empty()
            .extend(["user_management", "users", id]);
        let response = self
            .http
            .get(url)
            .bearer_auth(&self.api_key)
            .send()
            .await
            .context("WorkOS did not answer")?;
        read(response).await
    }

    /// The AuthKit sign-in page, bound to a PKCE challenge and sealed state.
    pub fn authorization_url(
        &self,
        redirect_uri: &str,
        state: &str,
        code_challenge: &str,
    ) -> String {
        // The Node SDK sorts the parameters; WorkOS does not care, but matching it keeps URLs comparable.
        let query = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("client_id", &self.client_id)
            .append_pair("code_challenge", code_challenge)
            .append_pair("code_challenge_method", "S256")
            .append_pair("provider", "authkit")
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("response_type", "code")
            .append_pair("screen_hint", "sign-in")
            .append_pair("state", state)
            .finish();
        format!("{BASE}/user_management/authorize?{query}")
    }

    /// The page that ends a WorkOS session and returns to `return_to`.
    pub fn logout_url(session_id: &str, return_to: &str) -> Result<String> {
        let mut url = Url::parse(&format!("{BASE}/user_management/sessions/logout"))?;
        url.query_pairs_mut()
            .append_pair("session_id", session_id)
            .append_pair("return_to", return_to);
        Ok(url.into())
    }

    /// Where WorkOS publishes an application's signing keys.
    pub fn jwks_url(client_id: &str) -> String {
        format!("{BASE}/sso/jwks/{client_id}")
    }

    pub fn http(&self) -> &outbound::Client {
        &self.http
    }

    async fn post<T: DeserializeOwned>(&self, path: &str, body: Value) -> Result<T, Error> {
        let response = self
            .http
            .post(format!("{BASE}{path}"))
            .bearer_auth(&self.api_key)
            .json(&body)
            .send()
            .await
            .context("WorkOS did not answer")?;
        read(response).await
    }
}

async fn read<T: DeserializeOwned>(response: reqwest::Response) -> Result<T, Error> {
    let status = response.status();
    if status.is_success() {
        return Ok(response
            .json()
            .await
            .context("WorkOS answered with an unexpected body")?);
    }

    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        let retry_after = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse().ok())
            .unwrap_or(1);
        return Err(Error::RateLimited { retry_after });
    }

    let body = response.text().await.unwrap_or_default();
    Err(anyhow!(
        "WorkOS answered {status}: {}",
        body.chars().take(500).collect::<String>()
    )
    .into())
}
