//! Each request's server span: who it came from, what it matched, what it
//! spent its time on, and how it answered.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::extract::{MatchedPath, Request};
use axum::middleware::Next;
use axum::response::Response;
use http::{HeaderValue, header};
use lambda_http::RequestExt;
use opentelemetry::propagation::TextMapPropagator;
use opentelemetry::trace::TraceContextExt as _;
use opentelemetry_http::HeaderExtractor;
use opentelemetry_sdk::propagation::TraceContextPropagator;
use tracing::Span;
use tracing_opentelemetry::OpenTelemetrySpanExt;

use super::tally;
use crate::shared::visitor;

/// Whether the next request is this sandbox's first.
static COLD: AtomicBool = AtomicBool::new(true);

/// The server span for a request, continuing its `traceparent`, so a trace
/// started by a caller carries on into Argo.
///
/// Its name is the method until `route` names the matched route; a request no
/// route matches keeps it, as OpenTelemetry's conventions ask.
pub fn span<B>(request: &Request<B>) -> Span {
    let method = request.method().as_str();
    let header = |name| {
        request
            .headers()
            .get(name)
            .and_then(|value| value.to_str().ok())
    };
    let span = tracing::info_span!(
        "http.server",
        otel.name = method,
        otel.kind = "server",
        otel.status_code = tracing::field::Empty,
        http.request.method = method,
        http.route = tracing::field::Empty,
        http.response.status_code = tracing::field::Empty,
        http.response.body.size = tracing::field::Empty,
        error.type = tracing::field::Empty,
        url.path = request.uri().path(),
        user_agent.original = header(header::USER_AGENT.as_str()),
        request.id = header("x-request-id"),
        enduser.id = tracing::field::Empty,
        enduser.pseudo.id = tracing::field::Empty,
        session.id = tracing::field::Empty,
        session.previous_id = tracing::field::Empty,
        app.db.statements = tracing::field::Empty,
        app.db.duration_ms = tracing::field::Empty,
        app.http.calls = tracing::field::Empty,
        app.http.duration_ms = tracing::field::Empty,
        faas.trigger = "http",
        faas.invocation_id = request
            .lambda_context_ref()
            .map(|context| context.request_id.as_str()),
        faas.coldstart = COLD.swap(false, Ordering::Relaxed),
    );

    let parent = TraceContextPropagator::new().extract(&HeaderExtractor(request.headers()));
    #[expect(
        clippy::let_underscore_must_use,
        reason = "the span has no OpenTelemetry layer when tracing is disabled"
    )]
    let _ = span.set_parent(parent);
    span
}

/// Name the request's server span after the route it matched, such as
/// `GET /api/v1/billing`, and record what it spent its time on.
///
/// The OpenTelemetry span has already started, so recording `otel.name` would
/// no longer rename it; the name goes to the span itself.
pub async fn route(request: Request, next: Next) -> Response {
    let span = Span::current();
    if let Some(route) = request.extensions().get::<MatchedPath>() {
        span.record("http.route", route.as_str());
        span.context()
            .span()
            .update_name(format!("{} {}", request.method(), route.as_str()));
    }

    let (response, tally) = tally::scope(next.run(request)).await;
    let milliseconds = |time: Duration| u64::try_from(time.as_millis()).unwrap_or(u64::MAX);
    span.record("app.db.statements", tally.statements.get());
    span.record(
        "app.db.duration_ms",
        milliseconds(tally.statement_time.get()),
    );
    span.record("app.http.calls", tally.calls.get());
    span.record("app.http.duration_ms", milliseconds(tally.call_time.get()));
    response
}

/// Record who a request comes from on its server span and on any issue it
/// reports, and send the browser the cookies that keep its visit (see
/// `shared::visitor`). Stores the `Visitor` for handlers that report it.
pub async fn identify(request: Request, next: Next) -> Response {
    let (mut parts, body) = request.into_parts();
    let Some(visitor) = visitor::visit(&parts) else {
        return next.run(Request::from_parts(parts, body)).await;
    };

    let span = Span::current();
    span.record("enduser.pseudo.id", visitor.anonymous.as_str());
    span.record("session.id", visitor.session.as_str());
    if let Some(previous) = &visitor.previous {
        span.record("session.previous_id", previous.as_str());
    }
    sentry::configure_scope(|scope| {
        scope.set_user(Some(sentry::User {
            id: Some(visitor.anonymous.clone()),
            ..sentry::User::default()
        }));
        scope.set_tag("session.id", &visitor.session);
    });

    let cookies = visitor.cookies.clone();
    parts.extensions.insert(visitor);
    let mut response = next.run(Request::from_parts(parts, body)).await;
    for cookie in cookies {
        match HeaderValue::try_from(cookie) {
            Ok(value) => {
                response.headers_mut().append(header::SET_COOKIE, value);
            }
            Err(error) => tracing::warn!(error = %error, "A visitor cookie is not a header value"),
        }
    }
    response
}

/// Record the answer on the request's server span; a 5xx fails it.
pub fn record<B>(response: &Response<B>, _: Duration, span: &Span) {
    let status = response.status();
    span.record("http.response.status_code", status.as_u16());
    if let Some(size) = response
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok()?.parse::<u64>().ok())
    {
        span.record("http.response.body.size", size);
    }
    if status.is_server_error() {
        span.record("otel.status_code", "ERROR");
        span.record("error.type", status.as_str());
    }
}
