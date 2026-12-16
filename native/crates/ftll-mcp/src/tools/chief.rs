//! `chief` (the model sees `ftll_chief`): the Chief of Staff's own tool (C1, `docs/CHIEF.md`).
//! Only the chief's thread may call it; the caller comes from FTLL's link, never an argument.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::registry::ToolSpec;

pub const NAME: &str = "chief";

pub const SPEC: ToolSpec = ToolSpec {
    name: NAME,
    description: "Construct's own tool, for the Chief of Staff's thread only. `today`: what is going on across \
every repository and machine now (threads running per project, batches, what waits on the user, the newest open \
issues, machines online, tokens spent of today's budget). `activity` (limit): what you have done, newest first, \
with your reasons. `errand` starts work without a repository. Give a brief, optional output file name, \
and optional minutes and turns (each 1 to 30). Two can run at once. Read results in errands/<id>.md. \
Follow-ups, your ledger of what you promised or are waiting for: `follow_up` (what, owner, \
check_in_minutes) adds one and wakes you when it is due; `follow_ups` lists the open ones; `close_follow_up` (id) \
closes one. A follow-up checked 3 times without being closed goes to the user. Every call that changes \
something, with any tool, takes a `reason`: why you are doing it, for the user's activity log.",

    schema,
};

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "action": { "type": "string", "enum": ["today", "activity", "errand", "follow_up", "follow_ups", "close_follow_up"] },
            "limit": { "type": "integer", "minimum": 1, "maximum": 100 },
            "brief": { "type": "string", "maxLength": 8192 },
            "output": { "type": "string", "maxLength": 120 },
            "minutes": { "type": "integer", "minimum": 1, "maximum": 30 },
            "turns": { "type": "integer", "minimum": 1, "maximum": 30 },
            "what": { "type": "string", "maxLength": 1000 },
            "owner": { "type": "string", "maxLength": 200, "description": "Who you are waiting on: a thread, a swarm, the user." },
            "check_in_minutes": { "type": "integer", "minimum": 5, "maximum": 10080 },
            "id": { "type": "integer" },
            "reason": { "type": "string", "maxLength": 500 }
        },
        "required": ["action"],
        "additionalProperties": false
    })
}

pub const USAGE: &str = "Call it with `action`: `today`, `activity`, `errand` (brief), `follow_up`, `follow_ups` or `close_follow_up`.";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Args {
    Today,
    Errand(ftll_protocol::chief::ErrandSpec),
    Activity {
        #[serde(default)]
        limit: Option<u32>,
    },
    FollowUp {
        what: String,
        #[serde(default)]
        owner: Option<String>,
        #[serde(default)]
        check_in_minutes: Option<u32>,
    },
    FollowUps,
    CloseFollowUp {
        id: i64,
    },
}
