//! Resolving the customer behind a request.

use anyhow::Result;
use http::request::Parts;
use http::{HeaderValue, header};

use super::{Auth, Session};
use crate::modules::users::User;

#[tracing::instrument(name = "auth.session", skip_all)]
pub(super) async fn session(auth: &Auth, parts: &Parts, origin: &str) -> Result<Session> {
    // An explicit bearer token never falls back to the browser cookie.
    if parts.headers.contains_key(header::AUTHORIZATION) {
        let user = bearer(auth, parts).await?;
        return Ok(Session { user, cookie: None });
    }

    let (id, cookie) = browser(auth, parts, origin).await?;
    let user = match id {
        Some(id) => auth.users.find_by_workos_user_id(&id).await?,
        None => None,
    };
    Ok(Session { user, cookie })
}

/// Verify the bearer identity against WorkOS before resolving a local
/// customer, storing one new to this stage.
#[tracing::instrument(name = "auth.bearer", skip_all)]
async fn bearer(auth: &Auth, parts: &Parts) -> Result<Option<User>> {
    let Some(id) = auth.workos.bearer(parts).await else {
        return Ok(None);
    };
    let user = auth.workos.client.get_user(&id).await?;

    if let Some(stored) = auth.users.find_by_workos_user_id(&user.id).await? {
        return Ok(Some(stored));
    }
    Ok(Some(auth.store(&user, None).await?))
}

/// Read the browser session. AuthKit refreshes one that is about to expire,
/// and the browser only keeps the refresh if the new cookie reaches it.
#[tracing::instrument(name = "auth.browser", skip_all)]
async fn browser(
    auth: &Auth,
    parts: &Parts,
    origin: &str,
) -> Result<(Option<String>, Option<HeaderValue>)> {
    let authkit = auth.workos.authkit(origin);
    let session = authkit.with_auth(parts).await;

    let cookie = session
        .refreshed
        .as_deref()
        .map(|sealed| HeaderValue::try_from(authkit.save_session(sealed)))
        .transpose()?;
    Ok((session.user.map(|user| user.id), cookie))
}
