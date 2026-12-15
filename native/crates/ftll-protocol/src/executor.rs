//! Executor: the one MCP server FTLL recommends, run on the commander and reached by every
//! satellite's agents through FTLL. See `docs/COMMANDER.md` §2.7.
//!
//! [Executor](https://executor.sh) is an MCP gateway: one endpoint with a fixed set of tools
//! ([`TOOLS`]) in front of any number of apps (MCP servers, OpenAPI and GraphQL APIs), whose
//! credentials it keeps. The commander runs it (or uses one already running, or, only when asked,
//! Executor Cloud) and holds the credential that opens it. Each satellite serves a loopback MCP
//! endpoint its own `opencode serve` is configured with, and **tunnels** every MCP request up its
//! link as [`crate::machine::Uplink::ExecutorMcp`]; the commander forwards it to Executor with its
//! credential and answers [`crate::Reply::ExecutorMcp`], with a streamed body on a lane. A
//! satellite never holds an Executor credential.
//!
//! Wire names are dotted under `executor.`.

use serde::{Deserialize, Serialize};

use crate::ids::ThreadId;
use crate::lane::LaneTicket;

/// The Executor release FTLL runs and installs. `ftll doctor` names any other.
pub const PINNED: &str = "2.0.0-beta.83";
/// Its npm package.
pub const PACKAGE: &str = "executor";
/// Executor Cloud's MCP endpoint, used only when the user picks it.
pub const CLOUD_URL: &str = "https://mcp.executor.sh/mcp";
/// The MCP server's name in every satellite's OpenCode; tool `t` reaches the model as
/// `executor_t`.
pub const SERVER: &str = "executor";
/// The tools Executor's MCP endpoint lists.
pub const TOOLS: [&str; 6] = ["skills", "search", "describe", "call", "execute", "resume"];

/// The largest request body a satellite tunnels.
pub const MAX_REQUEST: usize = 1024 * 1024;
/// The largest response body sent inline in the reply; longer bodies, and every event stream,
/// come on a lane.
pub const MAX_INLINE: usize = 256 * 1024;
/// The largest response body a lane carries for one request that isn't an event stream.
pub const MAX_RESPONSE: u64 = 64 * 1024 * 1024;
/// Request headers a satellite passes on; nothing else reaches Executor.
pub const REQUEST_HEADERS: [&str; 5] = [
    "content-type",
    "accept",
    "mcp-session-id",
    "mcp-protocol-version",
    "last-event-id",
];
/// Response headers passed back to the agent harness.
pub const RESPONSE_HEADERS: [&str; 5] = [
    "content-type",
    "mcp-session-id",
    "mcp-protocol-version",
    "retry-after",
    "cache-control",
];

/// Where the commander's Executor comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum Mode {
    /// No Executor: the `executor` server answers that it isn't set up.
    #[default]
    Off,
    /// The commander runs Executor itself, the pinned release, with its data and keys in the
    /// commander's folder, apart from any Executor of the user's.
    Managed,
    /// An Executor already running (Local or self-hosted) at `url` (its MCP endpoint), opened with
    /// the commander secret `key`, when it needs one.
    Attach {
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        key: Option<String>,
    },
    /// Executor Cloud, opened with the personal access token in the commander secret `key`. Only
    /// ever chosen by the user: FTLL never defaults to a hosted service.
    Cloud { key: String },
}

impl Mode {
    pub fn name(&self) -> &'static str {
        match self {
            Mode::Off => "off",
            Mode::Managed => "managed",
            Mode::Attach { .. } => "attach",
            Mode::Cloud { .. } => "cloud",
        }
    }

    /// Whether this mode is well formed.
    pub fn validate(&self) -> Result<(), String> {
        let secret = |key: &str| {
            if crate::config::is_secret_name(key) {
                Ok(())
            } else {
                Err(format!("{key:?} isn't a secret's name"))
            }
        };
        match self {
            Mode::Off | Mode::Managed => Ok(()),
            Mode::Attach { url, key } => {
                if !(url.starts_with("http://") || url.starts_with("https://")) || url.len() > 2048 {
                    return Err(format!("{url:?} isn't an http or https URL"));
                }
                key.as_deref().map(secret).unwrap_or(Ok(()))
            }
            Mode::Cloud { key } => secret(key),
        }
    }
}

/// How the commander's Executor is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Set to off.
    Off,
    /// Managed, but the pinned release isn't installed on the commander.
    NotInstalled,
    /// Starting, or waiting to start again after it stopped.
    Starting,
    /// Answering, with the credential working.
    Running,
    /// Not answering, or refusing the credential.
    Unreachable,
}

/// The commander's Executor, as `executor.status` answers. Never carries a credential.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    pub mode: Mode,
    pub state: State,
    /// Its MCP endpoint, as the commander reaches it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// The release answering, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    pub pinned: String,
    /// What went wrong, in a sentence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// What to do next, as a command to run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

/// Executor commands a client sends its commander. `executor.status` needs `read`; the others
/// need `admin`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    #[serde(rename = "executor.status")]
    Status,
    /// Use `mode` from now on, starting or stopping a managed Executor.
    #[serde(rename = "executor.configure")]
    Configure { mode: Mode },
    /// Install the pinned release on the commander, in the commander's own folder. Only ever run
    /// because a person asked.
    #[serde(rename = "executor.install")]
    Install,
}

impl Command {
    pub fn changes(&self) -> bool {
        !matches!(self, Command::Status)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    #[serde(rename = "executor.status")]
    Status { status: Status },
}

/// What happened to the commander's Executor, in its log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event")]
pub enum Event {
    #[serde(rename = "executor.configured")]
    Configured { mode: Mode },
    #[serde(rename = "executor.installed")]
    Installed { version: String },
}

// The tunnel

/// One HTTP request an agent harness made to its satellite's `executor` endpoint, on its way to
/// the commander's Executor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpRequest {
    /// The thread whose agent made a `tools/call`, as the satellite resolved it from the session
    /// OpenCode names; `None` for the protocol's other messages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caller: Option<ThreadId>,
    /// `POST`, `GET` or `DELETE`.
    pub method: String,
    /// Only [`REQUEST_HEADERS`], lowercase.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<(String, String)>,
    /// At most [`MAX_REQUEST`] bytes.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub body: String,
}

/// Executor's answer, or the commander's when it couldn't ask.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpResponse {
    pub status: u16,
    /// Only [`RESPONSE_HEADERS`], lowercase.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<(String, String)>,
    /// The whole body, when it is short and not a stream.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub body: String,
    /// Otherwise the body's bytes come on this lane, as they arrive, until it ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<LaneTicket>,
}

impl McpRequest {
    /// The request well formed: a known method, allowed headers, a body within bounds.
    pub fn validate(&self) -> Result<(), String> {
        if !matches!(self.method.as_str(), "POST" | "GET" | "DELETE") {
            return Err(format!("{} isn't an MCP method", self.method));
        }
        if self.body.len() > MAX_REQUEST {
            return Err(format!("the body is over {MAX_REQUEST} bytes"));
        }
        if self.headers.len() > REQUEST_HEADERS.len() * 2
            || self
                .headers
                .iter()
                .any(|(name, value)| !REQUEST_HEADERS.contains(&name.as_str()) || value.len() > 4096)
        {
            return Err("only MCP's own headers are passed on".into());
        }
        Ok(())
    }
}

impl McpResponse {
    /// A JSON-RPC error answer for request `id` (any JSON value; `null` when unknown), with an HTTP
    /// `status` the client will read as such.
    pub fn error(status: u16, id: serde_json::Value, message: &str) -> Self {
        let body = serde_json::json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32000, "message": message },
        });
        Self {
            status,
            headers: vec![("content-type".into(), "application/json".into())],
            body: body.to_string(),
            stream: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes_read_and_write_as_tagged_objects() {
        let attach = Mode::Attach {
            url: "http://127.0.0.1:4312/mcp".into(),
            key: Some("EXECUTOR_KEY".into()),
        };
        let text = serde_json::to_string(&attach).unwrap();
        assert_eq!(
            text,
            r#"{"mode":"attach","url":"http://127.0.0.1:4312/mcp","key":"EXECUTOR_KEY"}"#
        );
        assert_eq!(serde_json::from_str::<Mode>(&text).unwrap(), attach);
        assert_eq!(
            serde_json::from_str::<Mode>(r#"{"mode":"managed"}"#).unwrap(),
            Mode::Managed
        );
        assert!(Mode::Cloud { key: "a b".into() }.validate().is_err());
        assert!(
            Mode::Attach {
                url: "ftp://x".into(),
                key: None
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn requests_carry_only_mcp_headers() {
        let mut request = McpRequest {
            caller: None,
            method: "POST".into(),
            headers: vec![("mcp-session-id".into(), "s".into())],
            body: "{}".into(),
        };
        assert!(request.validate().is_ok());
        request.headers.push(("authorization".into(), "Bearer x".into()));
        assert!(request.validate().is_err());
        request.headers.pop();
        request.method = "PUT".into();
        assert!(request.validate().is_err());
    }

    #[test]
    fn an_error_answer_is_json_rpc() {
        let response = McpResponse::error(503, serde_json::json!(4), "not set up");
        let body: serde_json::Value = serde_json::from_str(&response.body).unwrap();
        assert_eq!(body["id"], 4);
        assert_eq!(body["error"]["message"], "not set up");
    }
}
