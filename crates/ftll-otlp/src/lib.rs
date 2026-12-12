//! Local-only OpenTelemetry export (N3/S5). FTLL collects nothing about how it is used; this is
//! for a person who runs their own collector (Jaeger, an OpenTelemetry Collector, Grafana Alloy)
//! on the commander's machine and wants to see what the commander does.
//!
//! - [`layer`] is a `tracing` layer both commander entry points install, filtered on its own: FTLL's
//!   spans at info and up and its warnings, whatever `RUST_LOG` says. Until [`set`] names a
//!   receiver it does nothing past one relaxed atomic load per callback.
//! - With a receiver set, each closed span goes out as an OTLP span (its name, or its
//!   `otel.name` field; its fields as attributes; `otel.status_code = "ERROR"` marks a failure),
//!   and each warning or error as an OTLP log record inside the span it happened in.
//! - One thread sends them in batches, as OTLP/HTTP JSON (`POST {path}/v1/traces` and
//!   `/v1/logs`). It also samples process and volume metrics on Unix, sent to `/v1/metrics`.
//!   Everything goes over plain HTTP to a loopback address only
//!   ([`ftll_protocol::settings::otlp_endpoint`] refuses anything else). The queue is bounded:
//!   when the receiver is slow or gone, new items are dropped, never waited for.
//! - `DO_NOT_TRACK=1` or `OTEL_SDK_DISABLED=true` keeps it off whatever is set.
//!
//! The exporter never logs through `tracing` itself: that would feed its own queue.

use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ftll_protocol::settings::OtlpEndpoint;
use serde_json::{Value, json};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::Context;
use tracing_subscriber::registry::LookupSpan;

/// Items waiting to be sent, at most.
const QUEUE: usize = 4096;
/// Items sent in one request, at most.
const BATCH: usize = 256;
/// How long a batch waits to fill before it goes.
const LINGER: Duration = Duration::from_millis(500);
/// How long connecting to, writing to and hearing from the receiver may take.
const PATIENCE: Duration = Duration::from_secs(2);

#[cfg(unix)]
mod metrics;

#[derive(PartialEq, Eq)]
struct Destination {
    endpoint: OtlpEndpoint,
    dir: PathBuf,
}

/// What the exporter knows, for the process.
struct Export {
    on: AtomicBool,
    endpoint: RwLock<Option<Arc<Destination>>>,
    queue: OnceLock<SyncSender<(Arc<Destination>, Item)>>,
    sent: AtomicU64,
    dropped: AtomicU64,
    failed: Mutex<Option<String>>,
}

fn export() -> &'static Export {
    static EXPORT: OnceLock<Export> = OnceLock::new();
    EXPORT.get_or_init(|| Export {
        on: AtomicBool::new(false),
        endpoint: RwLock::new(None),
        queue: OnceLock::new(),
        sent: AtomicU64::new(0),
        dropped: AtomicU64::new(0),
        failed: Mutex::new(None),
    })
}

/// Whether the environment asks for no telemetry at all.
fn opted_out() -> bool {
    let set = |name: &str, yes: &[&str]| {
        std::env::var(name).is_ok_and(|value| yes.iter().any(|y| value.trim().eq_ignore_ascii_case(y)))
    };
    set("DO_NOT_TRACK", &["1", "true"]) || set("OTEL_SDK_DISABLED", &["true", "1"])
}

/// Sends to `endpoint` from now on, or stops when `None`. Returns whether export is on: off when
/// `DO_NOT_TRACK` or `OTEL_SDK_DISABLED` says so.
pub fn set(endpoint: Option<OtlpEndpoint>, dir: &Path) -> bool {
    configure(endpoint.filter(|_| !opted_out()), dir)
}

fn configure(endpoint: Option<OtlpEndpoint>, dir: &Path) -> bool {
    let endpoint = endpoint.map(|endpoint| Destination {
        endpoint,
        dir: dir.to_owned(),
    });
    let export = export();
    let mut current = export.endpoint.write().unwrap_or_else(PoisonError::into_inner);
    if current.as_deref() == endpoint.as_ref() {
        return current.is_some();
    }
    if endpoint.is_some() && export.queue.get().is_none() {
        let (tx, rx) = sync_channel(QUEUE);
        if let Err(error) = std::thread::Builder::new()
            .name("ftll-otlp".into())
            .spawn(move || send_loop(rx))
        {
            *export.failed.lock().unwrap_or_else(PoisonError::into_inner) = Some(error.to_string());
            return false;
        }
        let _ = export.queue.set(tx);
    }
    *current = endpoint.map(Arc::new);
    export.on.store(current.is_some(), Ordering::Release);
    // Start sampling even on an idle commander. A full queue already wakes the sender.
    if let Some(receiver) = current.as_ref()
        && let Some(tx) = export.queue.get()
    {
        let _ = tx.try_send((receiver.clone(), Item::Wake));
    }
    current.is_some()
}

// Each change creates a fresh Arc. Even re-enabling the same address starts a new batch.
fn receiver_now() -> Option<Arc<Destination>> {
    if !enabled() {
        return None;
    }
    export()
        .endpoint
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

fn active(receiver: &Arc<Destination>) -> bool {
    receiver_now().is_some_and(|current| Arc::ptr_eq(&current, receiver))
}

/// Whether spans and warnings are being sent now. Cheap: callers check it before building
/// anything only an exporter would read.
pub fn enabled() -> bool {
    export().on.load(Ordering::Acquire)
}

/// What the exporter has done since the process started.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Status {
    pub sent: u64,
    pub dropped: u64,
    /// Why the last request didn't reach the receiver, when it didn't.
    pub failed: Option<String>,
}

pub fn status() -> Status {
    let export = export();
    Status {
        sent: export.sent.load(Ordering::Relaxed),
        dropped: export.dropped.load(Ordering::Relaxed),
        failed: export
            .failed
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone(),
    }
}

enum Item {
    Wake,
    Span(Value),
    Log(Value),
}

fn enqueue(receiver: Arc<Destination>, item: Item) {
    let export = export();
    let Some(tx) = export.queue.get() else { return };
    if tx.try_send((receiver, item)).is_err() {
        export.dropped.fetch_add(1, Ordering::Relaxed);
    }
}

fn send_loop(rx: Receiver<(Arc<Destination>, Item)>) {
    let mut sampled: Option<(Arc<Destination>, Instant)> = None;
    loop {
        // Check the deadline between batches too. Continuous command traffic
        // must not defer sampling, and a full queue can lose the wake message.
        let (mut destination, first) = if let Some(receiver) = receiver_now().filter(|_| cfg!(unix)) {
            let Some((_, at)) = sampled
                .as_ref()
                .filter(|(old, at)| Arc::ptr_eq(old, &receiver) && *at > Instant::now())
            else {
                sample(&receiver);
                sampled = Some((receiver, Instant::now() + SAMPLE_INTERVAL));
                continue;
            };
            match rx.recv_timeout(at.saturating_duration_since(Instant::now())) {
                Ok(message) => message,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            }
        } else {
            sampled = None;
            let Ok(message) = rx.recv() else { break };
            message
        };
        let (mut spans, mut logs) = (Vec::new(), Vec::new());
        let deadline = Instant::now() + LINGER;
        let mut next = Some((destination.clone(), first));
        while let Some((receiver, item)) = next {
            if active(&receiver) {
                if !Arc::ptr_eq(&receiver, &destination) {
                    spans.clear();
                    logs.clear();
                    destination = receiver;
                }
                match item {
                    Item::Wake => {}
                    Item::Span(span) => spans.push(span),
                    Item::Log(log) => logs.push(log),
                }
            }
            if spans.len() + logs.len() >= BATCH || Instant::now() >= deadline {
                break;
            }
            next = rx
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .ok();
        }
        if !spans.is_empty() && active(&destination) {
            let body = json!({"resourceSpans": [{
                "resource": resource(),
                "scopeSpans": [{"scope": {"name": "ftll"}, "spans": spans}],
            }]});
            post(&destination.endpoint, "/v1/traces", &body);
        }
        if !logs.is_empty() && active(&destination) {
            let body = json!({"resourceLogs": [{
                "resource": resource(),
                "scopeLogs": [{"scope": {"name": "ftll"}, "logRecords": logs}],
            }]});
            post(&destination.endpoint, "/v1/logs", &body);
        }
    }
}

const SAMPLE_INTERVAL: Duration = Duration::from_secs(30);

fn sample(receiver: &Arc<Destination>) {
    #[cfg(not(unix))]
    let _ = receiver;
    #[cfg(unix)]
    {
        let metrics = metrics::read(&receiver.dir);
        if !metrics.is_empty() && active(receiver) {
            let body = json!({"resourceMetrics": [{
                "resource": resource(),
                "scopeMetrics": [{"scope": {"name": "ftll"}, "metrics": metrics}],
            }]});
            post(&receiver.endpoint, "/v1/metrics", &body);
        }
    }
}

fn resource() -> Value {
    json!({"attributes": [
        attribute("service.name", "ftll"),
        attribute("service.version", env!("CARGO_PKG_VERSION")),
    ]})
}

fn attribute(key: &str, value: &str) -> Value {
    json!({"key": key, "value": {"stringValue": value}})
}

/// One HTTP/1.1 request to the receiver; its outcome is counted, never logged.
fn post(endpoint: &OtlpEndpoint, signal: &str, body: &Value) {
    let export = export();
    let items = body
        .pointer("/resourceSpans/0/scopeSpans/0/spans")
        .or_else(|| body.pointer("/resourceLogs/0/scopeLogs/0/logRecords"))
        .or_else(|| body.pointer("/resourceMetrics/0/scopeMetrics/0/metrics"))
        .and_then(Value::as_array)
        .map_or(0, Vec::len) as u64;
    match request(endpoint, signal, body) {
        Ok(()) => {
            export.sent.fetch_add(items, Ordering::Relaxed);
            *export.failed.lock().unwrap_or_else(PoisonError::into_inner) = None;
        }
        Err(why) => {
            export.dropped.fetch_add(items, Ordering::Relaxed);
            *export.failed.lock().unwrap_or_else(PoisonError::into_inner) = Some(why);
        }
    }
}

fn request(endpoint: &OtlpEndpoint, signal: &str, body: &Value) -> Result<(), String> {
    let host = if endpoint.host.contains(':') {
        format!("[{}]", endpoint.host)
    } else {
        endpoint.host.clone()
    };
    // Never consult DNS, proxies or redirects. localhost can listen on either loopback address.
    const V4: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
    const V6: IpAddr = IpAddr::V6(Ipv6Addr::LOCALHOST);
    let addresses: &[IpAddr] = match endpoint.host.as_str() {
        "localhost" => &[V4, V6],
        "127.0.0.1" => &[V4],
        "::1" => &[V6],
        _ => return Err("The receiver must be local".into()),
    };
    let mut connected = None;
    for address in addresses {
        let result = TcpStream::connect_timeout(&SocketAddr::new(*address, endpoint.port), PATIENCE);
        let ok = result.is_ok();
        connected = Some(result);
        if ok {
            break;
        }
    }
    let mut stream = connected
        .expect("at least one loopback address")
        .map_err(|error| format!("{host}:{}: {error}", endpoint.port))?;
    stream
        .set_write_timeout(Some(PATIENCE))
        .and_then(|()| stream.set_read_timeout(Some(PATIENCE)))
        .map_err(|error| error.to_string())?;
    let body = body.to_string();
    let head = format!(
        "POST {}{signal} HTTP/1.1\r\nHost: {host}:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        endpoint.path,
        endpoint.port,
        body.len()
    );
    stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(body.as_bytes()))
        .map_err(|error| format!("sending: {error}"))?;
    // A status line can arrive over several reads. Only the prefix and the code matter.
    let mut answer = [0u8; 12];
    stream
        .read_exact(&mut answer)
        .map_err(|error| format!("the answer: {error}"))?;
    let code = &answer[9..];
    if !matches!(&answer[..9], b"HTTP/1.0 " | b"HTTP/1.1 ") || !code.iter().all(u8::is_ascii_digit) {
        Err("Invalid HTTP response".into())
    } else if code[0] == b'2' {
        Ok(())
    } else {
        Err(format!("the receiver answered {}", String::from_utf8_lossy(code)))
    }
}

// Ids

/// 64 random-looking bits; unique per process is all OTLP needs from them.
fn next_id() -> u64 {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    static SEED: OnceLock<u64> = OnceLock::new();
    let seed = *SEED.get_or_init(|| {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64);
        nanos ^ (u64::from(std::process::id()) << 32)
    });
    // splitmix64
    let mut z = seed.wrapping_add(
        COUNTER
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_mul(0x9E37_79B9_7F4A_7C15),
    );
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (z ^ (z >> 31)).max(1)
}

fn nanos(at: SystemTime) -> String {
    at.duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos())
        .to_string()
}

// The layer

/// What a span carries until it closes.
struct Open {
    receiver: Arc<Destination>,
    name: String,
    trace: String,
    id: String,
    parent: Option<String>,
    start: SystemTime,
    fields: Fields,
}

#[derive(Default)]
struct Fields(Vec<(String, String)>);

impl Fields {
    fn put(&mut self, key: &str, mut value: String) {
        // Bound individual attributes as well as the number of queued records.
        value.truncate(value.floor_char_boundary(2048));
        match self.0.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = value,
            None => self.0.push((key.to_owned(), value)),
        }
    }

    fn take(&mut self, key: &str) -> Option<String> {
        let at = self.0.iter().position(|(k, _)| k == key)?;
        Some(self.0.remove(at).1)
    }

    fn attributes(&self) -> Vec<Value> {
        self.0.iter().map(|(k, v)| attribute(k, v)).collect()
    }
}

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.put(field.name(), value.to_owned());
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.put(field.name(), format!("{value:?}"));
    }
}

/// The exporter as a layer, without its filter: see [`layer`].
pub struct OtlpLayer;

/// The layer `ftll up` installs, with a filter of its own so the log level (`RUST_LOG`) never
/// decides what is exported: FTLL's own spans at info and above, and its warnings and errors.
pub fn layer<S>() -> impl Layer<S>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    let ours = tracing_subscriber::filter::filter_fn(|meta| {
        let level = *meta.level();
        meta.target().starts_with("ftll")
            && if meta.is_span() {
                level <= Level::INFO
            } else {
                level <= Level::WARN
            }
    });
    OtlpLayer.with_filter(ours)
}

impl<S> Layer<S> for OtlpLayer
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_new_span(&self, attrs: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
        let Some(receiver) = receiver_now() else { return };
        let Some(span) = ctx.span(id) else { return };
        let parent = span.parent().and_then(|parent| {
            parent
                .extensions()
                .get::<Open>()
                .filter(|open| Arc::ptr_eq(&receiver, &open.receiver))
                .map(|open| (open.trace.clone(), open.id.clone()))
        });
        let mut fields = Fields::default();
        attrs.record(&mut fields);
        let (trace, parent) = match parent {
            Some((trace, parent)) => (trace, Some(parent)),
            None => (format!("{:016x}{:016x}", next_id(), next_id()), None),
        };
        span.extensions_mut().insert(Open {
            receiver,
            name: span.name().to_owned(),
            trace,
            id: format!("{:016x}", next_id()),
            parent,
            start: SystemTime::now(),
            fields,
        });
    }

    fn on_record(&self, id: &Id, values: &Record<'_>, ctx: Context<'_, S>) {
        if let Some(span) = ctx.span(id)
            && let Some(open) = span.extensions_mut().get_mut::<Open>()
        {
            values.record(&mut open.fields);
        }
    }

    fn on_event(&self, event: &Event<'_>, ctx: Context<'_, S>) {
        let level = *event.metadata().level();
        let Some(receiver) = receiver_now() else { return };
        if level > Level::WARN {
            return;
        }
        let mut fields = Fields::default();
        event.record(&mut fields);
        let body = fields.take("message").unwrap_or_default();
        fields.put("code.namespace", event.metadata().target().to_owned());
        let (severity, text) = if level == Level::ERROR {
            (17, "ERROR")
        } else {
            (13, "WARN")
        };
        let mut record = json!({
            "timeUnixNano": nanos(SystemTime::now()),
            "severityNumber": severity,
            "severityText": text,
            "body": {"stringValue": body},
            "attributes": fields.attributes(),
        });
        if let Some(span) = ctx.event_span(event)
            && let Some(open) = span.extensions().get::<Open>()
            && Arc::ptr_eq(&receiver, &open.receiver)
        {
            record["traceId"] = Value::from(open.trace.clone());
            record["spanId"] = Value::from(open.id.clone());
        }
        enqueue(receiver, Item::Log(record));
    }

    fn on_close(&self, id: Id, ctx: Context<'_, S>) {
        let Some(span) = ctx.span(&id) else { return };
        let Some(mut open) = span.extensions_mut().remove::<Open>() else {
            return;
        };
        if !active(&open.receiver) {
            return;
        }
        let name = open.fields.take("otel.name").unwrap_or(open.name);
        let failed = open
            .fields
            .take("otel.status_code")
            .is_some_and(|code| code == "ERROR");
        let mut out = json!({
            "traceId": open.trace,
            "spanId": open.id,
            "name": name,
            // SPAN_KIND_SERVER: each is a request the commander answers.
            "kind": 2,
            "startTimeUnixNano": nanos(open.start),
            "endTimeUnixNano": nanos(SystemTime::now()),
            "attributes": open.fields.attributes(),
            "status": {"code": if failed { 2 } else { 1 }},
        });
        if let Some(parent) = open.parent {
            out["parentSpanId"] = Value::from(parent);
        }
        enqueue(open.receiver, Item::Span(out));
    }
}

#[cfg(test)]
mod tests {
    use std::io::BufRead;
    use std::net::TcpListener;

    use tracing_subscriber::layer::SubscriberExt;

    use super::*;

    /// A receiver on loopback: each request's path and JSON body, as it arrives.
    fn receiver() -> (u16, Receiver<(String, Value)>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { return };
                let mut reader = std::io::BufReader::new(stream);
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                let path = line.split_whitespace().nth(1).unwrap_or_default().to_owned();
                let mut length = 0;
                loop {
                    let mut header = String::new();
                    reader.read_line(&mut header).unwrap();
                    if header.trim().is_empty() {
                        break;
                    }
                    if let Some(n) = header.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                reader
                    .get_mut()
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n")
                    .unwrap();
                if tx.send((path, serde_json::from_slice(&body).unwrap())).is_err() {
                    return;
                }
            }
        });
        (port, rx)
    }

    #[test]
    fn spans_and_warnings_reach_a_local_receiver_and_nothing_goes_once_unset() {
        let (port, received) = receiver();
        let subscriber = tracing_subscriber::registry().with(layer());
        tracing::subscriber::with_default(subscriber, || {
            // Off: nothing is kept.
            tracing::info_span!("before").in_scope(|| tracing::warn!("not sent"));
            let local = |path| {
                ftll_protocol::settings::otlp_endpoint(&format!("http://127.0.0.1:{port}/{path}")).unwrap()
            };
            assert!(configure(local("old"), Path::new(".")));
            let old = tracing::info_span!("previous_receiver");
            assert!(configure(local("otlp"), Path::new(".")));
            drop(old);
            let request = tracing::info_span!(
                "command",
                otel.name = "machine.list",
                request = "r1",
                otel.status_code = tracing::field::Empty
            );
            request.in_scope(|| {
                tracing::info_span!("inner")
                    .in_scope(|| tracing::warn!(machine = "studio", "studio went quiet"));
                tracing::info!("an info event is not a log record");
            });
            request.record("otel.status_code", "ERROR");
            drop(request);
        });
        let wait = Duration::from_secs(60);
        let (mut spans, mut logs) = (Vec::new(), Vec::new());
        while spans.len() < 2 || logs.is_empty() {
            let (path, body) = received.recv_timeout(wait).expect("the receiver hears from FTLL");
            match path.as_str() {
                "/otlp/v1/traces" => spans.extend(
                    body.pointer("/resourceSpans/0/scopeSpans/0/spans")
                        .and_then(Value::as_array)
                        .unwrap()
                        .clone(),
                ),
                "/otlp/v1/logs" => logs.extend(
                    body.pointer("/resourceLogs/0/scopeLogs/0/logRecords")
                        .and_then(Value::as_array)
                        .unwrap()
                        .clone(),
                ),
                "/otlp/v1/metrics" | "/old/v1/metrics" => {}
                other => panic!("posted to {other}"),
            }
        }
        let named = |name: &str| {
            spans
                .iter()
                .find(|s| s["name"] == name)
                .unwrap_or_else(|| panic!("{name} in {spans:#?}"))
        };
        let (outer, inner) = (named("machine.list"), named("inner"));
        assert!(
            !spans.iter().any(|s| s["name"] == "before"),
            "nothing from before it was set"
        );
        assert_eq!(spans.len(), 2, "no old span sent to the new receiver");
        assert_eq!(inner["traceId"], outer["traceId"]);
        assert_eq!(inner["parentSpanId"], outer["spanId"]);
        assert_eq!(outer["status"]["code"], 2, "the request failed");
        assert!(
            outer["attributes"]
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a["key"] == "request")
        );
        assert_eq!(logs.len(), 1, "only the warning: {logs:#?}");
        assert_eq!(logs[0]["body"]["stringValue"], "studio went quiet");
        assert_eq!(logs[0]["spanId"], inner["spanId"]);
        assert_eq!(status().dropped, 0);

        // Unset: the layer stops at once.
        assert!(!set(None, Path::new(".")));
        tracing::subscriber::with_default(tracing_subscriber::registry().with(layer()), || {
            tracing::info_span!("after").in_scope(|| tracing::warn!("not sent either"));
        });
        assert!(!enabled());
    }
}
