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
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Every tool this crate defines: `thread`, `machines`, `ask_user`, `project_hub`, `project_memory`.
    pub fn with_defaults() -> Self {
        let mut registry = Self::new();
        for spec in crate::tools::defaults() {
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_unit_adds_its_tool_beside_the_defaults() {
        let mut registry = Registry::with_defaults();
        let names: Vec<_> = registry.tools().iter().map(|t| t.name).collect();
        assert_eq!(
            names,
            ["thread", "machines", "ask_user", "project_hub", "project_memory"]
        );
        registry.add(ToolSpec {
            name: "project_board",
            description: "The project's Board.",
            schema: || json!({ "type": "object" }),
        });
        assert!(registry.get("project_board").is_some());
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
