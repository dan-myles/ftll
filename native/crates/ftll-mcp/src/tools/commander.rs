//! One intake for ideas from Construct chat, project agents and paired clients.

use crate::registry::ToolSpec;
use serde::Deserialize;
use serde_json::json;

pub const NAME: &str = "commander";

pub const SPEC: ToolSpec = ToolSpec {
    name: NAME,
    description: "Send an idea to Construct with action idea and text. Construct finds the owning swarm and asks the user if the destination is unclear. An optional repo hint describes the work. FTLL attaches the calling thread and project. Do not repeat an idea you received from Construct.",
    schema: || {
        json!({
            "type":"object", "required":["action","text"], "additionalProperties":false,
            "properties":{
                "action":{"type":"string","enum":["idea"]},
                "text":{"type":"string","minLength":1,"maxLength":1024},
                "repo":{"type":"string","maxLength":160,"description":"Optional project name, never a caller identity."},
                "reason":{"type":"string","maxLength":500}
            }
        })
    },
};

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Args {
    Idea {
        text: String,
        repo: Option<String>,
        reason: Option<String>,
    },
}
