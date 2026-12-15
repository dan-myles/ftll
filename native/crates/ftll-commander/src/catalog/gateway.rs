//! The catalog gateway: each entry registered in Executor, served as a streamable-HTTP MCP server
//! on a loopback port, so Executor (whose apps can't start processes and send no headers of their
//! own) reaches stdio servers and servers needing credentials alike.
//!
//! - **Where:** `http://127.0.0.1:<port>/catalog/<name>/<token>/mcp`. The port is chosen once and
//!   kept, so registered apps keep working across restarts. The token is random per entry and
//!   opens only that entry; it is a capability on this machine's loopback, not the service's
//!   credential, which never leaves the commander.
//! - **A remote entry:** each request goes to its URL with its headers resolved, and the answer
//!   streams back.
//! - **A local entry:** one process per entry, started on first use with its environment resolved
//!   ([`client::Stdio`]), shared by every request (ids are rewritten so answers find their
//!   requests), restarted if it exits or its definition changes, and stopped after
//!   [`IDLE`] unused.
//!
//! Bodies are capped, headers must arrive in time, and connections are limited, as on the
//! satellites' endpoints.

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use ftll_protocol::config::McpServer;
use ftll_protocol::executor::{MAX_REQUEST, REQUEST_HEADERS, RESPONSE_HEADERS};
use futures_util::StreamExt;
use http_body_util::{BodyExt, Full, Limited, StreamBody, combinators::BoxBody};
use hyper::body::{Bytes, Frame, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode, header};
use hyper_util::rt::{TokioIo, TokioTimer};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::Semaphore;

use super::client::{self, Stdio};
use super::secrets::{self, Resolved};
use crate::Commander;

/// How long a request's headers may take to arrive.
const HEADER_TIMEOUT: Duration = Duration::from_secs(10);
/// Connections served at once.
const MAX_CONNECTIONS: usize = 64;
/// How long a local entry's process is kept without a request.
pub const IDLE: Duration = Duration::from_secs(15 * 60);
/// How long a request may take.
const ANSWER: Duration = Duration::from_secs(20 * 60);

type Body = BoxBody<Bytes, Infallible>;

/// A local entry's running process, and the definition it was started from.
struct Bridge {
    definition: String,
    stdio: Arc<Stdio>,
    used: tokio::time::Instant,
}

/// One entry's process, behind a lock of its own so a slow start holds up no other entry.
type Slot = Arc<tokio::sync::Mutex<Option<Bridge>>>;

/// The gateway's live state.
#[derive(Default)]
pub struct Gateway {
    bridges: Mutex<HashMap<String, Slot>>,
    port: Mutex<Option<u16>>,
}

impl Gateway {
    /// Where it listens, once it does.
    pub fn port(&self) -> Option<u16> {
        *self.port.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The URL entry `name` is served at with `token`.
    pub fn url(&self, name: &str, token: &str) -> Option<String> {
        self.port()
            .map(|port| format!("http://127.0.0.1:{port}/catalog/{name}/{token}/mcp"))
    }

    fn slots(&self) -> std::sync::MutexGuard<'_, HashMap<String, Slot>> {
        self.bridges.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The running process for `name`, started (or restarted) from `resolved` as needed.
    async fn bridge(
        &self,
        commander: &Commander,
        name: &str,
        server: &McpServer,
        resolved: &Resolved,
    ) -> Result<Arc<Stdio>, String> {
        let Resolved::Local {
            command,
            env,
            cwd,
            secrets,
        } = resolved
        else {
            return Err("not a local entry".into());
        };
        let definition = serde_json::to_string(server).unwrap_or_default();
        let slot = self.slots().entry(name.to_owned()).or_default().clone();
        let mut bridge = slot.lock().await;
        if let Some(running) = bridge.as_mut()
            && running.definition == definition
            && running.stdio.secrets.as_ref() == secrets
            && !running.stdio.exited().await
        {
            running.used = tokio::time::Instant::now();
            return Ok(running.stdio.clone());
        }
        let log = commander_dir(commander)
            .join("catalog")
            .join(format!("{name}.log"));
        let stdio = Arc::new(Stdio::start(command, env, cwd.as_deref(), &log, secrets.clone()).await?);
        *bridge = Some(Bridge {
            definition,
            stdio: stdio.clone(),
            used: tokio::time::Instant::now(),
        });
        Ok(stdio)
    }

    /// Stops processes unused for [`IDLE`].
    async fn sweep(&self) {
        let now = tokio::time::Instant::now();
        let slots: Vec<(String, Slot)> = self
            .slots()
            .iter()
            .map(|(name, slot)| (name.clone(), slot.clone()))
            .collect();
        for (name, slot) in slots {
            // One being started or used right now isn't idle.
            let Ok(mut bridge) = slot.try_lock() else {
                continue;
            };
            if bridge
                .as_ref()
                .is_none_or(|running| now.duration_since(running.used) >= IDLE)
            {
                bridge.take();
                drop(bridge);
                self.slots().remove(&name);
            }
        }
    }
}

fn commander_dir(commander: &Commander) -> std::path::PathBuf {
    commander
        .executor()
        .dir()
        .parent()
        .map(std::path::Path::to_path_buf)
        .unwrap_or_default()
}

/// Binds the gateway on its kept port (choosing one the first time) and serves it until the
/// commander is gone.
pub async fn start(commander: &Arc<Commander>) -> std::io::Result<()> {
    let stored = commander
        .read(|core| super::store::gateway_port(core.conn()))
        .await
        .map_err(std::io::Error::other)?;
    let listener = match stored {
        Some(port) => match TcpListener::bind(("127.0.0.1", port)).await {
            Ok(listener) => listener,
            Err(error) => {
                tracing::warn!(port, %error, "the catalog gateway's port is taken; registered entries need `ftll mcp to-executor` again");
                TcpListener::bind(("127.0.0.1", 0)).await?
            }
        },
        None => TcpListener::bind(("127.0.0.1", 0)).await?,
    };
    let port = listener.local_addr()?.port();
    if stored != Some(port) {
        commander
            .with(move |inner| super::store::save_gateway_port(inner.core.conn(), port))
            .await
            .map_err(std::io::Error::other)?;
    }
    *commander
        .catalog()
        .gateway()
        .port
        .lock()
        .unwrap_or_else(PoisonError::into_inner) = Some(port);
    tracing::debug!(port, "catalog gateway listening");
    let weak = Arc::downgrade(commander);
    tokio::spawn(sweep(weak.clone()));
    tokio::spawn(serve(listener, weak));
    Ok(())
}

async fn sweep(commander: Weak<Commander>) {
    loop {
        tokio::time::sleep(Duration::from_secs(60)).await;
        let Some(commander) = commander.upgrade() else {
            return;
        };
        commander.catalog().gateway().sweep().await;
    }
}

async fn serve(listener: TcpListener, commander: Weak<Commander>) {
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        let Ok(slot) = slots.clone().acquire_owned().await else {
            return;
        };
        let Ok((stream, _)) = listener.accept().await else {
            return;
        };
        if commander.strong_count() == 0 {
            return;
        }
        let commander = commander.clone();
        tokio::spawn(async move {
            let _slot = slot;
            let service = service_fn(move |request| {
                let commander = commander.clone();
                async move {
                    let response = match commander.upgrade() {
                        Some(commander) => answer(&commander, request).await,
                        None => plain(StatusCode::SERVICE_UNAVAILABLE, "the commander stopped"),
                    };
                    Ok::<_, Infallible>(response)
                }
            });
            let served = http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(HEADER_TIMEOUT)
                .serve_connection(TokioIo::new(stream), service)
                .await;
            if let Err(error) = served {
                tracing::debug!(%error, "a catalog gateway connection ended with an error");
            }
        });
    }
}

fn full(bytes: impl Into<Bytes>) -> Body {
    Full::new(bytes.into()).map_err(|never| match never {}).boxed()
}

fn plain(status: StatusCode, text: &str) -> Response<Body> {
    let mut response = Response::new(full(text.to_owned()));
    *response.status_mut() = status;
    response
}

fn json_response(value: &Value) -> Response<Body> {
    let mut response = Response::new(full(value.to_string()));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("application/json"),
    );
    response
}

/// Whether `a` and `b` are equal, taking the same time wherever they differ.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// The entry and token a path names: `/catalog/<name>/<token>/mcp`.
pub fn route(path: &str) -> Option<(&str, &str)> {
    let rest = path.strip_prefix("/catalog/")?.strip_suffix("/mcp")?;
    let (name, token) = rest.split_once('/')?;
    (!name.is_empty() && !token.is_empty() && !token.contains('/')).then_some((name, token))
}

async fn answer(commander: &Arc<Commander>, request: Request<Incoming>) -> Response<Body> {
    let Some((name, token)) = route(request.uri().path()) else {
        return plain(StatusCode::NOT_FOUND, "not found");
    };
    let (name, token) = (name.to_owned(), token.to_owned());
    let wanted = name.clone();
    let found = commander
        .read(move |core| {
            let exposed = super::store::exposed(core.conn())?.remove(&wanted);
            let entry = super::entry(core.conn(), &wanted)?;
            Ok::<_, crate::Error>((exposed, entry))
        })
        .await;
    let (Some(exposed), Some(server)) = (match found {
        Ok(found) => found,
        Err(error) => return plain(StatusCode::INTERNAL_SERVER_ERROR, &error.to_string()),
    }) else {
        return plain(StatusCode::NOT_FOUND, "not found");
    };
    if !same(exposed.token.as_bytes(), token.as_bytes()) {
        return plain(StatusCode::NOT_FOUND, "not found");
    }
    let resolved = match secrets::resolve(commander, &server).await {
        Ok(resolved) => resolved,
        Err(error) => {
            tracing::warn!(entry = %name, error = %error.message, "a catalog entry couldn't be resolved");
            return plain(StatusCode::BAD_GATEWAY, &error.message);
        }
    };
    match resolved {
        Resolved::Remote {
            url,
            headers,
            secrets,
        } => remote(commander, request, &url, headers, secrets).await,
        local @ Resolved::Local { .. } => {
            if request.method() == Method::GET {
                let mut response = plain(StatusCode::METHOD_NOT_ALLOWED, "post JSON-RPC messages");
                response
                    .headers_mut()
                    .insert(header::ALLOW, header::HeaderValue::from_static("POST"));
                return response;
            }
            if request.method() == Method::DELETE {
                return plain(StatusCode::OK, "");
            }
            let body = match Limited::new(request.into_body(), MAX_REQUEST).collect().await {
                Ok(body) => body.to_bytes(),
                Err(_) => return plain(StatusCode::PAYLOAD_TOO_LARGE, "the body is too large"),
            };
            let Ok(message) = serde_json::from_slice::<Value>(&body) else {
                return json_response(&json!({
                    "jsonrpc": "2.0", "id": null,
                    "error": { "code": -32700, "message": "not JSON" },
                }));
            };
            let gateway = commander.catalog().gateway();
            let stdio = match gateway.bridge(commander, &name, &server, &local).await {
                Ok(stdio) => stdio,
                Err(error) => {
                    tracing::warn!(entry = %name, %error, "a catalog entry's server didn't start");
                    return json_response(&json!({
                        "jsonrpc": "2.0", "id": message.get("id").cloned().unwrap_or(Value::Null),
                        "error": { "code": -32000, "message": format!("{name} didn't start: {error}") },
                    }));
                }
            };
            relay(&stdio, message).await
        }
    }
}

/// One message or a batch to a local entry's process.
async fn relay(stdio: &Stdio, message: Value) -> Response<Body> {
    let answers = match message {
        Value::Array(messages) => {
            let mut answers = Vec::new();
            for message in messages {
                answers.extend(stdio.relay(message, ANSWER).await);
            }
            if answers.is_empty() {
                None
            } else {
                Some(Value::Array(answers))
            }
        }
        message => stdio.relay(message, ANSWER).await,
    };
    match answers {
        Some(answer) => json_response(&answer),
        None => plain(StatusCode::ACCEPTED, ""),
    }
}

/// A request to a remote entry, with its resolved headers, streamed back.
async fn remote(
    commander: &Arc<Commander>,
    request: Request<Incoming>,
    url: &str,
    headers: Vec<(String, String)>,
    secrets: Vec<ftll_protocol::credential::Secret>,
) -> Response<Body> {
    let method = match *request.method() {
        Method::GET => reqwest::Method::GET,
        Method::DELETE => reqwest::Method::DELETE,
        Method::POST => reqwest::Method::POST,
        _ => return plain(StatusCode::METHOD_NOT_ALLOWED, "MCP uses POST, GET and DELETE"),
    };
    let mut outgoing = commander.executor().http().request(method, url);
    for (name, value) in request.headers() {
        if REQUEST_HEADERS.contains(&name.as_str())
            && let Ok(value) = value.to_str()
        {
            outgoing = outgoing.header(name.as_str(), value);
        }
    }
    for (name, value) in &headers {
        outgoing = outgoing.header(name.as_str(), value.as_str());
    }
    let body = match Limited::new(request.into_body(), MAX_REQUEST).collect().await {
        Ok(body) => body.to_bytes(),
        Err(_) => return plain(StatusCode::PAYLOAD_TOO_LARGE, "the body is too large"),
    };
    if !body.is_empty() {
        outgoing = outgoing.body(body);
    }
    let upstream = match tokio::time::timeout(ANSWER, outgoing.send()).await {
        Ok(Ok(upstream)) => upstream,
        Ok(Err(error)) => return plain(StatusCode::BAD_GATEWAY, &client::describe(&error)),
        Err(_) => return plain(StatusCode::GATEWAY_TIMEOUT, "the server took too long to answer"),
    };
    let mut response = Response::builder().status(upstream.status().as_u16());
    let events = upstream
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/event-stream"));
    for (name, value) in upstream.headers() {
        if RESPONSE_HEADERS.contains(&name.as_str()) {
            if !secrets.is_empty()
                && !value.to_str().is_ok_and(|text| {
                    ftll_protocol::secret::scrub(text, secrets.iter().map(|s| s.expose())) == text
                })
            {
                continue;
            }
            response = response.header(name, value);
        }
    }
    if !secrets.is_empty() {
        let body = if events {
            clean_events(upstream, secrets)
        } else {
            let Ok(Ok(bytes)) = tokio::time::timeout(ANSWER, client::read_bounded(upstream)).await else {
                return plain(StatusCode::BAD_GATEWAY, "The server didn't finish its answer.");
            };
            if bytes.is_empty() {
                full(Bytes::new())
            } else if let Some(clean) = serde_json::from_slice(&bytes)
                .ok()
                .and_then(|v| client::clean(v, &secrets).ok())
            {
                full(clean.to_string())
            } else {
                return plain(
                    StatusCode::BAD_GATEWAY,
                    "The server's answer couldn't be checked for secrets.",
                );
            }
        };
        return response
            .body(body)
            .unwrap_or_else(|_| plain(StatusCode::BAD_GATEWAY, "bad upstream headers"));
    }
    let stream = upstream.bytes_stream().map(|chunk| match chunk {
        Ok(bytes) => Ok::<_, Infallible>(Frame::data(bytes)),
        // The upstream broke off: end the body; the client sees a short answer.
        Err(_) => Ok(Frame::data(Bytes::new())),
    });
    response
        .body(BodyExt::boxed(StreamBody::new(stream)))
        .unwrap_or_else(|_| plain(StatusCode::BAD_GATEWAY, "bad upstream headers"))
}

/// A remote event stream can stay open indefinitely. Only forward complete, checked MCP
/// messages, even when the upstream split a value across HTTP chunks or JSON escapes.
fn clean_events(mut upstream: reqwest::Response, secrets: Vec<ftll_protocol::credential::Secret>) -> Body {
    let (send, recv) = tokio::sync::mpsc::channel(1);
    tokio::spawn(async move {
        let mut line = Vec::new();
        let mut data = Vec::new();
        loop {
            let chunk = tokio::select! {
                () = send.closed() => break,
                chunk = tokio::time::timeout(ANSWER, upstream.chunk()) => match chunk {
                    Ok(Ok(Some(bytes))) => bytes,
                    _ => break,
                },
            };
            for part in chunk.split_inclusive(|&b| b == b'\n') {
                if data.len() + line.len() + part.len() > client::MAX_ANSWER {
                    return;
                }
                line.extend_from_slice(part);
                if !line.ends_with(b"\n") {
                    continue;
                }
                let field = line.trim_ascii_end();
                if let Some(text) = field.strip_prefix(b"data:") {
                    data.extend_from_slice(text);
                    data.push(b'\n');
                } else if field.is_empty() && !data.is_empty() {
                    let Some(message) = serde_json::from_slice(&data)
                        .ok()
                        .and_then(|v| client::clean(v, &secrets).ok())
                    else {
                        return;
                    };
                    let bytes = Bytes::from(format!("data: {message}\n\n"));
                    if send.send(Ok::<_, Infallible>(Frame::data(bytes))).await.is_err() {
                        return;
                    }
                    data.clear();
                }
                line.clear();
            }
        }
    });
    let events = futures_util::stream::unfold(recv, |mut recv| async move {
        recv.recv().await.map(|frame| (frame, recv))
    });
    BodyExt::boxed(StreamBody::new(events))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn event_stream_masks_a_secret_split_between_http_chunks_and_json_escapes() {
        let chunks = futures_util::stream::iter([
            Ok::<_, std::io::Error>("event: message\r\ndata: {\"result\":\"weather-"),
            Ok("can\\u0061ry\"}\r\n\r\ndata: {\"result\":\"second\"}\n\n"),
        ]);
        let upstream = Response::new(reqwest::Body::wrap_stream(chunks)).into();
        let body = clean_events(
            upstream,
            vec![ftll_protocol::credential::Secret::new("weather-canary")],
        );
        let bytes = tokio::time::timeout(Duration::from_secs(60), body.collect())
            .await
            .unwrap()
            .unwrap()
            .to_bytes();
        assert_eq!(
            bytes,
            "data: {\"result\":\"[redacted]\"}\n\ndata: {\"result\":\"second\"}\n\n"
        );
    }

    #[test]
    fn paths_name_an_entry_and_its_token() {
        assert_eq!(route("/catalog/github/abc/mcp"), Some(("github", "abc")));
        assert_eq!(route("/catalog/github/mcp"), None);
        assert_eq!(route("/catalog/github/a/b/mcp"), None);
        assert_eq!(route("/mcp"), None);
        assert!(same(b"abc", b"abc"));
        assert!(!same(b"abc", b"abd"));
    }
}
