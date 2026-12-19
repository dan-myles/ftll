//! `canvas` (the model sees `ftll_canvas`): the Construct's canvas, for its own thread only
//! (`docs/GENERATIVE-CANVAS.md` §9). Iris draws by writing a ```canvas block in its reply; this
//! tool reads the canvas and draws outside a reply.

use serde::Deserialize;
use serde_json::{Value, json};

use crate::registry::ToolSpec;

pub const NAME: &str = "canvas";

pub const SPEC: ToolSpec = ToolSpec {
    name: NAME,
    description: "Construct's canvas beside your conversation, for your own thread only. Draw by writing a \
```canvas block in your reply: each line paints as it arrives. `describe`: the language, every block with its \
props, the house rules, what is on the canvas now (as language) and notes on lines that were refused. \
In a reply, always draw with the ```canvas block, so the canvas paints while the user reads: never `apply`. \
`apply` (source) is only for work outside a reply (an errand, a scheduled wake): a patch per line, \
answering the revision and any refusals. `clear`: empty the canvas.",
    schema,
};

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "action": { "type": "string", "enum": ["describe", "apply", "clear"] },
            "source": { "type": "string", "maxLength": 48000, "description": "Canvas language, one statement per line." }
        },
        "required": ["action"],
        "additionalProperties": false
    })
}

pub const USAGE: &str = "Call it with `action`: `describe`, `apply` (source) or `clear`.";

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Args {
    Describe,
    Apply { source: String },
    Clear,
}
