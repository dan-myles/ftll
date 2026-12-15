//! A swarm reaching beyond its project (H11), `project_hub`'s `list_hubs`, `message_project`,
//! `bootstrap_project` and `groom_board`:
//!
//! - `list_hubs`: every project with its swarm on, for any agent.
//! - `message_project`: one orchestrator to another project's, as an inbox event there. Hops are
//!   counted by the commander from the message being answered, never taken from arguments, and a
//!   third hop is refused; a `dedupe` key delivers a retry once; a project can turn messages off.
//! - `bootstrap_project`: a swarm set up in one call (goal, rules, notes, artifacts, tasks), for
//!   a project whose swarm was never configured. A `dedupe` key makes a retry create nothing twice.
//! - `groom_board`: what on the Board looks stale, mislabelled or misprioritized, as suggestions.

use ftll_protocol::ProjectId;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// The actions' names, for the tool's `action` enum.
pub const ACTIONS: [&str; 4] = [LIST_HUBS, MESSAGE_PROJECT, BOOTSTRAP_PROJECT, GROOM_BOARD];
pub const LIST_HUBS: &str = "list_hubs";
pub const MESSAGE_PROJECT: &str = "message_project";
pub const BOOTSTRAP_PROJECT: &str = "bootstrap_project";
pub const GROOM_BOARD: &str = "groom_board";

/// The most hops a conversation between projects' orchestrators goes: a message, and its answer.
/// A reply to the answer (hop 3) is refused.
pub const MAX_PROJECT_HOPS: u32 = 2;
/// The most characters of a message's subject, and of its body.
pub const MAX_SUBJECT: usize = 200;
pub const MAX_BODY: usize = 8_000;
/// The most characters of a dedupe key.
pub const MAX_DEDUPE: usize = 200;
/// The most artifacts and tasks one bootstrap seeds.
pub const MAX_SEED_ARTIFACTS: usize = 20;
pub const MAX_SEED_TASKS: usize = 100;
/// The most bytes of one seeded artifact's text.
pub const MAX_SEED_ARTIFACT: usize = 256 * 1024;

pub const USAGE: &str = "`list_hubs` takes nothing. `message_project` takes the `project` to write to, a \
`subject`, a `body`, and optionally `reply_to` (the inbox event id of the message you answer) and `dedupe`. \
`bootstrap_project` takes a `goal` and optionally `project` (yours when left out), `instructions`, `memory`, \
`artifacts` ([{slug, title, content}]), `tasks` ([{title, body, priority, labels}]), `model`, \
`implementation_model`, `review_model`, `accept_messages` and `dedupe`. `groom_board` takes nothing.";

/// The actions' properties, for the tool's schema.
pub fn properties() -> Map<String, Value> {
    let json = json!({
        "project": {
            "type": "string",
            "description": "message_project: the project to write to (list_hubs has them). bootstrap_project: the project to set up; yours when left out."
        },
        "subject": { "type": "string", "maxLength": MAX_SUBJECT, "description": "message_project: one line." },
        "reply_to": {
            "type": "integer",
            "description": "message_project: the id of the `project_message` inbox event you answer. A conversation goes two hops: a message and its answer."
        },
        "goal": { "type": "string", "description": "bootstrap_project: what the project works toward." },
        "instructions": {
            "type": "string",
            "description": "bootstrap_project: the project's rules, written to INSTRUCTIONS.md while it is still empty."
        },
        "memory": { "type": "string", "description": "bootstrap_project: durable notes, written to MEMORY.md." },
        "artifacts": {
            "type": "array",
            "maxItems": MAX_SEED_ARTIFACTS,
            "items": {
                "type": "object",
                "properties": {
                    "slug": { "type": "string" },
                    "title": { "type": "string" },
                    "content": { "type": "string", "description": "Markdown." }
                },
                "required": ["slug", "content"]
            },
            "description": "bootstrap_project: Markdown artifacts to publish, pinned."
        },
        "tasks": {
            "type": "array",
            "maxItems": MAX_SEED_TASKS,
            "items": {
                "type": "object",
                "properties": {
                    "title": { "type": "string" },
                    "body": { "type": "string" },
                    "priority": { "type": "integer", "minimum": 0, "maximum": 3 },
                    "labels": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["title"]
            },
            "description": "bootstrap_project: Board tasks to start with."
        },
        "model": { "type": "string", "description": "bootstrap_project: the orchestrator's model." },
        "implementation_model": {
            "type": "string",
            "description": "bootstrap_project: the model workers launched to implement run on."
        },
        "review_model": {
            "type": "string",
            "description": "bootstrap_project: the model workers launched to review run on."
        },
        "accept_messages": {
            "type": "boolean",
            "description": "bootstrap_project: whether other projects' orchestrators may message it; on when left out."
        }
    });
    match json {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

/// One federation action's arguments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum FederationArgs {
    ListHubs,
    MessageProject(Message),
    BootstrapProject(Bootstrap),
    GroomBoard,
}

/// `message_project`'s arguments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub project: ProjectId,
    pub subject: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub reply_to: Option<u64>,
    #[serde(default)]
    pub dedupe: Option<String>,
}

impl Message {
    /// Why it can't be sent as given, if it can't.
    pub fn check(&self) -> Result<(), String> {
        let subject = self.subject.trim();
        if subject.is_empty() || subject.chars().count() > MAX_SUBJECT {
            return Err(format!("`subject` is 1 to {MAX_SUBJECT} characters."));
        }
        if self.body.chars().count() > MAX_BODY {
            return Err(format!("`body` is at most {MAX_BODY} characters."));
        }
        dedupe_ok(self.dedupe.as_deref())
    }
}

fn dedupe_ok(dedupe: Option<&str>) -> Result<(), String> {
    match dedupe {
        Some(key) if key.trim().is_empty() || key.len() > MAX_DEDUPE => {
            Err(format!("`dedupe` is 1 to {MAX_DEDUPE} bytes."))
        }
        _ => Ok(()),
    }
}

/// One artifact a bootstrap publishes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeedArtifact {
    pub slug: String,
    #[serde(default)]
    pub title: Option<String>,
    pub content: String,
}

/// One task a bootstrap puts on the Board.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeedTask {
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub priority: Option<u8>,
    #[serde(default)]
    pub labels: Vec<String>,
}

/// `bootstrap_project`'s arguments.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Bootstrap {
    #[serde(default)]
    pub project: Option<ProjectId>,
    pub goal: String,
    #[serde(default)]
    pub instructions: Option<String>,
    #[serde(default)]
    pub memory: Option<String>,
    #[serde(default)]
    pub artifacts: Vec<SeedArtifact>,
    #[serde(default)]
    pub tasks: Vec<SeedTask>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub implementation_model: Option<String>,
    #[serde(default)]
    pub review_model: Option<String>,
    #[serde(default)]
    pub accept_messages: Option<bool>,
    #[serde(default)]
    pub dedupe: Option<String>,
}

impl Bootstrap {
    /// Why it can't be taken as given, if it can't. The whole payload is checked before anything
    /// is written.
    pub fn check(&self) -> Result<(), String> {
        if self.goal.trim().is_empty() {
            return Err("`goal` is empty.".into());
        }
        if self.artifacts.len() > MAX_SEED_ARTIFACTS || self.tasks.len() > MAX_SEED_TASKS {
            return Err(format!(
                "at most {MAX_SEED_ARTIFACTS} artifacts and {MAX_SEED_TASKS} tasks."
            ));
        }
        if let Some(artifact) = self
            .artifacts
            .iter()
            .find(|a| a.content.is_empty() || a.content.len() > MAX_SEED_ARTIFACT)
        {
            return Err(format!(
                "artifact `{}` is 1 to {MAX_SEED_ARTIFACT} bytes of Markdown.",
                artifact.slug
            ));
        }
        let mut slugs = std::collections::HashSet::new();
        if let Some(artifact) = self.artifacts.iter().find(|a| !slugs.insert(a.slug.as_str())) {
            return Err(format!("artifact `{}` is named twice.", artifact.slug));
        }
        if let Some(task) = self
            .tasks
            .iter()
            .find(|t| t.title.trim().is_empty() || t.priority.is_some_and(|p| p > 3))
        {
            return Err(format!(
                "every task has a title and a priority of 0 to 3 (`{}`).",
                task.title
            ));
        }
        dedupe_ok(self.dedupe.as_deref())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bootstrap_is_checked_whole_before_anything_is_written() {
        let args: FederationArgs = serde_json::from_value(json!({
            "action": "bootstrap_project", "goal": "Ship it",
            "tasks": [{ "title": "One" }, { "title": "Two", "priority": 1, "labels": ["api"] }],
            "artifacts": [{ "slug": "spec", "content": "# Spec" }], "dedupe": "k1"
        }))
        .unwrap();
        let FederationArgs::BootstrapProject(boot) = args else {
            panic!("bootstrap_project")
        };
        assert_eq!(boot.check(), Ok(()));
        let mut twice = boot.clone();
        twice.artifacts.push(twice.artifacts[0].clone());
        assert!(twice.check().unwrap_err().contains("twice"));
        let mut urgent = boot;
        urgent.tasks[0].priority = Some(9);
        assert!(urgent.check().is_err());
        let message = Message {
            project: "p2".into(),
            subject: " ".into(),
            body: String::new(),
            reply_to: None,
            dedupe: None,
        };
        assert!(message.check().unwrap_err().contains("subject"));
    }
}
