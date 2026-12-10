//! The MCP catalog's Executor side. The catalog itself (every MCP server defined once on the
//! commander, `config.mcp_*`, referenced from loadouts) is loadouts'; see `crate::config`. These
//! commands start an entry on the commander to list its tools, and register it as an Executor app,
//! so agents reach it through the one `executor` MCP server and only `executor` is synced to
//! machines. See `docs/COMMANDER.md` §2.7.
//!
//! The commander serves each entry it registers on a loopback gateway, so Executor reaches stdio
//! servers too, and secrets stay in the commander's store.
//!
//! Wire names are dotted under `catalog.`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::Millis;

/// The most tools a test or registration lists.
pub const MAX_TOOLS: usize = 1024;

/// Where an entry is registered in Executor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exposed {
    /// Executor's id for the app.
    pub app: String,
    /// Its slug: its tools are `tools.<slug>.<tool>` in Executor's `search`.
    pub slug: String,
    pub at: Millis,
}

/// A tool an entry's server lists.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tool {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

/// Catalog commands a client sends its commander. `catalog.exposed` needs `read`; the others start
/// the server on the commander, so they need `admin`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// Which entries are registered in Executor, and as what.
    #[serde(rename = "catalog.exposed")]
    Exposed,
    /// Start (or connect to) the entry's server on the commander and list its tools.
    #[serde(rename = "catalog.test")]
    Test { name: String },
    /// Register the entry as an Executor app, so agents reach its tools through `executor`.
    #[serde(rename = "catalog.to_executor")]
    ToExecutor { name: String },
}

impl Command {
    pub fn changes(&self) -> bool {
        !matches!(self, Command::Exposed)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    /// Registered entries, by name.
    #[serde(rename = "catalog.exposures")]
    Exposures { exposed: BTreeMap<String, Exposed> },
    #[serde(rename = "catalog.tested")]
    Tested { tools: Vec<Tool> },
    #[serde(rename = "catalog.exposed")]
    Exposed { exposed: Exposed, tools: Vec<String> },
}

/// What happened, in the commander's log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event")]
pub enum Event {
    #[serde(rename = "catalog.exposed")]
    Exposed { name: String, exposed: Exposed },
}
