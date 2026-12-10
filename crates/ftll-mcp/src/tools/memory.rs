//! `project_memory` (the model sees `ftll_project_memory`): the swarm's memory files, for the
//! threads of a project whose swarm is on. Unit H2; see `ftll_protocol::hub::memory`.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::registry::ToolSpec;

pub const NAME: &str = "project_memory";

pub const SPEC: ToolSpec = ToolSpec {
    name: NAME,
    description: "Your project's long-term memory, kept by FTLL as Markdown files with every change a \
revision. Files: INSTRUCTIONS.md (the user's rules: read them, you can't change them), MEMORY.md (a lean \
index and the user's open requests `R-<n>`; keep every open request's line), and facts/<name>.md, \
topics/<name>.md, episodic/<name>.md. Actions: `list` (files, requests, habits); `read` (paged by line); \
`search`; `history`; `append`, `edit` (replace `old` with `new`, once) and `write` (whole file), each \
with the `expected_revision` you last read (0 for a new file; optional for `append`); `revert` to an \
earlier revision; `propose_habit` (a behavioural rule that waits on probation until the user promotes \
it); `keep_habit` and `dismiss_habit` (orchestrator only); `open_request` (record something the user \
asked for; only the user closes it).",
    schema,
};

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "action": {
                "type": "string",
                "enum": ["list", "read", "search", "history", "append", "edit", "write", "revert",
                         "propose_habit", "keep_habit", "dismiss_habit", "open_request"],
                "description": "What to do."
            },
            "path": {
                "type": "string",
                "description": "read, history, append, edit, write, revert: the file, such as `MEMORY.md` or `facts/build.md`."
            },
            "offset": {
                "type": "integer", "minimum": 0,
                "description": "read: the first line to return, from 0."
            },
            "limit": {
                "type": "integer", "minimum": 1, "maximum": 1000,
                "description": "read: how many lines (200 by default). search: how many hits (50 at most)."
            },
            "query": {
                "type": "string",
                "description": "search: text to find, case-insensitive, in every file."
            },
            "text": {
                "type": "string",
                "description": "append, write: the text. propose_habit, open_request: the habit or the request."
            },
            "old": { "type": "string", "description": "edit: the exact text to replace, found once." },
            "new": { "type": "string", "description": "edit: what replaces it." },
            "expected_revision": {
                "type": "integer", "minimum": 0,
                "description": "append, edit, write, revert: the file's revision you read; the change is refused if it moved."
            },
            "revision": {
                "type": "integer", "minimum": 1,
                "description": "revert: the revision to go back to."
            },
            "habit": {
                "type": "integer", "minimum": 1,
                "description": "keep_habit, dismiss_habit: the habit's id, from list."
            }
        },
        "required": ["action"]
    })
}

pub const USAGE: &str = "Call it with `action` set to `list`; `read`, `history` (with `path`); `search` (with \
`query`); `append` or `write` (with `path`, `text`, `expected_revision`); `edit` (with `path`, `old`, \
`new`, `expected_revision`); `revert` (with `path`, `revision`, `expected_revision`); `propose_habit` or \
`open_request` (with `text`); `keep_habit` or `dismiss_habit` (with `habit`).";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    List,
    Read {
        path: String,
        #[serde(default)]
        offset: Option<u32>,
        #[serde(default)]
        limit: Option<u32>,
    },
    Search {
        query: String,
        #[serde(default)]
        limit: Option<u32>,
    },
    History {
        path: String,
    },
    Append {
        path: String,
        text: String,
        #[serde(default)]
        expected_revision: Option<u64>,
    },
    Edit {
        path: String,
        old: String,
        new: String,
        expected_revision: u64,
    },
    Write {
        path: String,
        text: String,
        expected_revision: u64,
    },
    Revert {
        path: String,
        revision: u64,
        expected_revision: u64,
    },
    ProposeHabit {
        text: String,
    },
    KeepHabit {
        habit: u32,
    },
    DismissHabit {
        habit: u32,
    },
    OpenRequest {
        text: String,
    },
}

/// What a paged `read` returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    pub path: String,
    pub revision: u64,
    pub offset: u32,
    pub lines: u32,
    pub total_lines: u32,
    /// Where the next page starts, when there is more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_offset: Option<u32>,
    pub text: String,
}

/// One `search` hit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hit {
    pub path: String,
    /// From 1.
    pub line: u32,
    pub text: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::parse;

    #[test]
    fn actions_parse_from_what_a_model_writes() {
        let append: Action = parse(
            &json!({ "action": "append", "path": "facts/test.md", "text": "a line" }),
            USAGE,
        )
        .unwrap();
        assert_eq!(
            append,
            Action::Append {
                path: "facts/test.md".into(),
                text: "a line".into(),
                expected_revision: None
            }
        );
        let error = parse::<Action>(
            &json!({ "action": "write", "path": "MEMORY.md", "text": "x" }),
            USAGE,
        )
        .unwrap_err();
        assert!(error.text.contains("expected_revision"), "{}", error.text);
        assert!(parse::<Action>(&json!({ "action": "promote_habit", "habit": 1 }), USAGE).is_err());
    }
}
