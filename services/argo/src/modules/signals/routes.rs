//! The relay's endpoints. Each accepts only the application's own pages, or
//! the native app, and bodies a beacon can carry, then answers without
//! waiting on anything the client could act on.

use axum::extract::{DefaultBodyLimit, State};
use axum::routing::post;
use axum::{Extension, Router};
use bytes::Bytes;
use http::request::Parts;
use http::{StatusCode, header};

use crate::App;
use crate::error::Error;
use crate::modules::signals::{Client, Encoding, SignalsFailure};
use crate::shared::origin::origin;
use crate::shared::visitor::Visitor;

/// The largest OTLP batch: what `fetch` with `keepalive` and `sendBeacon` can
/// send while a page unloads.
const BATCH: usize = 64 * 1024;

/// The largest Sentry envelope: an error with its stack trace and breadcrumbs.
const ENVELOPE: usize = 1024 * 1024;

/// The relay's routes, kept out of the OpenAPI document and the client.
pub fn router() -> Router<App> {
    #[expect(
        clippy::disallowed_methods,
        reason = "OTLP and Sentry envelopes are protocols of their own, not part of the API contract"
    )]
    let router = Router::new()
        .route("/api/v1/signals/spans", post(spans))
        .route("/api/v1/signals/records", post(records))
        .route("/api/v1/signals/envelope", post(envelope));
    router.layer(DefaultBodyLimit::max(ENVELOPE))
}

async fn spans(
    State(app): State<App>,
    visitor: Option<Extension<Visitor>>,
    parts: Parts,
    body: Bytes,
) -> Result<StatusCode, Error<SignalsFailure>> {
    let (client, encoding) = batch(&parts, &body)?;
    app.signals
        .spans(client, encoding, &body, visitor.as_deref())
        .await?;
    Ok(StatusCode::OK)
}

async fn records(
    State(app): State<App>,
    visitor: Option<Extension<Visitor>>,
    parts: Parts,
    body: Bytes,
) -> Result<StatusCode, Error<SignalsFailure>> {
    let (client, encoding) = batch(&parts, &body)?;
    app.signals
        .records(client, encoding, &body, visitor.as_deref())
        .await?;
    Ok(StatusCode::OK)
}

async fn envelope(
    State(app): State<App>,
    parts: Parts,
    body: Bytes,
) -> Result<StatusCode, Error<SignalsFailure>> {
    own(&parts)?;
    app.signals.envelope(body).await?;
    Ok(StatusCode::OK)
}

/// An OTLP batch from the application's own clients: which sent it, and how
/// it is encoded.
fn batch(parts: &Parts, body: &Bytes) -> Result<(Client, Encoding), SignalsFailure> {
    let client = own(parts)?;
    if body.len() > BATCH {
        return Err(SignalsFailure::BatchTooLarge);
    }

    let content_type = parts
        .headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if content_type.starts_with("application/json") {
        return Ok((client, Encoding::Json));
    }
    if content_type.starts_with("application/x-protobuf") {
        return Ok((client, Encoding::Protobuf));
    }
    Err(SignalsFailure::MediaTypeUnsupported)
}

/// Refuse a request another site's page made, and tell the application's
/// pages from the native app. Browsers mark every request with
/// `Sec-Fetch-Site`, and older ones send `Origin` on a POST instead; a request
/// with neither comes from no page at all, which is the native app.
fn own(parts: &Parts) -> Result<Client, SignalsFailure> {
    let get = |name| {
        parts
            .headers
            .get(name)
            .and_then(|value| value.to_str().ok())
    };
    let same = match (get("sec-fetch-site"), get(header::ORIGIN.as_str())) {
        (Some(site), _) => site == "same-origin",
        (None, Some(sent)) => Some(sent) == origin(parts).ok().as_deref(),
        (None, None) => return Ok(Client::Native),
    };
    same.then_some(Client::Browser)
        .ok_or(SignalsFailure::ForeignOrigin)
}
