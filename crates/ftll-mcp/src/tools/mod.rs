//! The tools this crate defines, each with its spec and its typed arguments. They run on the
//! commander (`ftll-commander/src/tools/`), which parses the same types, so the schema the model
//! reads and the parser that checks it can't drift apart.
//!
//! Each tool takes an `action`, as B3's tools do, which keeps the tool list short.

pub mod ask;
// Automations: `project_hub` and its follow-up timers.
pub mod hub;
pub mod machines;
// Memory (H2)
pub mod memory;
pub mod thread;
pub mod timers;

use serde::de::DeserializeOwned;

use crate::ToolResult;
use crate::registry::ToolSpec;

/// The most bytes of text in one brief, follow-up or question.
pub const MAX_TEXT: usize = 32 * 1024;

/// Every tool here, in listing order.
pub fn defaults() -> [ToolSpec; 5] {
    [thread::SPEC, machines::SPEC, ask::SPEC, hub::SPEC, memory::SPEC]
}

/// `arguments` as `T`, or an error result for the agent that says what was wrong and how the
/// tool is called.
pub fn parse<T: DeserializeOwned>(arguments: &serde_json::Value, usage: &str) -> Result<T, ToolResult> {
    serde_json::from_value(arguments.clone())
        .map_err(|error| ToolResult::error(format!("Those arguments don't fit this tool: {error}. {usage}")))
}

/// `text` when it is at most [`MAX_TEXT`] bytes and not blank.
pub fn text(what: &str, text: &str) -> Result<(), ToolResult> {
    if text.trim().is_empty() {
        return Err(ToolResult::error(format!("`{what}` is empty.")));
    }
    if text.len() > MAX_TEXT {
        return Err(ToolResult::error(format!(
            "`{what}` is {} bytes; the most is {MAX_TEXT}.",
            text.len()
        )));
    }
    Ok(())
}
