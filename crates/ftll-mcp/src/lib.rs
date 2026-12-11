//! FTLL's MCP server: the tools every agent on every satellite gets, as one MCP server named
//! `ftll`. See `docs/COMMANDER.md` §3.7.
//!
//! - [`registry`]: the tools a server lists, as [`ToolSpec`]s. Units add their own tools with
//!   [`Registry::add`]; nothing matches on tool names centrally.
//! - [`tools`]: the specs of the tools this crate defines (`thread`, `machines`, `ask_user`) and
//!   their typed arguments, which the commander parses too.
//! - [`rpc`]: MCP's JSON-RPC methods (`initialize`, `tools/list`, `tools/call`), answered from a
//!   registry and a [`Host`] that runs the calls.
//! - [`http`]: the loopback endpoint a satellite serves them on, for its `opencode serve`.
//!
//! **Who is calling.** OpenCode 2.4.6 puts the calling session's id in every `tools/call` as
//! `params._meta["ai.opencode/sessionID"]` ([`SESSION_META`]); the model writes only `arguments`.
//! The server hands that session to the [`Host`], which maps it to a thread. Arguments never name
//! the caller.
//!
//! OpenCode shows a tool `t` of server `ftll` to the model as `ftll_t`: `thread` is
//! `ftll_thread`, `machine` is `ftll_machine`, `ask_user` is `ftll_ask_user`.

// MCP for everything
pub mod coverage;
pub mod http;
pub mod registry;
pub mod rpc;
pub mod tools;

use std::future::Future;
use std::pin::Pin;

pub use ftll_protocol::tool::ToolResult;
pub use http::Endpoint;
pub use registry::{Registry, ToolSpec};

/// The server's name, which OpenCode prefixes each tool's name with.
pub const SERVER: &str = "ftll";
/// Where OpenCode puts the calling session's id in a `tools/call`'s `_meta`.
pub const SESSION_META: &str = "ai.opencode/sessionID";

/// One tool call, as the server received it.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    /// The calling session, as the agent harness named it; `None` when it didn't.
    pub session: Option<String>,
    /// The tool's name in this server, such as `thread`.
    pub tool: String,
    /// A JSON object.
    pub arguments: serde_json::Value,
}

/// Runs the calls a server takes: resolves the caller and runs the tool, here or elsewhere.
pub trait Host: Send + Sync + 'static {
    fn call(&self, call: Call) -> Pin<Box<dyn Future<Output = ToolResult> + Send + '_>>;
}
