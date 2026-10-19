use anyhow::Result;
use chrono::Utc;
use http::request::Parts;

use crate::modules::auth::{Auth, Redirect};
use crate::shared::visitor::Visitor;

/// Exchange the WorkOS authorization code for a session cookie.
///
/// A callback without a code goes home. A state that fails to verify, or a
/// code WorkOS refuses, is a defect. The sign-in stores the user and creates
/// their Polar customer, repairing a missed webhook delivery.
#[tracing::instrument(name = "auth.callback", skip_all)]
pub(crate) async fn callback(
    auth: &Auth,
    parts: &Parts,
    origin: &str,
    code: Option<String>,
    state: Option<String>,
) -> Result<Redirect> {
    let Some(code) = code else {
        return Ok(Redirect {
            location: "/".to_owned(),
            cookies: Vec::new(),
        });
    };

    let result = auth
        .workos
        .authkit(origin)
        .handle_callback(parts, &code, state.as_deref())
        .await?;

    let user = auth.store(&result.user, Some(Utc::now())).await?;

    // Join the visit to the customer, so what they did before signing in
    // reads as theirs.
    if let Some(visitor) = parts.extensions.get::<Visitor>() {
        tracing::info!(
            event.name = "identity.linked",
            enduser.id = %user.id,
            enduser.pseudo.id = %visitor.anonymous,
            session.id = %visitor.session,
            "Visitor signed in"
        );
    }

    Ok(Redirect {
        location: "/dashboard".to_owned(),
        cookies: result.cookies,
    })
}
