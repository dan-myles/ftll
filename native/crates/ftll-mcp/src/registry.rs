//! The tools a server lists. A unit that brings a tool adds its [`ToolSpec`] with
//! [`Registry::add`] (the hub's `project_board`, say), from its own module; the server only looks
//! names up here.

use serde_json::{Value, json};

/// One tool: its name in the server, what the model reads about it, and its arguments' schema.
#[derive(Debug, Clone, Copy)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    /// The JSON Schema of the arguments object.
    pub schema: fn() -> Value,
}

impl ToolSpec {
    /// The tool as `tools/list` lists it.
    pub fn listing(&self) -> Value {
        json!({
            "name": self.name,
            "description": self.description,
            "inputSchema": (self.schema)(),
        })
    }
}

/// The tools a server offers, in the order they were added.
#[derive(Debug, Clone, Default)]
pub struct Registry {
    tools: Vec<ToolSpec>,
    // Baku (B1)
    gates: Vec<(&'static str, Gate)>,
}

/// Whether a tool is listed now: a tool only some machines can run (`3d`, B1).
#[derive(Clone)]
pub struct Gate(pub std::sync::Arc<dyn Fn() -> bool + Send + Sync>);

impl std::fmt::Debug for Gate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Gate")
    }
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Every tool an agent in a thread gets ([`crate::tools::defaults`]).
    pub fn with_defaults() -> Self {
        let mut registry = Self::new();
        for spec in crate::tools::defaults() {
            registry.add(spec);
        }
        registry
    }

    /// Every tool an agent outside FTLL gets ([`crate::tools::outside`]).
    pub fn outside() -> Self {
        let mut registry = Self::new();
        for spec in crate::tools::outside() {
            registry.add(spec);
        }
        registry
    }

    /// Adds `spec`. A second tool of the same name is a bug in whoever added it.
    pub fn add(&mut self, spec: ToolSpec) -> &mut Self {
        assert!(self.get(spec.name).is_none(), "two tools are named {}", spec.name);
        self.tools.push(spec);
        self
    }

    pub fn get(&self, name: &str) -> Option<&ToolSpec> {
        self.tools.iter().find(|spec| spec.name == name)
    }

    pub fn tools(&self) -> &[ToolSpec] {
        &self.tools
    }

    // Baku (B1)
    /// Adds `spec`, listed only while `open` says so.
    pub fn add_gated(&mut self, spec: ToolSpec, open: Gate) -> &mut Self {
        self.add(spec);
        self.gates.push((spec.name, open));
        self
    }

    /// The tools `tools/list` lists now: every one whose gate, if it has one, is open.
    pub fn listed(&self) -> Vec<ToolSpec> {
        self.tools
            .iter()
            .filter(|spec| {
                self.gates
                    .iter()
                    .filter(|(name, _)| *name == spec.name)
                    .all(|(_, gate)| (gate.0)())
            })
            .copied()
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_unit_adds_its_tool_beside_the_defaults() {
        let mut registry = Registry::with_defaults();
        let names: Vec<_> = registry.tools().iter().map(|t| t.name).collect();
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
        assert!(!names.contains(&"inbox"), "a thread has no mailbox");
        let outside: Vec<_> = Registry::outside().tools().iter().map(|t| t.name).collect();
        assert!(outside.contains(&"inbox") && !outside.contains(&"ask_user"));
        // Every schema is an object with an action, and lists one-command actions too.
        for spec in Registry::outside().tools() {
            let schema = (spec.schema)();
            assert_eq!(schema["type"], "object", "{}", spec.name);
            assert!(schema["properties"]["action"].is_object(), "{}", spec.name);
        }
        registry.add(ToolSpec {
            // Artifacts (H5) took `project_artifact`; a tool no unit has yet.
            name: "project_dream",
            description: "The project's dreams.",
            schema: || json!({ "type": "object" }),
        });
        assert!(registry.get("project_dream").is_some());
        let listed = registry.get("thread").unwrap().listing();
        assert_eq!(listed["inputSchema"]["type"], "object");
        assert_eq!(listed["inputSchema"]["required"], json!(["action"]));
    }

    #[test]
    #[should_panic(expected = "two tools are named thread")]
    fn a_name_is_taken_once() {
        let mut registry = Registry::with_defaults();
        registry.add(crate::tools::thread::SPEC);
    }
}
