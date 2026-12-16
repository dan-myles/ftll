//! The commander's end of the satellites' tunnel to Executor.
//!
//! A satellite sends each MCP request its `opencode serve` made to the satellite's `executor`
//! endpoint as `executor.mcp` ([`McpRequest`]). Here it goes to Executor with only MCP's own
//! headers and the commander's credential. A short JSON answer comes back in the reply; an event
//! stream, or a long answer, comes back on a lane the reply names, chunk by chunk as Executor
//! sends it, so a streamed answer reaches the agent as it happens.
//!
//! **Who is calling.** A `tools/call` names the calling thread, which the satellite resolved from
//! OpenCode's session. It must be a thread of that satellite (as for FTLL's own tools); then the
//! call is logged with its thread, machine and tool. Executor's own approvals (`call` and
//! `execute` pausing until `resume`) pass through unchanged: the agent shows the request and
//! resumes it.
//!
//! TODO(approvals #3, follow-up): approvals #3 is in, and the agent's `executor_resume` is an MCP
//! tool call that FTLL's permission policy decides like any other; a card of its own that shows
//! Executor's prompt (the `approval-required` result's `elicitation.message`) and resumes it for
//! the user is not built yet.

use std::sync::Arc;
use std::time::Duration;

use ftll_link::Link;
use ftll_protocol::MachineId;
use ftll_protocol::executor::{MAX_INLINE, MAX_RESPONSE, McpRequest, McpResponse, RESPONSE_HEADERS};
use ftll_protocol::lane::LaneKind;
use serde_json::Value;

use crate::Commander;

/// How long Executor has to start answering a request: past the longest wait an approval or a
/// program may take on its side.
pub const ANSWER: Duration = Duration::from_secs(20 * 60);

/// The JSON-RPC id of `body`'s message, for an error answer to carry.
fn request_id(body: &str) -> Value {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|message| message.get("id").cloned())
        .unwrap_or(Value::Null)
}

/// Every `tools/call` in `body` (one message or a batch): the tool's name, and the Executor path it
/// names when it is `call`.
pub fn calls(body: &str) -> Vec<String> {
    let Ok(message) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let messages = match message {
        Value::Array(messages) => messages,
        message => vec![message],
    };
    messages
        .iter()
        .filter(|message| message.get("method").and_then(Value::as_str) == Some("tools/call"))
        .map(|message| {
            let params = &message["params"];
            let tool = params["name"].as_str().unwrap_or("?").to_owned();
            let path = params["arguments"]["calls"]["path"]
                .as_str()
                .or_else(|| params["arguments"]["calls"][0]["path"].as_str());
            match path {
                Some(path) => format!("{tool} {path}"),
                None => tool,
            }
        })
        .collect()
}

/// Answers one tunnelled request from `machine`'s satellite, which sent it on `link`.
pub async fn forward(
    commander: &Arc<Commander>,
    machine: &MachineId,
    link: &Link,
    request: McpRequest,
) -> McpResponse {
    let id = request_id(&request.body);
    if let Err(error) = request.validate() {
        return McpResponse::error(400, id, &error);
    }
    let calls = calls(&request.body);
    if !calls.is_empty() {
        let Some(thread) = &request.caller else {
            return McpResponse::error(
                403,
                id,
                "FTLL's Executor works only in FTLL threads, and this session is none of them.",
            );
        };
        if let Err(refused) = crate::tools::caller(commander, machine, thread).await {
            return McpResponse::error(403, id, &refused.text);
        }
        tracing::info!(%machine, %thread, calls = %calls.join(", "), "an agent called Executor");
    }
    let executor = commander.executor();
    let target = match executor.target().await {
        Ok(target) => target,
        Err(message) => return McpResponse::error(503, id, &message),
    };
    let method = match request.method.as_str() {
        "GET" => reqwest::Method::GET,
        "DELETE" => reqwest::Method::DELETE,
        _ => reqwest::Method::POST,
    };
    let mut outgoing = executor.http().request(method, &target.url);
    for (name, value) in &request.headers {
        outgoing = outgoing.header(name.as_str(), value.as_str());
    }
    if let Some(credential) = &target.credential {
        outgoing = outgoing.bearer_auth(&credential.0);
    }
    if !request.body.is_empty() {
        outgoing = outgoing.body(request.body);
    }
    let response = match tokio::time::timeout(ANSWER, outgoing.send()).await {
        Ok(Ok(response)) => response,
        Ok(Err(error)) => {
            return McpResponse::error(
                502,
                id,
                &format!(
                    "FTLL's construct couldn't reach Executor: {}",
                    crate::catalog::client::describe(&error)
                ),
            );
        }
        Err(_) => return McpResponse::error(504, id, "Executor took too long to answer."),
    };
    let status = response.status().as_u16();
    if status == 401 || status == 403 {
        // Executor's own sign-in challenge would send OpenCode looking for OAuth: the credential is
        // the commander's to fix, not the agent's.
        tracing::warn!(status, "Executor refused the construct's credential");
        return McpResponse::error(
            502,
            id,
            "Executor refused FTLL's construct's credential. Check it with `ftll mcp executor status`.",
        );
    }
    let headers: Vec<(String, String)> = response
        .headers()
        .iter()
        .filter(|(name, _)| RESPONSE_HEADERS.contains(&name.as_str()))
        .filter_map(|(name, value)| Some((name.as_str().to_owned(), value.to_str().ok()?.to_owned())))
        .collect();
    let stream = headers
        .iter()
        .any(|(name, value)| name == "content-type" && value.starts_with("text/event-stream"));
    let mut response = response;
    let mut first = Vec::new();
    if !stream {
        // Read what fits inline; the rest, if any, goes on a lane after it.
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) => {
                    first.extend_from_slice(&chunk);
                    if first.len() > MAX_INLINE {
                        break;
                    }
                }
                Ok(None) => {
                    return McpResponse {
                        status,
                        headers,
                        body: String::from_utf8_lossy(&first).into_owned(),
                        stream: None,
                    };
                }
                Err(error) => {
                    return McpResponse::error(
                        502,
                        id,
                        &format!(
                            "Executor's answer broke off: {}",
                            crate::catalog::client::describe(&error)
                        ),
                    );
                }
            }
        }
    }
    let (ticket, pending) = match link.open_lane(LaneKind::Tail, None) {
        Ok(opened) => opened,
        Err(error) => return McpResponse::error(502, id, &format!("FTLL couldn't open a lane: {error}")),
    };
    let limit = (!stream).then_some(MAX_RESPONSE);
    tokio::spawn(async move {
        let Ok(mut lane) = pending.accepted().await else {
            return;
        };
        let mut sent = 0u64;
        if !first.is_empty() {
            sent += first.len() as u64;
            if lane.send(&first).await.is_err() {
                return;
            }
        }
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) => {
                    sent += chunk.len() as u64;
                    if limit.is_some_and(|limit| sent > limit) {
                        tracing::warn!("an Executor answer was over {MAX_RESPONSE} bytes; it was cut off");
                        return;
                    }
                    // The satellite's client went away: dropping the response ends Executor's stream.
                    if lane.send(&chunk).await.is_err() {
                        return;
                    }
                }
                Ok(None) => {
                    let _ = lane.finish();
                    return;
                }
                Err(error) => {
                    tracing::debug!(error = %crate::catalog::client::describe(&error), "an Executor stream broke off");
                    return;
                }
            }
        }
    });
    McpResponse {
        status,
        headers,
        body: String::new(),
        stream: Some(ticket),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_calls_are_named_for_the_log() {
        let body = r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"call","arguments":{"calls":{"path":"tools.github.issues.list","input":{}}}}}"#;
        assert_eq!(calls(body), vec!["call tools.github.issues.list"]);
        let batch = r#"[{"jsonrpc":"2.0","id":1,"method":"tools/list"},{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"search","arguments":{"query":"x"}}}]"#;
        assert_eq!(calls(batch), vec!["search"]);
        assert!(calls(r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#).is_empty());
        assert_eq!(request_id(body), serde_json::json!(3));
    }
}
