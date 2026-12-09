//! The loopback endpoint a satellite serves the `ftll` MCP server on: MCP's streamable HTTP
//! transport, the request-and-response part of it. OpenCode posts one JSON-RPC message per request
//! and gets one JSON answer (or `202` for a notification); there is no server-to-client stream, so
//! `GET` is refused with `405`, which the transport allows.
//!
//! - Bound to `127.0.0.1` on a free port, so nothing off this machine reaches it.
//! - Every request carries `Authorization: Bearer <token>`, a random token only this process and
//!   the `opencode serve` it starts know, so other local users and processes can't call tools as an
//!   agent.
//! - Bodies are capped at [`MAX_BODY`], headers must arrive within [`HEADER_TIMEOUT`], and at most
//!   [`MAX_CONNECTIONS`] connections are served at once.

use std::convert::Infallible;
use std::sync::Arc;
use std::time::Duration;

use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Method, Request, Response, StatusCode, header};
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::net::TcpListener;
use tokio::sync::Semaphore;

use crate::registry::Registry;
use crate::{Host, rpc};

/// The path the server answers on.
pub const PATH: &str = "/mcp";
/// The largest request body accepted.
pub const MAX_BODY: usize = 1024 * 1024;
/// How long a client has to send a request's headers.
pub const HEADER_TIMEOUT: Duration = Duration::from_secs(10);
/// Connections served at once; more wait to be accepted.
pub const MAX_CONNECTIONS: usize = 64;

/// Where the server is and the token that opens it.
#[derive(Clone, PartialEq, Eq)]
pub struct Endpoint {
    /// `http://127.0.0.1:<port>/mcp`.
    pub url: String,
    pub token: String,
}

/// The token is a secret: debug output leaves it out.
impl std::fmt::Debug for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Endpoint")
            .field("url", &self.url)
            .finish_non_exhaustive()
    }
}

impl Endpoint {
    /// The `Authorization` header value a client sends.
    pub fn authorization(&self) -> String {
        format!("Bearer {}", self.token)
    }
}

/// A listener on a free loopback port and the endpoint it will serve, with a fresh token. Bound
/// before the agent harness starts, so its config can name the endpoint.
pub async fn bind() -> std::io::Result<(TcpListener, Endpoint)> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let addr = listener.local_addr()?;
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|error| std::io::Error::other(error.to_string()))?;
    let token = bytes.iter().map(|b| format!("{b:02x}")).collect();
    Ok((
        listener,
        Endpoint {
            url: format!("http://{addr}{PATH}"),
            token,
        },
    ))
}

struct State {
    token: String,
    registry: Registry,
    host: Arc<dyn Host>,
}

/// Serves `registry`'s tools on `listener` to clients presenting `token`, running calls on `host`,
/// until accepting fails.
pub async fn serve(
    listener: TcpListener,
    token: String,
    registry: Registry,
    host: Arc<dyn Host>,
) -> std::io::Result<()> {
    let state = Arc::new(State {
        token,
        registry,
        host,
    });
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
                tracing::debug!(%error, "an MCP connection ended with an error");
            }
        });
    }
}

fn plain(status: StatusCode, text: &str) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::from(text.to_owned())));
    *response.status_mut() = status;
    response
}

async fn answer(state: &State, request: Request<Incoming>) -> Response<Full<Bytes>> {
    if request.uri().path() != PATH {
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
    if request.method() != Method::POST {
        let mut response = plain(StatusCode::METHOD_NOT_ALLOWED, "post JSON-RPC messages");
        response
            .headers_mut()
            .insert(header::ALLOW, header::HeaderValue::from_static("POST"));
        return response;
    }
    let body = match Limited::new(request.into_body(), MAX_BODY).collect().await {
        Ok(body) => body.to_bytes(),
        Err(_) => return plain(StatusCode::PAYLOAD_TOO_LARGE, "the body is too large"),
    };
    let message = match serde_json::from_slice(&body) {
        Ok(message) => message,
        Err(error) => {
            let reply = serde_json::json!({
                "jsonrpc": "2.0", "id": null,
                "error": { "code": rpc::PARSE_ERROR, "message": error.to_string() }
            });
            return json(StatusCode::OK, &reply);
        }
    };
    match rpc::handle(&state.registry, state.host.as_ref(), message).await {
        Some(reply) => json(StatusCode::OK, &reply),
        None => plain(StatusCode::ACCEPTED, ""),
    }
}

fn json(status: StatusCode, value: &serde_json::Value) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::from(value.to_string())));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("application/json"),
    );
    response
}

/// Whether `a` and `b` are equal, taking the same time wherever they differ.
fn same(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;

    use serde_json::{Value, json};

    use super::*;
    use crate::{Call, ToolResult};

    struct Echo;

    impl Host for Echo {
        fn call(&self, call: Call) -> Pin<Box<dyn Future<Output = ToolResult> + Send + '_>> {
            Box::pin(async move { ToolResult::ok(format!("{:?}", call.session)) })
        }
    }

    async fn started() -> Endpoint {
        let (listener, endpoint) = bind().await.unwrap();
        let token = endpoint.token.clone();
        tokio::spawn(serve(listener, token, Registry::with_defaults(), Arc::new(Echo)));
        endpoint
    }

    async fn post(endpoint: &Endpoint, auth: Option<&str>, body: String) -> reqwest::Response {
        let mut request = reqwest::Client::new()
            .post(&endpoint.url)
            .header("content-type", "application/json")
            .body(body);
        if let Some(auth) = auth {
            request = request.header("authorization", auth);
        }
        request.send().await.unwrap()
    }

    #[tokio::test]
    async fn a_call_with_the_token_reaches_the_host() {
        let endpoint = started().await;
        assert!(endpoint.url.starts_with("http://127.0.0.1:"));
        let call = json!({
            "jsonrpc": "2.0", "id": 7, "method": "tools/call",
            "params": { "name": "machines", "_meta": { "ai.opencode/sessionID": "ses_9" } }
        });
        let response = post(&endpoint, Some(&endpoint.authorization()), call.to_string()).await;
        assert_eq!(response.status(), 200);
        let reply: Value = response.json().await.unwrap();
        assert_eq!(reply["result"]["content"][0]["text"], "Some(\"ses_9\")");

        let note = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        let response = post(&endpoint, Some(&endpoint.authorization()), note.to_string()).await;
        assert_eq!(response.status(), 202);
    }

    #[tokio::test]
    async fn without_the_token_nothing_runs() {
        let endpoint = started().await;
        let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }).to_string();
        assert_eq!(post(&endpoint, None, call.clone()).await.status(), 401);
        assert_eq!(
            post(&endpoint, Some("Bearer not-the-token"), call).await.status(),
            401
        );
        let get = reqwest::Client::new()
            .get(&endpoint.url)
            .header("authorization", endpoint.authorization())
            .send()
            .await
            .unwrap();
        assert_eq!(get.status(), 405);
    }

    #[tokio::test]
    async fn oversized_and_malformed_bodies_are_refused() {
        let endpoint = started().await;
        let auth = endpoint.authorization();
        let huge = "x".repeat(MAX_BODY + 1);
        assert_eq!(post(&endpoint, Some(&auth), huge).await.status(), 413);
        let reply: Value = post(&endpoint, Some(&auth), "{not json".into())
            .await
            .json()
            .await
            .unwrap();
        assert_eq!(reply["error"]["code"], rpc::PARSE_ERROR);
        assert!(format!("{endpoint:?}").contains(&endpoint.url));
        assert!(!format!("{endpoint:?}").contains(&endpoint.token));
    }
}
