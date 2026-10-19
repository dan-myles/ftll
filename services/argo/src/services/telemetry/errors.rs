//! Errors to Sentry, linked both ways to the traces they happened in.
//!
//! Every `ERROR` event becomes an issue, and the `INFO` and `WARN` events
//! before it become its breadcrumbs. Sentry records no traces of its own.
//! Instead, each issue carries the OpenTelemetry trace and span it happened in
//! as its trace context, so Sentry files it under the trace id the OTLP
//! backend keeps, with a link to that trace when `TRACE_VIEW_URL` is set. The
//! span records the issue's `sentry.event_id`, so the trace leads back to it.

use std::sync::Arc;

use anyhow::{Context, Result};
use opentelemetry::trace::TraceContextExt as _;
use sentry::protocol::{Context as Detail, Event, Map, TraceContext};
use sentry::transports::ReqwestHttpTransportOptions;
use sentry::{ClientInitGuard, Transport, TransportFactory, TransportOptions};
use serde_json::Value;
use tracing::Span;
use tracing_opentelemetry::OpenTelemetrySpanExt;

use crate::config::Env;

/// Start the Sentry client for errors only: its tracing stays disabled, since
/// traces go to the OTLP backend.
pub(super) fn install(dsn: &str, env: &Env, http: reqwest::Client) -> Result<Arc<ClientInitGuard>> {
    let view = env.trace_view_url.clone();
    let mut options =
        sentry::ClientOptions::new().before_send(move |event| Some(link(event, view.as_deref())));
    options.dsn = Some(dsn.parse().context("SENTRY_DSN is not a Sentry DSN")?);
    options.environment = env.sentry_environment.clone().map(Into::into);
    options.release = env.sentry_release.clone().map(Into::into);
    options.transport = Some(Arc::new(Shared(http)));
    Ok(Arc::new(sentry::init(options)))
}

/// Sentry's transport over the sandbox's shared HTTP client, so it doesn't
/// set up TLS a second time.
struct Shared(reqwest::Client);

impl TransportFactory for Shared {
    fn create_transport_with_options(&self, options: TransportOptions) -> Arc<dyn Transport> {
        Arc::new(
            ReqwestHttpTransportOptions::from(options)
                .with_client(self.0.clone())
                .build(),
        )
    }
}

/// Link an issue and the span it happened in. Sentry prepares an event on the
/// thread that logged it, so the current span is the one that errored.
fn link(mut event: Event<'static>, view: Option<&str>) -> Event<'static> {
    let span = Span::current();
    let context = span.context().span().span_context().clone();
    if !context.is_valid() {
        return event;
    }

    let trace = context.trace_id();
    event.contexts.insert(
        "trace".to_owned(),
        TraceContext {
            trace_id: trace.to_bytes().into(),
            span_id: context.span_id().to_bytes().into(),
            ..TraceContext::default()
        }
        .into(),
    );
    if let Some(view) = view {
        let url = view.replace("{trace_id}", &trace.to_string());
        let detail = Map::from_iter([("url".to_owned(), Value::String(url))]);
        event
            .contexts
            .insert("trace_view".to_owned(), Detail::Other(detail));
    }

    span.set_attribute("sentry.event_id", event.event_id.simple().to_string());
    event
}
