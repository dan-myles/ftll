//! Traces and logs over OTLP, to any OpenTelemetry backend, plus logs on stdout.
//!
//! Only the standard `OTEL_*` variables choose where telemetry goes, so
//! switching backends is configuration. Each signal resolves its destination
//! as OpenTelemetry specifies: its own URL as written, or the base URL plus
//! its path, with its own headers layered over the shared ones. That covers
//! single-endpoint backends and Axiom, which keeps each signal in its own
//! dataset. A signal with no destination is not exported; with none, logs
//! only reach stdout.
//!
//! Lambda freezes the sandbox as soon as it answers, so an exporter running in
//! the background would never send anything. Finished spans and log records
//! are batched instead, and `main.rs` flushes both after every invocation
//! through `lambda_runtime`'s `OpenTelemetryLayer`, once the response has been
//! sent and before the sandbox freezes. Each export is bounded by one second.
//!
//! Every request gets one server span named after its route, following
//! OpenTelemetry's HTTP conventions, carrying its visitor and, when finished,
//! how many statements and outbound calls it made and how long they took (see
//! `request`). Operations add child spans named `subject.operation`, and each
//! SQL statement and outbound HTTP call adds a client span. Spans carry no
//! events: every event is a log record, carrying the trace and span it was
//! written in, as OpenTelemetry now asks. Nothing records query strings,
//! headers, cookies, or email addresses.
//!
//! Errors also go to Sentry when `SENTRY_DSN` is set (see `errors`).

mod errors;
mod request;
pub mod tally;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use opentelemetry::KeyValue;
use opentelemetry::trace::TracerProvider as _;
use opentelemetry_appender_tracing::layer::OpenTelemetryTracingBridge;
use opentelemetry_aws::detector::LambdaResourceDetector;
use opentelemetry_otlp::{LogExporter, Protocol, SpanExporter, WithExportConfig, WithHttpConfig};
use opentelemetry_sdk::Resource;
use opentelemetry_sdk::logs::SdkLoggerProvider;
use opentelemetry_sdk::resource::TelemetryResourceDetector;
use opentelemetry_sdk::trace::SdkTracerProvider;
use percent_encoding::percent_decode_str;
use sentry::ClientInitGuard;
use tracing_subscriber::filter::{FilterExt, filter_fn};
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer};

pub use request::{identify, record, route, span};

use crate::config::Env;
use crate::services::outbound::{self, Http};

const EXPORT_TIMEOUT: Duration = Duration::from_secs(1);

/// Spans exported as traces: Argo's own and outbound HTTP. Events never
/// become span events; they are log records.
const TRACES: &str = "argo=info,reqwest_tracing=info";

/// Events exported as log records. Only named targets, so the exporter's own
/// diagnostics never feed back into it; slow SQL statements warn.
const LOGS: &str = "argo=info,lambda_runtime=warn,lambda_http=warn,sqlx::query=warn";

/// Events Sentry sees: Argo's own, and the runtime's errors. `ERROR` events
/// become issues; `INFO` and `WARN` events become breadcrumbs.
const ISSUES: &str = "argo=info,lambda_runtime=error,lambda_http=error";

/// The sandbox's OTLP providers, one per signal with a destination, and its
/// Sentry client when configured.
#[derive(Clone)]
pub struct Telemetry {
    traces: Option<SdkTracerProvider>,
    logs: Option<SdkLoggerProvider>,
    sentry: Option<Arc<ClientInitGuard>>,
}

/// Where each signal is exported, when it is.
pub struct Destinations {
    pub traces: Option<Destination>,
    pub logs: Option<Destination>,
}

/// Where one signal is exported: its OTLP/HTTP URL and headers.
#[derive(Clone)]
pub struct Destination {
    pub url: String,
    pub headers: HashMap<String, String>,
}

impl Telemetry {
    /// Log to stdout, export each signal that has a destination, and report
    /// errors to Sentry when `SENTRY_DSN` is set, sending through `http`.
    pub fn install(env: &Env, http: &Http) -> Result<Self> {
        let stdout = tracing_subscriber::fmt::layer()
            .with_ansi(false)
            .with_target(false)
            .with_filter(EnvFilter::new("info"));

        let sentry = env
            .sentry_dsn
            .as_deref()
            .map(|dsn| errors::install(dsn, env, http.untraced()))
            .transpose()?;
        let issues = sentry.as_ref().map(|_| {
            sentry::integrations::tracing::layer()
                .span_filter(|_| false)
                .with_filter(EnvFilter::new(ISSUES))
        });

        let Destinations { traces, logs } = destinations(env)?;
        let resource = resource(env)?;
        // Both exporters share one client, so TLS is set up once.
        let export = (traces.is_some() || logs.is_some())
            .then(|| outbound::exporter(EXPORT_TIMEOUT))
            .transpose()?;

        let traces = traces
            .map(|to| -> Result<_> {
                let exporter = SpanExporter::builder()
                    .with_http()
                    .with_http_client(export.clone().context("built with a destination")?)
                    .with_protocol(Protocol::HttpBinary)
                    .with_endpoint(to.url)
                    .with_headers(to.headers)
                    .with_timeout(EXPORT_TIMEOUT)
                    .build()?;
                Ok(SdkTracerProvider::builder()
                    .with_batch_exporter(exporter)
                    .with_resource(resource.clone())
                    .build())
            })
            .transpose()?;
        let logs = logs
            .map(|to| -> Result<_> {
                let exporter = LogExporter::builder()
                    .with_http()
                    .with_http_client(export.clone().context("built with a destination")?)
                    .with_protocol(Protocol::HttpBinary)
                    .with_endpoint(to.url)
                    .with_headers(to.headers)
                    .with_timeout(EXPORT_TIMEOUT)
                    .build()?;
                Ok(SdkLoggerProvider::builder()
                    .with_batch_exporter(exporter)
                    .with_resource(resource.clone())
                    .build())
            })
            .transpose()?;

        tracing_subscriber::registry()
            .with(issues)
            .with(stdout)
            .with(traces.as_ref().map(|provider| {
                tracing_opentelemetry::layer()
                    .with_tracer(provider.tracer("argo"))
                    .with_target(false)
                    .with_threads(false)
                    .with_tracked_inactivity(false)
                    .with_filter(
                        filter_fn(|metadata: &tracing::Metadata<'_>| metadata.is_span())
                            .and(EnvFilter::new(TRACES)),
                    )
            }))
            .with(logs.as_ref().map(|provider| {
                OpenTelemetryTracingBridge::new(provider).with_filter(EnvFilter::new(LOGS))
            }))
            .init();
        Ok(Self {
            traces,
            logs,
            sentry,
        })
    }

    /// Send every pending error, span, and log record now; the next invocation
    /// may be seconds or never away.
    pub fn flush(&self) {
        if let Some(sentry) = &self.sentry
            && !sentry.flush(Some(EXPORT_TIMEOUT))
        {
            tracing::warn!("Sentry did not accept every error in time");
        }

        if let Some(Err(error)) = self.traces.as_ref().map(SdkTracerProvider::force_flush) {
            tracing::warn!(error = %error, "Trace export failed");
        }
        if let Some(Err(error)) = self.logs.as_ref().map(SdkLoggerProvider::force_flush) {
            tracing::warn!(error = %error, "Log export failed");
        }
    }
}

/// Where traces and logs go, from the standard `OTEL_EXPORTER_OTLP_*`
/// variables. Argo exports its own telemetry there, and relays the browser's.
pub fn destinations(env: &Env) -> Result<Destinations> {
    let shared = pairs(env.otel_exporter_otlp_headers.as_deref())
        .context("OTEL_EXPORTER_OTLP_HEADERS is not comma-separated key=value pairs")?;
    let base = env.otel_exporter_otlp_endpoint.as_deref();

    let traces = destination(
        base,
        "v1/traces",
        env.otel_exporter_otlp_traces_endpoint.as_deref(),
        &shared,
        env.otel_exporter_otlp_traces_headers.as_deref(),
    )
    .context("OTEL_EXPORTER_OTLP_TRACES_HEADERS is not comma-separated key=value pairs")?;
    let logs = destination(
        base,
        "v1/logs",
        env.otel_exporter_otlp_logs_endpoint.as_deref(),
        &shared,
        env.otel_exporter_otlp_logs_headers.as_deref(),
    )
    .context("OTEL_EXPORTER_OTLP_LOGS_HEADERS is not comma-separated key=value pairs")?;
    Ok(Destinations { traces, logs })
}

/// Which deployment this is, for records Argo relays on others' behalf: the
/// `deployment.*` attributes of `OTEL_RESOURCE_ATTRIBUTES`, meaning the kind
/// of environment (`deployment.environment.name`) and the stage
/// (`deployment.name`).
pub fn deployment(env: &Env) -> Result<Vec<(String, String)>> {
    Ok(pairs(env.otel_resource_attributes.as_deref())
        .context("OTEL_RESOURCE_ATTRIBUTES is not comma-separated key=value pairs")?
        .into_iter()
        .filter(|(key, _)| key.starts_with("deployment."))
        .collect())
}

/// Who is emitting: the service, its version and stage from
/// `OTEL_RESOURCE_ATTRIBUTES`, the SDK, and the Lambda function when running
/// in one.
fn resource(env: &Env) -> Result<Resource> {
    let attributes = pairs(env.otel_resource_attributes.as_deref())
        .context("OTEL_RESOURCE_ATTRIBUTES is not comma-separated key=value pairs")?;
    let service = env
        .otel_service_name
        .clone()
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| "argo".to_owned());

    Ok(Resource::builder_empty()
        .with_detector(Box::new(TelemetryResourceDetector))
        .with_detector(Box::new(LambdaResourceDetector))
        .with_attributes(
            attributes
                .into_iter()
                .map(|(key, value)| KeyValue::new(key, value)),
        )
        .with_service_name(service)
        .build())
}

/// A signal's destination: its own URL as written, or the base URL plus the
/// signal's path, carrying the shared headers overlaid with its own.
fn destination(
    base: Option<&str>,
    path: &str,
    own: Option<&str>,
    shared: &HashMap<String, String>,
    headers: Option<&str>,
) -> Result<Option<Destination>> {
    let url = own
        .map(str::to_owned)
        .or_else(|| base.map(|base| format!("{}/{path}", base.trim_end_matches('/'))));
    let Some(url) = url else {
        return Ok(None);
    };

    let mut merged = shared.clone();
    merged.extend(pairs(headers)?);
    Ok(Some(Destination {
        url,
        headers: merged,
    }))
}

/// The OTLP convention for headers and resource attributes: `key=value,key=value`
/// with percent-encoded parts.
fn pairs(raw: Option<&str>) -> Result<HashMap<String, String>> {
    raw.unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|pair| !pair.is_empty())
        .map(|pair| {
            let (key, value) = pair.split_once('=').context("a pair has no `=`")?;
            let decode = |part: &str| {
                percent_decode_str(part.trim())
                    .decode_utf8()
                    .map(std::borrow::Cow::into_owned)
            };
            Ok((decode(key)?, decode(value)?))
        })
        .collect()
}
