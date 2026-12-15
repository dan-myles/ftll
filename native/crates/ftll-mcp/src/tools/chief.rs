//! `chief` (the model sees `ftll_chief`): the Chief of Staff's own tool (C1, `docs/CHIEF.md`).
//! Only the chief's thread may call it; the caller comes from FTLL's link, never an argument.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::registry::ToolSpec;

pub const NAME: &str = "chief";

pub const SPEC: ToolSpec = ToolSpec {
    name: NAME,
    description: "Commander's own tool, for the Chief of Staff's thread only. `today`: what is going on across \
every repository and machine now (threads running per project, batches, what waits on the user, the newest open \
issues, machines online). `activity` (limit): what you have done, newest first, with your reasons.",
    schema,
};

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "action": { "type": "string", "enum": ["today", "activity"] },
            "limit": { "type": "integer", "minimum": 1, "maximum": 100 }
        },
        "required": ["action"],
        "additionalProperties": false
    })
}

pub const USAGE: &str = "Call it with `action`: `today`, or `activity` (limit).";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Args {
    Today,
    Activity {
        #[serde(default)]
        limit: Option<u32>,
    },
}
