//! MCP over JSON-RPC 2.0: the methods an MCP client calls on a tools-only server.
//!
//! - `initialize` names the server and its protocol version (the client's, when this server
//!   speaks it).
//! - `tools/list` lists the registry, all at once.
//! - `tools/call` checks the tool and its arguments and hands the call to the [`Host`], with the
//!   calling session from `_meta`. A tool's failure is a result with `isError`, which the model
//!   reads; a malformed call is a JSON-RPC error.
//! - Notifications get no answer; anything else is "method not found".

use ftll_protocol::tool::MAX_ARGUMENTS;
use serde_json::{Value, json};

use crate::registry::Registry;
use crate::{Call, Host, SERVER, SESSION_META, ToolResult};

/// Protocol versions this server speaks, newest first.
pub const PROTOCOL_VERSIONS: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

/// What the server tells the agent about itself when it connects.
pub const INSTRUCTIONS: &str = "FTLL's tools: everything the user can do in FTLL's app. In a thread they \
act for that thread: you can start threads (other agents) on any of the user's machines, talk to them and to \
the agents that message you, read and organize your project's threads, use git, files and terminals, and ask \
the user a question. A message from another agent says so in its first line; answer it with the thread \
tool's `send`. If a tool says FTLL's commander is unreachable, retry in a moment or carry on without it.";

/// What an agent outside FTLL is told when it connects (`ftll mcp`, the commander's `/mcp`).
pub const OUTSIDE_INSTRUCTIONS: &str = "FTLL's tools: everything the user can do in FTLL's app, as this \
paired device may (its scopes). Start threads (agents) on any of the user's machines and wait for their \
results, talk to them, read and organize threads, use git, files and terminals, and see the user's Inbox, \
swarms, automations and settings. Threads answer you in your mailbox: the inbox tool's `read` and `wait`.";

pub const PARSE_ERROR: i64 = -32700;
pub const INVALID_REQUEST: i64 = -32600;
pub const METHOD_NOT_FOUND: i64 = -32601;
pub const INVALID_PARAMS: i64 = -32602;

fn error(id: &Value, code: i64, message: impl Into<String>) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message.into() } })
}

fn result(id: &Value, result: Value) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": result })
}

/// The answer to one message from the client, or `None` for a notification.
pub async fn handle(registry: &Registry, host: &dyn Host, message: Value) -> Option<Value> {
    handle_as(registry, host, message, INSTRUCTIONS).await
}

/// [`handle`], telling a connecting client `instructions`.
pub async fn handle_as(
    registry: &Registry,
    host: &dyn Host,
    message: Value,
    instructions: &str,
) -> Option<Value> {
    let Value::Object(message) = message else {
        return Some(error(
            &Value::Null,
            INVALID_REQUEST,
            "send one JSON-RPC message per request; batches are not supported",
        ));
    };
    let Some(method) = message.get("method").and_then(Value::as_str) else {
        // A response to a request this server never sends, or garbage.
        return message
            .get("id")
            .map(|id| error(id, INVALID_REQUEST, "a request needs a method"));
    };
    // A message without an id is a notification: nothing comes back.
    let id = message.get("id")?;
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    Some(match method {
        "initialize" => result(id, initialize(&params, instructions)),
        "ping" => result(id, json!({})),
        "tools/list" => result(
            id,
            json!({ "tools": registry.listed().iter().map(|t| t.listing()).collect::<Vec<_>>() }),
        ),
        "tools/call" => match call(registry, &params) {
            Ok(call) => result(id, rendered(host.call(call).await)),
            Err(message) => error(id, INVALID_PARAMS, message),
        },
        other => error(id, METHOD_NOT_FOUND, format!("{SERVER} has no method {other}")),
    })
}

fn initialize(params: &Value, instructions: &str) -> Value {
    let asked = params.get("protocolVersion").and_then(Value::as_str);
    let version = asked
        .filter(|asked| PROTOCOL_VERSIONS.contains(asked))
        .unwrap_or(PROTOCOL_VERSIONS[0]);
    json!({
        "protocolVersion": version,
        "capabilities": { "tools": { "listChanged": false } },
        "serverInfo": { "name": SERVER, "version": env!("CARGO_PKG_VERSION") },
        "instructions": instructions,
    })
}

/// A `tools/call`'s params as a [`Call`], or what is wrong with them.
fn call(registry: &Registry, params: &Value) -> Result<Call, String> {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .ok_or("tools/call needs a tool name")?;
    if registry.get(name).is_none() {
        return Err(format!("{SERVER} has no tool {name}"));
    }
    let arguments = match params.get("arguments") {
        None | Some(Value::Null) => json!({}),
        Some(arguments @ Value::Object(_)) => arguments.clone(),
        Some(_) => return Err("a tool's arguments are a JSON object".into()),
    };
    let size = serde_json::to_vec(&arguments)
        .map(|bytes| bytes.len())
        .unwrap_or(usize::MAX);
    if size > MAX_ARGUMENTS {
        return Err(format!(
            "the arguments are {size} bytes; the most is {MAX_ARGUMENTS}"
        ));
    }
    let session = params
        .get("_meta")
        .and_then(|meta| meta.get(SESSION_META))
        .and_then(Value::as_str)
        .map(str::to_owned);
    Ok(Call {
        session,
        tool: name.to_owned(),
        arguments,
    })
}

/// A tool's result as MCP's `CallToolResult`.
fn rendered(outcome: ToolResult) -> Value {
    json!({
        "content": [{ "type": "text", "text": outcome.text }],
        "isError": outcome.error,
    })
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Mutex;

    use super::*;

    /// Echoes who called what.
    #[derive(Default)]
    struct Echo {
        calls: Mutex<Vec<Call>>,
    }

    impl Host for Echo {
        fn call(&self, call: Call) -> Pin<Box<dyn Future<Output = ToolResult> + Send + '_>> {
            Box::pin(async move {
                let text = format!("{:?} called {}", call.session, call.tool);
                self.calls.lock().unwrap().push(call);
                ToolResult::ok(text)
            })
        }
    }

    async fn ask(echo: &Echo, message: Value) -> Option<Value> {
        handle(&Registry::with_defaults(), echo, message).await
    }

    #[tokio::test]
    async fn initialize_speaks_the_clients_version_when_it_can() {
        let echo = Echo::default();
        let reply = ask(
            &echo,
            json!({ "jsonrpc": "2.0", "id": 0, "method": "initialize", "params": { "protocolVersion": "2025-06-18" } }),
        )
        .await
        .unwrap();
        assert_eq!(reply["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(reply["result"]["serverInfo"]["name"], "ftll");
        let newer = ask(
            &echo,
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2099-01-01" } }),
        )
        .await
        .unwrap();
        assert_eq!(newer["result"]["protocolVersion"], PROTOCOL_VERSIONS[0]);
    }

    #[tokio::test]
    async fn tools_are_listed_and_called_with_the_session_from_meta() {
        let echo = Echo::default();
        let listed = ask(
            &echo,
            json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
        )
        .await
        .unwrap();
        let names: Vec<_> = listed["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            names[..6],
            [
                "thread",
                "machine",
                "ask_user",
                "project_hub",
                "project_memory",
                "project_board"
            ]
        );

        let called = ask(
            &echo,
            json!({
                "jsonrpc": "2.0", "id": 2, "method": "tools/call",
                "params": {
                    "name": "machine", "arguments": {},
                    "_meta": { "ai.opencode/sessionID": "ses_1", "progressToken": 2 }
                }
            }),
        )
        .await
        .unwrap();
        assert_eq!(called["id"], 2);
        assert_eq!(called["result"]["isError"], false);
        assert_eq!(
            called["result"]["content"][0]["text"],
            "Some(\"ses_1\") called machine"
        );
        let anonymous = ask(
            &echo,
            json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "machine" } }),
        )
        .await
        .unwrap();
        assert_eq!(anonymous["result"]["content"][0]["text"], "None called machine");
    }

    #[tokio::test]
    async fn arguments_never_name_the_caller() {
        let echo = Echo::default();
        ask(
            &echo,
            json!({
                "jsonrpc": "2.0", "id": 1, "method": "tools/call",
                "params": { "name": "thread", "arguments": { "action": "list", "_meta": { "ai.opencode/sessionID": "forged" } } }
            }),
        )
        .await
        .unwrap();
        assert_eq!(echo.calls.lock().unwrap()[0].session, None);
    }

    #[tokio::test]
    async fn malformed_calls_are_protocol_errors() {
        let echo = Echo::default();
        for (message, code) in [
            (
                json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "nope" } }),
                INVALID_PARAMS,
            ),
            (
                json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "thread", "arguments": [1] } }),
                INVALID_PARAMS,
            ),
            (
                json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "thread", "arguments": { "brief": "x".repeat(MAX_ARGUMENTS) } } }),
                INVALID_PARAMS,
            ),
            (
                json!({ "jsonrpc": "2.0", "id": 1, "method": "server/discover" }),
                METHOD_NOT_FOUND,
            ),
            (
                json!([{ "jsonrpc": "2.0", "id": 1, "method": "ping" }]),
                INVALID_REQUEST,
            ),
        ] {
            let reply = ask(&echo, message).await.unwrap();
            assert_eq!(reply["error"]["code"], code, "{reply}");
        }
        assert!(echo.calls.lock().unwrap().is_empty());
        assert_eq!(
            ask(
                &echo,
                json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })
            )
            .await,
            None
        );
    }
}
