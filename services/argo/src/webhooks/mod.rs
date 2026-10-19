//! The provider edge: deliveries Hookdeck relays, verified against their raw
//! bytes before any public service is called.
//!
//! Every vendor delivers to Hookdeck, which verifies the vendor's signature and
//! relays the delivery unchanged, signed with its own. This file knows about
//! transport; the modules it calls know about meaning.

mod workos;

use aide::axum::ApiRouter;
use aide::axum::routing::post_with;
use axum::Json;
use axum::extract::State;
use bytes::Bytes;
use http::HeaderMap;
use schemars::JsonSchema;
use serde::Serialize;
use strum::{IntoStaticStr, VariantArray};

use crate::error::{Error, Failure};
use crate::{App, Routes};

/// A provider delivery that was received; webhooks acknowledge rather than
/// return a resource.
#[derive(Debug, Serialize, JsonSchema)]
pub struct Accepted {
    pub ok: bool,
}

/// What a webhook can fail with, besides a defect.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error, IntoStaticStr, VariantArray)]
#[strum(serialize_all = "snake_case")]
pub enum WebhookFailure {
    /// The delivery did not verify against Hookdeck's signing secret.
    #[error("The delivery could not be verified.")]
    SignatureInvalid,
}

impl Failure for WebhookFailure {
    fn status(self) -> http::StatusCode {
        match self {
            Self::SignatureInvalid => http::StatusCode::UNAUTHORIZED,
        }
    }
}

pub fn routes() -> Routes {
    Routes {
        open: ApiRouter::new().api_route(
            "/api/v1/webhooks/workos",
            post_with(workos, |op| {
                op.id("webhooksWorkos")
                    .summary("Apply a WorkOS user delivery, relayed by Hookdeck and signed in `x-hookdeck-signature`")
            }),
        ),
        ..Routes::default()
    }
    .tag("webhooks")
}

/// Verify Hookdeck's signature, then apply the WorkOS delivery it relays.
///
/// A rejected delivery is logged as a warning, never reported to Sentry: this
/// endpoint is public, so anyone can send one, and a signature failure is the
/// sender's problem, whether an unsigned probe, a forgery, or a body altered in
/// transit. A rotated secret is the one failure we cause; Hookdeck then retries
/// and alerts on the deliveries that keep failing.
async fn workos(
    State(app): State<App>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<Accepted>, Error<WebhookFailure>> {
    let signatures: Vec<&str> = ["x-hookdeck-signature", "x-hookdeck-signature-2"]
        .into_iter()
        .filter_map(|name| headers.get(name)?.to_str().ok())
        .collect();
    app.hookdeck.verify(&body, &signatures).map_err(|error| {
        tracing::warn!(
            reason = format!("{error:#}"),
            "Hookdeck webhook verification failed"
        );
        WebhookFailure::SignatureInvalid
    })?;

    workos::workos(&app, &body).await.map(Json)
}
