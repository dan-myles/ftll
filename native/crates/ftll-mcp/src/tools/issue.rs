//! `issue` (the model sees `ftll_issue`): report friction outside the task, so it becomes the
//! fleet's to-do list instead of dying with the turn (I1). The caller is the thread FTLL's link
//! names, never an argument, and the report's context (machine, health, checkout, thread, model)
//! is filled in by FTLL.

use ftll_protocol::feedback::{
    MAX_COMMENT, MAX_DETAILS, MAX_INTENT, MAX_TAG, MAX_TAGS, MAX_TITLE, MAX_WORKAROUND,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::registry::ToolSpec;

pub const NAME: &str = "issue";

/// The most issues one search returns.
pub const MAX_SEARCH: u32 = 10;

pub const SPEC: ToolSpec = ToolSpec {
    name: NAME,
    description: "Report a problem outside your task, or a workaround you needed, even if the task \
succeeded: a tool that failed, a missing permission, a stale shim, a flaky command, config that fights \
other config, a bug in FTLL. The report stays on this commander. Whoever triages it sees the machine's \
health, the workspace, the revision and the thread ids, never your conversation. Redact only secrets such \
as passwords and API keys; keep internal names, hosts and paths, which make the failure traceable.\n\
`report` (title, intent, details, workaround, optional priority 0 urgent to 3 low, tags): if a similar \
issue is open, your report is added to it instead, and the answer says which. Report once, then carry on \
with your task. Give a short cause if known. Flag spending or architectural changes with decision. \
Use regression only if you reproduced a problem after its fix landed. `search` (query): open issues and merged fixes in this repo. `comment` (issue, body) and `workaround` (issue, \
body) add to an issue. An issue is named by its number, as `#12` or `12`. FTLL's own list, not GitHub's.\n\
A swarm's orchestrator given triage (its `triage_issues` setting) also has `triage` (issue and any of status: \
triage, todo, in_progress, blocked, closed; priority; tags) and `merge` (issue, into): the duplicate's reports \
move onto `into` and it closes.",
    schema,
};

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "action": {
                "type": "string",
                "enum": ["report", "search", "comment", "workaround", "triage", "merge"]
            },
            "status": { "type": "string", "enum": ["triage", "todo", "in_progress", "blocked", "closed"] },
            "into": { "type": ["string", "integer"], "description": "merge: the issue to keep." },
            "title": {
                "type": "string", "maxLength": MAX_TITLE,
                "description": "The problem in one line."
            },
            "intent": {
                "type": "string", "maxLength": MAX_INTENT,
                "description": "What you were trying to accomplish when you hit the problem."
            },
            "details": {
                "type": "string", "maxLength": MAX_DETAILS,
                "description": "What you tried and what happened. Quote the relevant error verbatim, with \
    internal names, hosts and paths, so the failure can be traced."
            },
            "workaround": {
                "type": "string", "maxLength": MAX_WORKAROUND,
                "description": "What got you past it, if anything."
            },
            "cause": { "type": "string", "maxLength": MAX_TITLE, "description": "The specific underlying failure, if known." },
            "decision": { "type": "string", "enum": ["cost", "architecture", "other"], "description": "A choice a person must make before work starts." },
            "regression": { "type": "boolean", "description": "Reproduced after the linked fix merged." },
            "priority": { "type": "integer", "minimum": 0, "maximum": 3 },
            "tags": {
                "type": "array", "maxItems": MAX_TAGS,
                "items": { "type": "string", "maxLength": MAX_TAG }
            },
            "query": { "type": "string", "maxLength": MAX_TITLE },
            "issue": { "type": ["string", "integer"], "description": "An issue's number: `#12` or `12`." },
            "body": { "type": "string", "maxLength": MAX_COMMENT }
        },
        "required": ["action"],
        "additionalProperties": false
    })
}

pub const USAGE: &str = "Call it with `action`: `report` (title, intent, details, workaround), `search` \
(query), `comment` (issue, body) or `workaround` (issue, body).";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Cost,
    Architecture,
    Other,
}

/// An issue's number, as `#12`, `"12"` or `12`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Seq(pub u64);

impl<'de> Deserialize<'de> for Seq {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let number = match &value {
            Value::Number(n) => n.as_u64(),
            Value::String(text) => text.trim().trim_start_matches('#').parse().ok(),
            _ => None,
        };
        number
            .filter(|n| *n > 0)
            .map(Seq)
            .ok_or_else(|| serde::de::Error::custom(format!("{value} is not an issue number")))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum Args {
    Report {
        title: String,
        intent: String,
        details: String,
        cause: Option<String>,
        decision: Option<Decision>,
        #[serde(default)]
        regression: bool,
        #[serde(default)]
        workaround: Option<String>,
        #[serde(default)]
        priority: Option<u8>,
        #[serde(default)]
        tags: Vec<String>,
    },
    Search {
        query: String,
    },
    Comment {
        issue: Seq,
        body: String,
    },
    Workaround {
        issue: Seq,
        body: String,
    },
    /// A swarm orchestrator given triage only.
    Triage {
        issue: Seq,
        #[serde(default)]
        status: Option<String>,
        #[serde(default)]
        priority: Option<u8>,
        #[serde(default)]
        tags: Option<Vec<String>>,
    },
    /// A swarm orchestrator given triage only.
    Merge {
        issue: Seq,
        into: Seq,
    },
}
