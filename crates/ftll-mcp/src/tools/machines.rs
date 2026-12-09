//! `machines` (the model sees `ftll_machines`): the user's machines, with status and load.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::registry::ToolSpec;

pub const NAME: &str = "machines";

pub const SPEC: ToolSpec = ToolSpec {
    name: NAME,
    description: "List the user's machines that can run FTLL threads: each one's id, name, whether it \
is online, and how many runs it has going. Pass a machine's id to the thread tool's `launch` to run there.",
    schema,
};

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "action": {
                "type": "string",
                "enum": ["list"],
                "description": "Only `list`, the default."
            }
        }
    })
}

pub const USAGE: &str = "Call it with no arguments, or `action` set to `list`.";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    #[default]
    List,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Args {
    #[serde(default)]
    pub action: Action,
}

/// One machine as `list` shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listed {
    pub id: String,
    pub name: String,
    pub online: bool,
    pub running_runs: u32,
    pub os: String,
    /// The machine the asking thread runs on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub yours: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::parse;

    #[test]
    fn list_is_the_default() {
        assert_eq!(parse::<Args>(&json!({}), USAGE).unwrap().action, Action::List);
        assert_eq!(
            parse::<Args>(&json!({ "action": "list" }), USAGE).unwrap().action,
            Action::List
        );
        assert!(parse::<Args>(&json!({ "action": "reboot" }), USAGE).is_err());
    }
}
