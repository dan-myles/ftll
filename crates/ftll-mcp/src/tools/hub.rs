//! `project_hub` (the model sees `ftll_project_hub`): a project's own tools. Automations add the
//! follow-up timers ([`super::timers`]); other units add their actions (`notify_user`, status)
//! beside them.

use serde_json::{Value, json};

use super::timers;
use crate::registry::ToolSpec;

pub const NAME: &str = "project_hub";

pub const SPEC: ToolSpec = ToolSpec {
    name: NAME,
    description: timers::DESCRIBE,
    schema,
};

fn schema() -> Value {
    let mut properties = timers::properties();
    properties.insert(
        "action".into(),
        json!({ "type": "string", "enum": timers::ACTIONS }),
    );
    json!({
        "type": "object",
        "properties": properties,
        "required": ["action"]
    })
}

pub const USAGE: &str = timers::USAGE;

/// Its arguments.
pub type Args = timers::TimerArgs;
