//! Agents outside FTLL (unit M1): Claude Code, Codex, or any MCP client or script, on a paired
//! device. Two ways in, the same tools ([`ftll_mcp::Registry::outside`]) and the same checks:
//!
//! - **`tool.call` on a client link**, as `ftll mcp` (stdio) and `ftll call` send it. The link's
//!   credential names the device ([`Identity`]); the request id is the call's idempotency key.
//! - **MCP over HTTP** at `POST /mcp` on the commander's own port, beside webhooks: this machine,
//!   the LAN and the tailnet only, `Authorization: Bearer <device token>`, one JSON-RPC message
//!   per request ([`http`]). Plain HTTP from this machine and the tailnet (WireGuard encrypts it);
//!   from the LAN only over TLS.
//!
//! An outside agent's name is its device's name. Its messages are attributed to it, and threads
//! answer it in its mailbox (`agent:<name>`, the `inbox` tool).

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use ftll_mcp::{Call, Host, Registry};
use ftll_protocol::link::{Hello, Role};
use ftll_protocol::machine::{Credential, Scope};
use ftll_protocol::tool::ToolResult;
use ftll_protocol::{ErrorCode, Reply, RequestId, RpcError};
use http_body_util::{BodyExt, Full, Limited};
use hyper::body::{Bytes, Incoming};
use hyper::{Method, Request, Response, StatusCode, header};

use super::Tools;
use super::agent::Outside;
use crate::Commander;
use crate::auth::{Identity, Origin};

/// The path MCP over HTTP is served on.
pub const PATH: &str = "/mcp";
/// The largest JSON-RPC message accepted over HTTP.
const MAX_BODY: usize = 1024 * 1024;

/// A device's name as an agent's: letters, digits, `.`, `_` and `-`, at most 64.
pub fn agent_name(name: &str) -> String {
    let name: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '-'
            }
        })
        .take(64)
        .collect();
    if name.is_empty() { "agent".into() } else { name }
}

/// The outside agent an admitted identity is; `name` is what its link called itself.
pub fn outside_of(identity: &Identity, name: &str) -> Outside {
    match identity {
        Identity::Owner { .. } => Outside {
            name: agent_name(name),
            device: None,
            scopes: vec![Scope::Read, Scope::Operate, Scope::Admin],
        },
        Identity::Device { id, name, scopes, .. } => Outside {
            name: agent_name(name),
            device: Some(id.clone()),
            scopes: scopes.clone(),
        },
    }
}

/// `tool.call` from a client link.
pub async fn call(
    commander: &Arc<Commander>,
    identity: &Identity,
    link_name: &str,
    request: RequestId,
    tool: String,
    arguments: serde_json::Value,
) -> Result<Reply, RpcError> {
    let arguments = match arguments {
        serde_json::Value::Null => serde_json::json!({}),
        arguments @ serde_json::Value::Object(_) => arguments,
        _ => {
            return Err(RpcError::new(
                ErrorCode::BadRequest,
                "a tool's arguments are a JSON object",
            ));
        }
    };
    if serde_json::to_vec(&arguments).map_or(usize::MAX, |bytes| bytes.len())
        > ftll_protocol::tool::MAX_ARGUMENTS
    {
        return Err(RpcError::new(
            ErrorCode::BadRequest,
            "the arguments are too large",
        ));
    }
    let outside = outside_of(identity, link_name);
    let result = Tools::call_outside(commander, outside, request, tool, arguments).await;
    Ok(Reply::ToolResult { result })
}

/// Runs MCP calls for one outside agent.
struct Agent {
    commander: Arc<Commander>,
    outside: Outside,
}

impl Host for Agent {
    fn call(&self, call: Call) -> Pin<Box<dyn Future<Output = ToolResult> + Send + '_>> {
        Box::pin(async move {
            // No resends over HTTP: each call is its own.
            let mut id = [0u8; 12];
            let _ = getrandom::fill(&mut id);
            let request = RequestId(format!(
                "http_{}",
                id.iter().map(|b| format!("{b:02x}")).collect::<String>()
            ));
            Tools::call_outside(
                &self.commander,
                self.outside.clone(),
                request,
                call.tool,
                call.arguments,
            )
            .await
        })
    }
}

fn plain(status: StatusCode, text: &str) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::from(text.to_owned())));
    *response.status_mut() = status;
    response
}

fn json(value: &serde_json::Value) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::from(value.to_string())));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        header::HeaderValue::from_static("application/json"),
    );
    response
}

/// Whether `peer` is on the tailnet (100.64.0.0/10, or Tailscale's fd7a:115c:a1e0::/48).
fn tailnet(peer: &str) -> bool {
    match peer.parse::<std::net::SocketAddr>().map(|addr| addr.ip()) {
        Ok(std::net::IpAddr::V4(v4)) => {
            let [a, b, ..] = v4.octets();
            a == 100 && (64..128).contains(&b)
        }
        Ok(std::net::IpAddr::V6(v6)) => {
            let s = v6.segments();
            (s[0], s[1], s[2]) == (0xfd7a, 0x115c, 0xa1e0)
        }
        Err(_) => false,
    }
}

/// `POST /mcp`: one JSON-RPC message from an outside agent, `peer`, over TLS when `secure`. The
/// caller (the webhook listener) already checked that `peer` is this machine, the LAN or the
/// tailnet.
pub async fn http(
    commander: &Arc<Commander>,
    peer: &str,
    secure: bool,
    request: Request<Incoming>,
) -> Response<Full<Bytes>> {
    let Some(token) = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .map(|token| token.trim().to_owned())
        .filter(|token| !token.is_empty())
    else {
        return plain(
            StatusCode::UNAUTHORIZED,
            "send a device token as `Authorization: Bearer <token>`",
        );
    };
    let origin = match Origin::of(peer) {
        Origin::Memory => Origin::Loopback,
        origin => origin,
    };
    let credential = match token.strip_prefix("local:") {
        Some(local) => Credential::Local(local.to_owned()),
        None => Credential::Token(token),
    };
    let hello = Hello {
        protocol: ftll_protocol::PROTOCOL_VERSION,
        role: Role::Client,
        name: "mcp".into(),
        auth: Some(credential.to_auth()),
        max_frame: ftll_protocol::link::MAX_FRAME,
        software: None,
    };
    // The tailnet is encrypted end to end (WireGuard), so a token may cross it without TLS; the
    // LAN may not.
    let secure = secure || tailnet(peer);
    let trust = commander.trust().clone();
    let admitted = tokio::task::spawn_blocking(move || trust.admit_blocking(origin, secure, &hello)).await;
    let identity = match admitted {
        Ok(Ok(identity)) if identity.role() == Role::Client => identity,
        Ok(Ok(_)) => {
            return plain(
                StatusCode::FORBIDDEN,
                "that token is a satellite's, not an agent's",
            );
        }
        Ok(Err(refusal)) => return plain(StatusCode::UNAUTHORIZED, &refusal.reason),
        Err(_) => return plain(StatusCode::INTERNAL_SERVER_ERROR, "FTLL's commander failed"),
    };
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
            return json(&serde_json::json!({
                "jsonrpc": "2.0", "id": null,
                "error": { "code": ftll_mcp::rpc::PARSE_ERROR, "message": error.to_string() }
            }));
        }
    };
    let name = match &identity {
        Identity::Device { name, .. } => name.clone(),
        Identity::Owner { .. } => "owner".into(),
    };
    let host = Agent {
        commander: commander.clone(),
        outside: outside_of(&identity, &name),
    };
    let registry = Registry::outside();
    match ftll_mcp::rpc::handle_as(&registry, &host, message, ftll_mcp::rpc::OUTSIDE_INSTRUCTIONS).await {
        Some(reply) => json(&reply),
        None => plain(StatusCode::ACCEPTED, ""),
    }
}
