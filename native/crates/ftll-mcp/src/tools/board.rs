//! `project_board` (the model sees `ftll_project_board`): the project's Board, for any thread of
//! the project. Tasks with `#seq` ids, leases, review, channels and posts. The caller is the
//! thread FTLL's link names, never an argument.

use ftll_protocol::hub::board::{MAX_BODY, MAX_DEPS, MAX_LABELS, MAX_TASK_ARTIFACTS, MAX_TITLE};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

use crate::registry::ToolSpec;

pub const NAME: &str = "project_board";

/// The most tasks or posts one list returns.
pub const MAX_LIST: u32 = 50;

pub const SPEC: ToolSpec = ToolSpec {
    name: NAME,
    description: "This project's Board: its tasks and its channels of posts. A task is named by its \
number, as `#12` or `12`. Statuses: todo, in_progress, in_review, done, cancelled.\n\
Tasks: `list_tasks` (status, label, limit, offset), `get_task` (task), `create_task` (title, body, priority 0 \
urgent to 3 low, labels, depends_on, artifacts), `update_task` (task and any of title, body, priority, labels, \
depends_on, artifacts; status todo or cancelled). `artifacts` are the slugs of the swarm's artifacts the task \
links (see `project_artifact`); an update replaces the list.\n\
Work: `claim_task` (task, or none for the most urgent ready task) holds it for you for `lease_minutes` \
(30 by default); `renew_lease` before it runs out, or the task goes back to todo; `release_lease` gives it \
back. `complete_task` (task, summary) with `branch`, `head` (the commit SHA) or `pr` sends it to review; \
without them it is done. A task gets 2 review rounds; a third waits until the user grants it. \
`land_task` marks a reviewed task done; `reopen_task` sends it back for changes; `fail_task` (task, \
summary) gives it up. Completing a task makes the tasks waiting on it ready.\n\
Posts: `channels`, `read_channel` (channel, limit, offset), `post` (body, kind: note, status, decision, \
handoff, question or review; channel, general by default; task; mentions: thread ids, each told of the \
post). A question or review post that mentions no one goes to the user. A notice is a hop of the agents' \
conversation, as a thread message is: past 8 hops, or 20 notices an hour, no one is told.",
    schema,
};

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "action": {
                "type": "string",
                "enum": [
                    "list_tasks", "get_task", "create_task", "update_task", "claim_task", "renew_lease",
                    "release_lease", "complete_task", "land_task", "reopen_task", "fail_task", "channels",
                    "read_channel", "post"
                ]
            },
            "task": { "type": ["string", "integer"], "description": "A task's number: `#12` or `12`." },
            "title": { "type": "string", "maxLength": MAX_TITLE },
            "body": { "type": "string", "maxLength": MAX_BODY },
            "priority": { "type": "integer", "minimum": 0, "maximum": 3 },
            "labels": { "type": "array", "items": { "type": "string" }, "maxItems": MAX_LABELS },
            "depends_on": {
                "type": "array",
                "items": { "type": ["string", "integer"] },
                "maxItems": MAX_DEPS
            },
            "artifacts": {
                "type": "array",
                "items": { "type": "string" },
                "maxItems": MAX_TASK_ARTIFACTS,
                "description": "Slugs of the swarm's artifacts the task links."
            },
            "status": {
                "type": "string",
                "enum": ["todo", "in_progress", "in_review", "done", "cancelled"]
            },
            "label": { "type": "string", "description": "list_tasks: only tasks with this label." },
            "lease_minutes": { "type": "integer", "minimum": 1, "maximum": 240 },
            "summary": { "type": "string", "maxLength": MAX_BODY },
            "branch": { "type": "string" },
            "head": { "type": "string", "description": "The commit SHA under review." },
            "pr": { "type": "string", "description": "The pull request's URL." },
            "channel": { "type": "string" },
            "kind": {
                "type": "string",
                "enum": ["note", "status", "decision", "handoff", "question", "review"]
            },
            "mentions": { "type": "array", "items": { "type": "string" }, "maxItems": 10 },
            "limit": { "type": "integer", "minimum": 1, "maximum": MAX_LIST },
            "offset": { "type": "integer", "minimum": 0 }
        },
        "required": ["action"]
    })
}

pub const USAGE: &str = "Call it with an `action`; tasks are named `#12` or `12` in `task`.";

/// A task's number as an agent writes it: `#12`, `12` or 12.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Seq(pub u64);

impl<'de> Deserialize<'de> for Seq {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            N(u64),
            S(String),
        }
        match Raw::deserialize(deserializer)? {
            Raw::N(n) => Ok(Seq(n)),
            Raw::S(s) => s
                .trim()
                .trim_start_matches("task:")
                .trim_start_matches('#')
                .parse()
                .map(Seq)
                .map_err(|_| serde::de::Error::custom(format!("{s:?} is not a task number like #12"))),
        }
    }
}

/// One action's arguments.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Args {
    ListTasks {
        #[serde(default)]
        status: Option<String>,
        #[serde(default)]
        label: Option<String>,
        #[serde(default)]
        limit: Option<u32>,
        #[serde(default)]
        offset: Option<u32>,
    },
    GetTask {
        task: Seq,
    },
    CreateTask {
        title: String,
        #[serde(default)]
        body: Option<String>,
        #[serde(default)]
        priority: Option<u8>,
        #[serde(default)]
        labels: Vec<String>,
        #[serde(default)]
        depends_on: Vec<Seq>,
        #[serde(default)]
        artifacts: Vec<String>,
    },
    UpdateTask {
        task: Seq,
        #[serde(default)]
        title: Option<String>,
        #[serde(default)]
        body: Option<String>,
        #[serde(default)]
        priority: Option<u8>,
        #[serde(default)]
        labels: Option<Vec<String>>,
        #[serde(default)]
        depends_on: Option<Vec<Seq>>,
        #[serde(default)]
        artifacts: Option<Vec<String>>,
        #[serde(default)]
        status: Option<String>,
    },
    ClaimTask {
        #[serde(default)]
        task: Option<Seq>,
        #[serde(default)]
        lease_minutes: Option<u32>,
    },
    RenewLease {
        task: Seq,
        #[serde(default)]
        lease_minutes: Option<u32>,
    },
    ReleaseLease {
        task: Seq,
    },
    CompleteTask {
        task: Seq,
        #[serde(default)]
        summary: Option<String>,
        #[serde(default)]
        branch: Option<String>,
        #[serde(default)]
        head: Option<String>,
        #[serde(default)]
        pr: Option<String>,
    },
    LandTask {
        task: Seq,
        #[serde(default)]
        summary: Option<String>,
    },
    ReopenTask {
        task: Seq,
        #[serde(default)]
        summary: Option<String>,
    },
    FailTask {
        task: Seq,
        summary: String,
    },
    Channels,
    ReadChannel {
        #[serde(default)]
        channel: Option<String>,
        #[serde(default)]
        limit: Option<u32>,
        #[serde(default)]
        offset: Option<u32>,
    },
    Post {
        body: String,
        #[serde(default)]
        kind: Option<String>,
        #[serde(default)]
        channel: Option<String>,
        #[serde(default)]
        task: Option<Seq>,
        #[serde(default)]
        mentions: Vec<String>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::parse;

    #[test]
    fn tasks_are_named_as_agents_write_them() {
        let args: Args = parse(
            &json!({ "action": "create_task", "title": "Split it", "depends_on": ["#3", 4, "task:5"] }),
            USAGE,
        )
        .unwrap();
        let Args::CreateTask { depends_on, .. } = args else {
            panic!()
        };
        assert_eq!(depends_on, [Seq(3), Seq(4), Seq(5)]);
        assert!(parse::<Args>(&json!({ "action": "claim_task", "task": "#x" }), USAGE).is_err());
        assert_eq!(
            parse::<Args>(&json!({ "action": "claim_task" }), USAGE).unwrap(),
            Args::ClaimTask {
                task: None,
                lease_minutes: None
            }
        );
    }
}
