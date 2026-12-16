//! The `executor` MCP server on this satellite: a loopback endpoint that tunnels every request to
//! the commander's Executor over the uplink. See `ftll_protocol::executor`.
//!
//! - **Attaching.** The endpoint is bound before `opencode serve` starts, which gets its address
//!   and bearer token as `FTLL_EXECUTOR_URL` and `FTLL_EXECUTOR_TOKEN`. The built-in loadout item
//!   `mcp:executor`, when the commander pushes it, names the server with those variables
//!   (`ftll_opencode::config`), so the loadout decides whether agents see it and the satellite
//!   decides where it is. The token opens only this tunnel: no Executor credential is ever here.
//! - **Tunnelling.** Each HTTP request (MCP's streamable transport: `POST`, `GET` for the server's
//!   stream, `DELETE` to end a session) goes up as `executor.mcp` with only MCP's own headers. The
//!   answer comes back whole, or streams from a lane as the commander relays it.
//! - **Who is calling.** A `tools/call` carries the calling session in `_meta`, which OpenCode
//!   sets; the satellite resolves it to the thread (as for FTLL's own tools) and the commander
//!   checks and logs it. A session that is no thread's is refused here.
//! - **No resends.** An Executor call may change something, and Executor keeps no receipt of ours,
//!   so a request whose link drops after it was sent is answered as uncertain, never sent again.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use ftll_backend::Backend;
use ftll_link::{Link, LinkError, Payload};
use ftll_protocol::Reply;
use ftll_protocol::executor::{MAX_REQUEST, McpRequest, McpResponse, REQUEST_HEADERS};
use ftll_protocol::machine::Uplink;
use futures_util::stream;
use http_body_util::{BodyExt, Full, Limited, StreamBody, combinators::BoxBody};
use hyper::body::{Bytes, Frame, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode, header};
use hyper_util::rt::{TokioIo, TokioTimer};
use serde_json::Value;
use tokio::net::TcpListener;
use tokio::sync::Semaphore;

use crate::mcp::{GRACE, Host, UplinkSlot};

/// How long a request may take on the commander: past Executor's longest wait.
pub const ANSWER: Duration = Duration::from_secs(21 * 60);
/// Connections served at once.
const MAX_CONNECTIONS: usize = 64;
/// How long a client has to send a request's headers.
const HEADER_TIMEOUT: Duration = Duration::from_secs(10);

type Body = BoxBody<Bytes, Infallible>;

/// What the satellite's endpoint says when there is no link to the commander.
pub const UNREACHABLE: &str = "FTLL's construct is unreachable from this machine right now, so Executor \
can't be reached and nothing ran. Retry in a moment.";

/// Serves the `executor` tunnel on `listener` for clients presenting `token`, resolving callers
/// with `host` and sending requests on `uplink`, until accepting fails.
pub async fn serve<B: Backend>(
    listener: TcpListener,
    token: String,
    host: Arc<Host<B>>,
    uplink: UplinkSlot,
) -> std::io::Result<()> {
    let state = Arc::new(State { token, host, uplink });
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        let Ok(slot) = slots.clone().acquire_owned().await else {
            return Ok(());
        };
        let (stream, _) = listener.accept().await?;
        let state = state.clone();
        tokio::spawn(async move {
            let _slot = slot;
            let service = service_fn(move |request| {
                let state = state.clone();
                async move { Ok::<_, Infallible>(answer(&state, request).await) }
            });
            let served = http1::Builder::new()
                .timer(TokioTimer::new())
                .header_read_timeout(HEADER_TIMEOUT)
                .serve_connection(TokioIo::new(stream), service)
                .await;
            if let Err(error) = served {
                tracing::debug!(%error, "an executor connection ended with an error");
            }
        });
    }
}

struct State<B> {
    token: String,
    host: Arc<Host<B>>,
    uplink: UplinkSlot,
}

fn full(bytes: impl Into<Bytes>) -> Body {
    Full::new(bytes.into()).map_err(|never| match never {}).boxed()
}

fn plain(status: StatusCode, text: &str) -> Response<Body> {
    let mut response = Response::new(full(text.to_owned()));
    *response.status_mut() = status;
    response
}

/// An `McpResponse` as an HTTP response, its body read from `link`'s lane when it streams.
async fn respond(response: McpResponse, link: Option<&Link>) -> Response<Body> {
    let body = match (&response.stream, link) {
        (Some(ticket), Some(link)) => match link.accept_lane(ticket).await {
            Ok(lane) => {
                // Dropping the body (the client went away) drops the lane, which resets it, and
                // the commander stops reading Executor's answer.
                let chunks = stream::unfold(lane, |mut lane| async move {
                    match lane.recv().await {
                        Ok(Some(data)) => Some((Ok::<_, Infallible>(Frame::data(Bytes::from(data))), lane)),
                        Ok(None) | Err(_) => None,
                    }
                });
                BodyExt::boxed(StreamBody::new(chunks))
            }
            Err(error) => {
                return plain(
                    StatusCode::BAD_GATEWAY,
                    &format!("Executor's answer didn't arrive: {error}"),
                );
            }
        },
        _ => full(response.body),
    };
    let mut http = Response::new(body);
    *http.status_mut() = StatusCode::from_u16(response.status).unwrap_or(StatusCode::BAD_GATEWAY);
    for (name, value) in response.headers {
        if let (Ok(name), Ok(value)) = (
            header::HeaderName::try_from(name),
            header::HeaderValue::try_from(value),
        ) {
            http.headers_mut().insert(name, value);
        }
    }
    http
}

/// The calling session of the first `tools/call` in `body`, and whether there is one.
pub fn session(body: &str) -> (bool, Option<String>) {
    let Ok(message) = serde_json::from_str::<Value>(body) else {
        return (false, None);
    };
    let messages = match message {
        Value::Array(messages) => messages,
        message => vec![message],
    };
    let calls: Vec<&Value> = messages
        .iter()
        .filter(|message| message.get("method").and_then(Value::as_str) == Some("tools/call"))
        .collect();
    let session = calls.iter().find_map(|call| {
        call["params"]["_meta"][ftll_mcp::SESSION_META]
            .as_str()
            .map(str::to_owned)
    });
    (!calls.is_empty(), session)
}

fn rpc_id(body: &str) -> Value {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|message| message.get("id").cloned())
        .unwrap_or(Value::Null)
}

async fn answer<B: Backend>(state: &State<B>, request: Request<Incoming>) -> Response<Body> {
    if request.uri().path() != ftll_mcp::http::PATH {
        return plain(StatusCode::NOT_FOUND, "not found");
    }
    let presented = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .unwrap_or_default();
    if !same(presented.as_bytes(), state.token.as_bytes()) {
        return plain(StatusCode::UNAUTHORIZED, "unauthorized");
    }
    let method = request.method().as_str().to_owned();
    if !matches!(method.as_str(), "POST" | "GET" | "DELETE") {
        return plain(StatusCode::METHOD_NOT_ALLOWED, "MCP uses POST, GET and DELETE");
    }
    let headers: Vec<(String, String)> = request
        .headers()
        .iter()
        .filter(|(name, _)| REQUEST_HEADERS.contains(&name.as_str()))
        .filter_map(|(name, value)| Some((name.as_str().to_owned(), value.to_str().ok()?.to_owned())))
        .collect();
    let body = match Limited::new(request.into_body(), MAX_REQUEST).collect().await {
        Ok(body) => body.to_bytes(),
        Err(_) => return plain(StatusCode::PAYLOAD_TOO_LARGE, "the body is too large"),
    };
    let Ok(body) = String::from_utf8(body.to_vec()) else {
        return plain(StatusCode::BAD_REQUEST, "the body isn't UTF-8");
    };
    let id = rpc_id(&body);
    let (calls, session) = session(&body);
    let mut caller = None;
    if calls {
        let refused = |message: &str| McpResponse::error(200, id.clone(), message);
        let Some(session) = session else {
            return respond(
                refused(
                    "FTLL can't tell which thread is calling: the agent harness didn't name its session.",
                ),
                None,
            )
            .await;
        };
        caller = state.host.caller(&session).await;
        if caller.is_none() {
            tracing::info!(%session, "an Executor call from a session no thread owns");
            return respond(
                refused("FTLL's Executor works only in FTLL threads, and this session is none of them."),
                None,
            )
            .await;
        }
    }
    let request = McpRequest {
        caller,
        method,
        headers,
        body,
    };
    let (response, link) = tunnel(&state.uplink, request, id).await;
    respond(response, link.as_ref()).await
}

/// Sends `request` up the uplink and returns the commander's answer, with the link it came on
/// (for its lane).
pub async fn tunnel(uplink: &UplinkSlot, request: McpRequest, id: Value) -> (McpResponse, Option<Link>) {
    let payload = match Payload::json(&Uplink::ExecutorMcp(request)) {
        Ok(payload) => payload,
        Err(error) => return (McpResponse::error(500, id, &error.to_string()), None),
    };
    let mut links = uplink.watch();
    let deadline = tokio::time::Instant::now() + GRACE;
    loop {
        let current = links
            .borrow_and_update()
            .clone()
            .filter(|(_, link)| !link.is_closed());
        let Some((_, link)) = current else {
            if !matches!(
                tokio::time::timeout_at(deadline, links.changed()).await,
                Ok(Ok(()))
            ) {
                return (McpResponse::error(503, id, UNREACHABLE), None);
            }
            continue;
        };
        return match link.request_raw(payload.clone(), ANSWER).await {
            Ok(reply) => match reply.decode::<Reply>() {
                Ok(Reply::ExecutorMcp { response }) => (response, Some(link)),
                Ok(other) => (
                    McpResponse::error(502, id, &format!("FTLL's construct answered {other:?}")),
                    None,
                ),
                Err(error) => (
                    McpResponse::error(502, id, &format!("FTLL's construct answered badly: {error}")),
                    None,
                ),
            },
            Err(LinkError::Remote(error)) => (McpResponse::error(502, id, &error.message), None),
            Err(LinkError::Overloaded(_)) if !link.is_closed() => {
                // Never sent: the link refused to queue it.
                tokio::time::sleep(Duration::from_millis(20)).await;
                continue;
            }
            Err(LinkError::Timeout(_)) => (
                McpResponse::error(
                    504,
                    id,
                    "Executor took too long to answer, so this call may or may not have run. Check before calling again.",
                ),
                None,
            ),
            Err(error) => {
                tracing::debug!(%error, "the uplink dropped during an Executor request");
                (
                    McpResponse::error(
                        502,
                        id,
                        "The link to FTLL's construct dropped while Executor ran this, so it may or may not have \
                         run. Check before calling again.",
                    ),
                    None,
                )
            }
        };
    }
}

/// Whether `a` and `b` are equal, taking the same time wherever they differ.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_calling_session_comes_from_the_calls_meta() {
        let call = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"search","arguments":{},"_meta":{"ai.opencode/sessionID":"ses_1"}}}"#;
        assert_eq!(session(call), (true, Some("ses_1".into())));
        let bare = r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"search","arguments":{"_meta":{"ai.opencode/sessionID":"ses_forged"}}}}"#;
        assert_eq!(session(bare), (true, None));
        let list = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
        assert_eq!(session(list), (false, None));
        assert_eq!(rpc_id(list), serde_json::json!(1));
    }
}
