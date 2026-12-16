//! Named secrets for a thread's own command. The caller is always the session on the link.
use crate::registry::ToolSpec;
use serde::Deserialize;
use serde_json::json;
use std::collections::BTreeMap;

pub const NAME: &str = "secret";
pub const SPEC: ToolSpec = ToolSpec {
    name: NAME,
    description: "List vault names and scopes or run a shell command in this thread's checkout. \
Use env like {\"TOKEN\":\"secret:DEPLOY_TOKEN\"}. Only that child receives the values. \
Never print or save credentials. Output is scrubbed and bounded. Requires a live construct.",
    schema: || {
        json!({
            "type":"object","additionalProperties":false,"required":["action"],
            "properties":{
                "action":{"type":"string","enum":["list","run"]},
                "command":{"type":"string","description":"run: shell line, with no secret values."},
                "env":{"type":"object","additionalProperties":{"type":"string"},"description":"run: variable to secret:NAME."},
                "timeout":{"type":"integer","minimum":1,"maximum":600},
                "after":{"type":"string","description":"list: continue after this name."}
            }
        })
    },
};

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Action {
    List {
        after: Option<String>,
    },
    Run {
        command: String,
        env: BTreeMap<String, String>,
        timeout: Option<u64>,
    },
}
