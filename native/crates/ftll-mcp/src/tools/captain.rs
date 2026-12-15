//! `captain_drive` (the model sees `ftll_captain_drive`): a named swarm's Drive, for its
//! orchestrator and, read-only for `CREW.md` and `skills/`, its threads. Unit H7; see
//! `ftll_protocol::captain`.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::registry::ToolSpec;

pub const NAME: &str = "captain_drive";

pub const SPEC: ToolSpec = ToolSpec {
    name: NAME,
    description: "Your named swarm's Drive, Markdown files FTLL keeps with every change a revision. \
Files: AGENTS.md (the orchestrator's own rules), CREW.md (rules every one of the swarm's threads gets \
each turn), NOTES.md (plan and working notes), and skills/<name>.md, reports/<name>.md, handoffs/<name>.md. \
Commander also reads its errand results at errands/<id>.md. The orchestrator may edit its own notes; its threads may only `list`, `read` and `history` CREW.md and skills/. \
Actions: `list`; `read` (optionally at a `revision`); `history`; `write` (whole file) and `append`, each \
with the `expected_revision` you last read (0 for a new file; optional for `append`).",
    schema,
};

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "action": {
                "type": "string",
                "enum": ["list", "read", "history", "write", "append"],
                "description": "What to do."
            },
            "path": {
                "type": "string",
                "description": "read, history, write, append: the file, such as `NOTES.md` or `skills/review.md`."
            },
            "revision": {
                "type": "integer", "minimum": 1,
                "description": "read: an earlier revision to read."
            },
            "text": {
                "type": "string",
                "description": "write: the whole new text. append: the text to add at the end."
            },
            "expected_revision": {
                "type": "integer", "minimum": 0,
                "description": "write, append: the file's revision you read; the change is refused if it moved."
            }
        },
        "required": ["action"]
    })
}

pub const USAGE: &str = "Call it with `action` set to `list`; `read` (with `path`, optional `revision`); \
`history` (with `path`); `write` (with `path`, `text`, `expected_revision`); `append` (with `path`, `text`, \
optional `expected_revision`).";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    List,
    Read {
        path: String,
        #[serde(default)]
        revision: Option<u64>,
    },
    History {
        path: String,
    },
    Write {
        path: String,
        text: String,
        expected_revision: u64,
    },
    Append {
        path: String,
        text: String,
        #[serde(default)]
        expected_revision: Option<u64>,
    },
}
