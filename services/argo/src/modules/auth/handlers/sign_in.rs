use anyhow::Result;

use crate::modules::auth::{Auth, Redirect};

/// Start AuthKit sign-in and send the browser on to WorkOS.
#[tracing::instrument(name = "auth.signIn", skip_all)]
pub(crate) fn sign_in(auth: &Auth, origin: &str) -> Result<Redirect> {
    let (url, verifier) = auth.workos.authkit(origin).create_sign_in("/dashboard")?;

    Ok(Redirect {
        location: url,
        cookies: vec![verifier],
    })
}
