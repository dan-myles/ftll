//! The tools this crate defines, each with its spec and its typed arguments. They run on the
//! commander (`ftll-commander/src/tools/`), which parses the same types, so the schema the model
//! reads and the parser that checks it can't drift apart.
//!
//! Each tool takes an `action`, as B3's tools do, which keeps the tool list short.

// Artifacts (H5)
pub mod artifact;
// Build hosts and device mirrors (F1)
pub mod ask;
// Builds (F2): `ftll_build`.
pub mod build;
pub mod devices;
pub mod secret;
// Named swarms (H7): `captain_drive`.
pub mod captain;
// MCP for everything: actions that are one protocol command each, and the rest of FTLL's tools.
pub mod commands;
pub mod fleet;
// Hub finish (H11)
pub mod federation;
// Board: `project_board`.
pub mod board;
// Automations: `project_hub` and its follow-up timers.
pub mod hub;
// The Chief of Staff (C1): `ftll_chief`.
pub mod chief;
// The generative canvas (G1)
pub mod canvas;
pub mod commander;
pub mod decision;
// Issues agents file (I1): `ftll_issue`.
pub mod issue;
pub mod machines;
// Memory (H2)
pub mod memory;
pub mod thread;
// Baku (B1): `ftll_3d`, which a satellite lists itself where Baku runs.
pub mod three_d;
pub mod timers;
// Agents' visuals (V1)
pub mod visual;

use serde::de::DeserializeOwned;

use crate::ToolResult;
use crate::registry::ToolSpec;

/// The most bytes of text in one brief, follow-up or question.
pub const MAX_TEXT: usize = 32 * 1024;

/// Every tool an agent in a thread gets, in listing order.
pub fn defaults() -> Vec<ToolSpec> {
    let mut tools = vec![
        thread::SPEC,
        machines::SPEC,
        ask::SPEC,
        hub::SPEC,
        memory::SPEC,
        board::SPEC,
        ask::PRIVATE,
        // Agents' visuals (V1)
        visual::SPEC,
        // Artifacts (H5)
        artifact::SPEC,
        // Named swarms (H7)
        captain::SPEC,
        // Builds (F2)
        build::SPEC,
        secret::SPEC,
        // Build hosts and device mirrors (F1)
        devices::SPEC,
        // Issues agents file (I1)
        issue::SPEC,
        // The Chief of Staff (C1): listed to every thread, answered only for the chief's.
        chief::SPEC,
        // The generative canvas (G1)
        canvas::SPEC,
        commander::SPEC,
    ];
    tools.extend(
        fleet::specs()
            .into_iter()
            .filter(|spec| !OUTSIDE_ONLY.contains(&spec.name)),
    );
    tools
}

/// Tools only an agent outside FTLL gets: its mailbox, and a swarm's memory as the user edits it.
// Artifacts (H5): and its artifacts, as the user reviews them.
pub const OUTSIDE_ONLY: &[&str] = &[fleet::MEMORY, fleet::INBOX, fleet::ARTIFACT];
/// Tools only an agent in a thread gets: they act for that thread.
pub const THREADS_ONLY: &[&str] = &[
    ask::NAME,
    ask::PRIVATE.name,
    hub::NAME,
    memory::NAME,
    board::NAME,
    visual::NAME,
    // Artifacts (H5)
    artifact::NAME,
    // Named swarms (H7)
    captain::NAME,
    // Builds (F2): a build carries the calling thread's code.
    build::NAME,
    secret::NAME,
    // Build hosts and device mirrors (F1): a lease is a thread's.
    devices::NAME,
    // Issues agents file (I1): a report carries the calling thread's context.
    issue::NAME,
    // The Chief of Staff (C1)
    chief::NAME,
    // The generative canvas (G1)
    canvas::NAME,
];

/// Every tool an agent outside FTLL gets (`ftll mcp`, the commander's `/mcp`, `ftll call`).
pub fn outside() -> Vec<ToolSpec> {
    let mut tools = vec![thread::SPEC, machines::SPEC, commander::SPEC];
    tools.extend(fleet::specs());
    tools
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
