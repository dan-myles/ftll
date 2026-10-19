//! The auth endpoints: browser navigations that start, complete, and end a
//! session. Each answers with a redirect rather than a body, and resolves the
//! public origin first. The browser reaches these directly, so they stay off
//! the generated client.

use aide::axum::ApiRouter;
use aide::axum::routing::get_with;
use axum::extract::{Query, State};
use http::request::Parts;
use schemars::JsonSchema;
use serde::Deserialize;

use crate::error::Defect;
use crate::modules::auth::Redirect;
use crate::shared::origin::Origin;
use crate::{App, Routes};

/// What WorkOS sends the browser back with.
#[derive(Deserialize, JsonSchema)]
#[schemars(inline)]
struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
}

pub fn routes() -> Routes {
    Routes {
        open: ApiRouter::new()
            .api_route(
                "/api/v1/auth/sign_in",
                get_with(sign_in, |op| {
                    op.id("authSignIn")
                        .summary("Start AuthKit sign-in and send the browser on to WorkOS")
                }),
            )
            .api_route(
                "/api/v1/auth/callback",
                get_with(callback, |op| {
                    op.id("authCallback")
                        .summary("Exchange the WorkOS authorization code for a session cookie")
                }),
            )
            .api_route(
                "/api/v1/auth/sign_out",
                get_with(sign_out, |op| {
                    op.id("authSignOut")
                        .summary("Clear the session and send the browser to WorkOS to end it")
                }),
            ),
        ..Routes::default()
    }
    .tag("auth")
}

async fn sign_in(State(app): State<App>, Origin(origin): Origin) -> Result<Redirect, Defect> {
    Ok(app.auth.sign_in(&origin)?)
}

async fn callback(
    State(app): State<App>,
    Origin(origin): Origin,
    Query(query): Query<CallbackQuery>,
    parts: Parts,
) -> Result<Redirect, Defect> {
    Ok(app
        .auth
        .callback(&parts, &origin, query.code, query.state)
        .await?)
}

async fn sign_out(
    State(app): State<App>,
    Origin(origin): Origin,
    parts: Parts,
) -> Result<Redirect, Defect> {
    Ok(app.auth.sign_out(&parts, &origin).await?)
}
