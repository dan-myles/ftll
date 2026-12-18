//! Giving `opencode serve` an MCP server of FTLL's from the moment it starts.
//!
//! OpenCode 2.4.6 reads extra config from `OPENCODE_CONFIG_CONTENT`, layered over the user's own,
//! and connects a remote server listed under `mcp.servers` in every location (directory) when a
//! session there first needs its tools. Measured against 2.4.6:
//!
//! - The runtime routes (`PUT /api/experimental/mcp/{server}`, the client-hosted WebSocket at
//!   `/api/experimental/client-mcp`) attach a server to one location only and are gone after a
//!   restart, so a satellite would have to attach again per worktree and per restart.
//! - A server's tools go through OpenCode's Code Mode (an `execute` tool running JavaScript) unless
//!   it sets `codemode: false`; with it, tool `t` of server `ftll` is a plain tool named `ftll_t`.
//! - Every `tools/call` carries `_meta["ai.opencode/sessionID"]`, the calling session.
//!
//! So FTLL names its server here, with `codemode: false`, its bearer token as a header, and an
//! execution timeout long enough for the tools that wait.

use std::ffi::OsString;

use serde_json::{Value, json};

use crate::ServerConfig;

/// The variable OpenCode reads extra config from.
pub const CONFIG_CONTENT: &str = "OPENCODE_CONFIG_CONTENT";

/// `config` with remote MCP server `name` at `url`, sent `authorization`, whose calls may take up
/// to `execution_ms`. Config content already set (in `config.env`, else inherited) is kept, with
/// the server added to it.
pub fn with_server(
    mut config: ServerConfig,
    name: &str,
    url: &str,
    authorization: &str,
    execution_ms: u64,
) -> ServerConfig {
    let key = OsString::from(CONFIG_CONTENT);
    let given = config
        .env
        .iter()
        .rev()
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v.clone())
        .or_else(|| std::env::var_os(CONFIG_CONTENT));
    let content = content(
        given.as_ref().and_then(|v| v.to_str()),
        name,
        url,
        authorization,
        execution_ms,
    );
    config.env.retain(|(k, _)| *k != key);
    config.env.push((key, content.into()));
    config
}

/// `given` config content (JSON) with server `name` added under `mcp.servers`.
fn content(given: Option<&str>, name: &str, url: &str, authorization: &str, execution_ms: u64) -> String {
    let mut root = match given.map(serde_json::from_str::<Value>) {
        Some(Ok(Value::Object(object))) => Value::Object(object),
        Some(_) => {
            tracing::warn!("{CONFIG_CONTENT} is not a JSON object; FTLL's tools replace it");
            json!({})
        }
        None => json!({}),
    };
    let server = json!({
        "type": "remote",
        "url": url,
        "headers": { "Authorization": authorization },
        "oauth": false,
        "codemode": false,
        "timeout": { "execution": execution_ms },
    });
    let mcp = root
        .as_object_mut()
        .map(|root| root.entry("mcp").or_insert_with(|| json!({})));
    if let Some(Value::Object(mcp)) = mcp {
        let servers = mcp.entry("servers").or_insert_with(|| json!({}));
        if !servers.is_object() {
            *servers = json!({});
        }
        if let Value::Object(servers) = servers {
            servers.insert(name.to_owned(), server);
        }
    } else if let Some(root) = root.as_object_mut() {
        root.insert("mcp".into(), json!({ "servers": { name: server } }));
    }
    root.to_string()
}
