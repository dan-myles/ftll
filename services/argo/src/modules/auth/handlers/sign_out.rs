use anyhow::Result;
use http::request::Parts;

use crate::modules::auth::{Auth, Redirect};

/// Clear the app cookie and send the browser to WorkOS to end its session.
///
/// Stale local cookies are cleared even when AuthKit finds no active session.
#[tracing::instrument(name = "auth.signOut", skip_all)]
pub(crate) async fn sign_out(auth: &Auth, parts: &Parts, origin: &str) -> Result<Redirect> {
    let authkit = auth.workos.authkit(origin);
    let session = authkit.with_auth(parts).await;

    let (Some(_), Some(session_id)) = (session.user, session.session_id) else {
        return Ok(Redirect {
            location: "/".to_owned(),
            cookies: vec![authkit.clear_session()],
        });
    };

    // AuthKit supplies both the cookie deletion and the URL that ends the remote session.
    let (url, cleared) = authkit.sign_out(&session_id, &format!("{origin}/"))?;
    Ok(Redirect {
        location: url,
        cookies: vec![cleared],
    })
}
