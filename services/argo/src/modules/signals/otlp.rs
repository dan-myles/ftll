//! Client OTLP batches, from browsers and the native app, made safe to store
//! beside the server's own.
//!
//! Anything can post here, so nothing a batch says about who sent it is
//! kept. Every span and log record keeps only attributes under the prefixes
//! below, loses its span events, and is capped in count and size. Argo then
//! stamps what it knows itself: the service is `browser` or `native`, by how
//! the request came, the stage is Argo's, and the visitor comes from the
//! request's cookies or baggage, never the body. A client's clock can be
//! hours off after a device sleeps, so a batch whose newest timestamp is more
//! than a minute from Argo's clock is shifted to it.

use chrono::Utc;
use opentelemetry_proto::tonic::collector::logs::v1::ExportLogsServiceRequest;
use opentelemetry_proto::tonic::collector::trace::v1::ExportTraceServiceRequest;
use opentelemetry_proto::tonic::common::v1::any_value::Value;
use opentelemetry_proto::tonic::common::v1::{AnyValue, KeyValue};
use opentelemetry_proto::tonic::resource::v1::Resource;

/// Attribute prefixes a client may set. Identity (`enduser.*`, `session.*`)
/// and deployment attributes are Argo's to stamp.
const KEPT: [&str; 12] = [
    "browser.",
    "app.",
    "error.type",
    "exception.",
    "http.",
    "server.",
    "url.",
    "user_agent.",
    "network.",
    "sentry.event_id",
    "event.name",
    "code.",
];

/// Resource attributes a client may set, besides the ones Argo stamps: the
/// browser, or the native app's device and operating system.
const RESOURCE: [&str; 5] = [
    "browser.",
    "user_agent.",
    "telemetry.sdk.",
    "device.",
    "os.",
];

/// Spans or log records kept from one batch.
const ITEMS: usize = 512;

/// Attributes kept on one span, log record, or resource.
const ATTRIBUTES: usize = 64;

/// Characters kept of one string value or name.
const LENGTH: usize = 1024;

/// Span links kept on one span.
const LINKS: usize = 8;

/// How far a batch's clock may drift before it is corrected.
const SKEW: i128 = 60 * 1_000_000_000;

/// What Argo, not the client, says about a batch.
pub(super) struct Stamp {
    /// `service.name`: `browser` or `native`, by how the request came.
    pub(super) service: &'static str,
    /// Argo's own `deployment.*` resource attributes: the kind of environment
    /// and the stage.
    pub(super) deployment: Vec<(String, String)>,
    /// `enduser.pseudo.id`, `session.id`, and any `session.previous_id`,
    /// from the request's cookies or baggage.
    pub(super) visitor: Vec<(&'static str, String)>,
}

/// Clean a trace batch, and report whether anything is left to forward.
pub(super) fn spans(batch: &mut ExportTraceServiceRequest, stamp: &Stamp) -> bool {
    let mut left = ITEMS;
    batch.resource_spans.retain_mut(|group| {
        resource(&mut group.resource, stamp);
        group.scope_spans.retain_mut(|scope| {
            scope
                .spans
                .retain(|span| span.trace_id.len() == 16 && span.span_id.len() == 8);
            scope.spans.truncate(left);
            left -= scope.spans.len();
            for span in &mut scope.spans {
                truncate(&mut span.name);
                keep(&mut span.attributes, &KEPT);
                span.attributes.extend(visitor(stamp));
                span.events.clear();
                span.dropped_events_count = 0;
                span.links.truncate(LINKS);
            }
            !scope.spans.is_empty()
        });
        !group.scope_spans.is_empty()
    });

    let newest = batch
        .resource_spans
        .iter()
        .flat_map(|group| &group.scope_spans)
        .flat_map(|scope| &scope.spans)
        .map(|span| span.end_time_unix_nano)
        .max();
    if let Some(shift) = newest.and_then(skew) {
        for span in batch
            .resource_spans
            .iter_mut()
            .flat_map(|group| &mut group.scope_spans)
            .flat_map(|scope| &mut scope.spans)
        {
            span.start_time_unix_nano = shifted(span.start_time_unix_nano, shift);
            span.end_time_unix_nano = shifted(span.end_time_unix_nano, shift);
        }
    }
    !batch.resource_spans.is_empty()
}

/// Clean a log batch, and report whether anything is left to forward.
pub(super) fn records(batch: &mut ExportLogsServiceRequest, stamp: &Stamp) -> bool {
    let mut left = ITEMS;
    batch.resource_logs.retain_mut(|group| {
        resource(&mut group.resource, stamp);
        group.scope_logs.retain_mut(|scope| {
            scope.log_records.truncate(left);
            left -= scope.log_records.len();
            for record in &mut scope.log_records {
                truncate(&mut record.event_name);
                if let Some(AnyValue {
                    value: Some(Value::StringValue(body)),
                }) = &mut record.body
                {
                    truncate(body);
                }
                keep(&mut record.attributes, &KEPT);
                record.attributes.extend(visitor(stamp));
            }
            !scope.log_records.is_empty()
        });
        !group.scope_logs.is_empty()
    });

    let newest = batch
        .resource_logs
        .iter()
        .flat_map(|group| &group.scope_logs)
        .flat_map(|scope| &scope.log_records)
        .map(|record| record.time_unix_nano.max(record.observed_time_unix_nano))
        .max();
    if let Some(shift) = newest.and_then(skew) {
        for record in batch
            .resource_logs
            .iter_mut()
            .flat_map(|group| &mut group.scope_logs)
            .flat_map(|scope| &mut scope.log_records)
        {
            record.time_unix_nano = shifted(record.time_unix_nano, shift);
            record.observed_time_unix_nano = shifted(record.observed_time_unix_nano, shift);
        }
    }
    !batch.resource_logs.is_empty()
}

/// Keep the client's own resource attributes, then stamp the service and
/// Argo's deployment. A version is kept only if it looks like the commit the
/// client was built from.
fn resource(resource: &mut Option<Resource>, stamp: &Stamp) {
    let resource = resource.get_or_insert_with(Resource::default);
    let version = resource
        .attributes
        .iter()
        .find(|attribute| attribute.key == "service.version")
        .and_then(|attribute| text(attribute.value.as_ref()))
        .filter(|version| commit(version))
        .map(str::to_owned);

    keep(&mut resource.attributes, &RESOURCE);
    resource.dropped_attributes_count = 0;
    resource
        .attributes
        .push(string("service.name", stamp.service));
    if let Some(version) = version {
        resource
            .attributes
            .push(string("service.version", &version));
    }
    resource.attributes.extend(
        stamp
            .deployment
            .iter()
            .map(|(key, value)| string(key, value)),
    );
}

/// Keep at most `ATTRIBUTES` attributes under `prefixes`, with string values
/// capped at `LENGTH` characters.
fn keep(attributes: &mut Vec<KeyValue>, prefixes: &[&str]) {
    attributes.retain(|attribute| {
        prefixes
            .iter()
            .any(|prefix| attribute.key.starts_with(prefix))
    });
    attributes.truncate(ATTRIBUTES);
    for attribute in attributes.iter_mut() {
        if let Some(AnyValue {
            value: Some(Value::StringValue(value)),
        }) = &mut attribute.value
        {
            truncate(value);
        }
    }
}

fn visitor(stamp: &Stamp) -> impl Iterator<Item = KeyValue> + '_ {
    stamp.visitor.iter().map(|(key, value)| string(key, value))
}

/// How far to move a batch whose newest timestamp is `newest`, if it drifted.
fn skew(newest: u64) -> Option<i128> {
    let now = i128::from(Utc::now().timestamp_nanos_opt()?);
    let shift = now - i128::from(newest);
    (newest > 0 && shift.abs() > SKEW).then_some(shift)
}

fn shifted(time: u64, shift: i128) -> u64 {
    if time == 0 {
        return 0;
    }
    u64::try_from((i128::from(time) + shift).max(0)).unwrap_or(0)
}

/// A git commit, possibly marked as built from uncommitted changes.
fn commit(version: &str) -> bool {
    let hash = version.strip_suffix("-dirty").unwrap_or(version);
    (7..=40).contains(&hash.len()) && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn text(value: Option<&AnyValue>) -> Option<&str> {
    match value?.value.as_ref()? {
        Value::StringValue(text) => Some(text),
        _ => None,
    }
}

fn truncate(text: &mut String) {
    if let Some((index, _)) = text.char_indices().nth(LENGTH) {
        text.truncate(index);
    }
}

fn string(key: &str, value: &str) -> KeyValue {
    KeyValue {
        key: key.to_owned(),
        value: Some(AnyValue {
            value: Some(Value::StringValue(value.to_owned())),
        }),
        ..KeyValue::default()
    }
}
