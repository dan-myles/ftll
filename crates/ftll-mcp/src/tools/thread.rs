//! `thread` (the model sees `ftll_thread`): start threads on any machine and follow them.

use ftll_protocol::{MachineId, ProjectId, RunId, ThreadId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::registry::ToolSpec;

pub const NAME: &str = "thread";

/// Turn items `read` returns when the agent doesn't say, and the most it may ask for.
pub const READ_DEFAULT: u32 = 20;
pub const READ_MAX: u32 = 200;
/// Seconds `wait` waits when the agent doesn't say, and the most it may ask for. Below the
/// execution timeout FTLL gives OpenCode for its tools.
pub const WAIT_DEFAULT: u64 = 300;
pub const WAIT_MAX: u64 = 900;

pub const SPEC: ToolSpec = ToolSpec {
    name: NAME,
    description: "Start FTLL threads (other agents) on any of the user's machines and follow them. \
Actions: `launch` starts a thread in your project with `brief` as its first message and returns its id \
(placement picks a machine unless you name one); `list` shows the threads you launched; `read` shows a \
thread's latest transcript; `wait` waits until a thread's agent finishes its turn and returns its last \
message; `send` sends a thread you launched a follow-up message. A machine that is offline gets \
follow-ups when it is back.",
    schema,
};

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "action": {
                "type": "string",
                "enum": ["launch", "list", "read", "wait", "send"],
                "description": "What to do."
            },
            "brief": {
                "type": "string",
                "description": "launch: the new thread's first message, its whole task."
            },
            "project": {
                "type": "string",
                "description": "launch: the project, which must be yours. Leave it out to use yours."
            },
            "machine": {
                "type": "string",
                "description": "launch: the machine to run on (see the machines tool). Leave it out to let FTLL place it."
            },
            "model": {
                "type": "string",
                "description": "launch: `provider/model` for the new thread. Leave it out to use your own model."
            },
            "title": {
                "type": "string",
                "description": "launch: the new thread's title."
            },
            "thread": {
                "type": "string",
                "description": "read, wait, send: the thread's id, as launch or list gave it."
            },
            "last": {
                "type": "integer",
                "minimum": 1,
                "maximum": READ_MAX,
                "description": "read: how many of the latest transcript entries to show (20 by default)."
            },
            "timeout_secs": {
                "type": "integer",
                "minimum": 1,
                "maximum": WAIT_MAX,
                "description": "wait: the most seconds to wait (300 by default)."
            },
            "text": {
                "type": "string",
                "description": "send: the message."
            }
        },
        "required": ["action"]
    })
}

/// How the tool is called, for an agent that got it wrong.
pub const USAGE: &str = "Call it with `action` set to `launch` (with `brief`), `list`, `read` (with \
`thread`), `wait` (with `thread`) or `send` (with `thread` and `text`).";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    Launch(Launch),
    List,
    Read(Read),
    Wait(Wait),
    Send(Send),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Launch {
    pub brief: String,
    #[serde(default)]
    pub project: Option<ProjectId>,
    #[serde(default)]
    pub machine: Option<MachineId>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Read {
    pub thread: ThreadId,
    #[serde(default)]
    pub last: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Wait {
    pub thread: ThreadId,
    #[serde(default)]
    pub timeout_secs: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Send {
    pub thread: ThreadId,
    pub text: String,
}

/// What `launch` returns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Launched {
    pub thread: ThreadId,
    pub machine: MachineId,
    /// The run the brief started, once the machine took it; `None` while it waits for the
    /// machine to come back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<RunId>,
    pub status: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::parse;

    #[test]
    fn actions_parse_from_what_a_model_writes() {
        let launch: Action = parse(
            &json!({ "action": "launch", "brief": "Reply with exactly: pong", "machine": "studio" }),
            USAGE,
        )
        .unwrap();
        assert_eq!(
            launch,
            Action::Launch(Launch {
                brief: "Reply with exactly: pong".into(),
                project: None,
                machine: Some("studio".into()),
                model: None,
                title: None,
            })
        );
        let list: Action = parse(&json!({ "action": "list", "extra": 1 }), USAGE).unwrap();
        assert_eq!(list, Action::List);
        let wait: Action = parse(&json!({ "action": "wait", "thread": "t1" }), USAGE).unwrap();
        assert_eq!(
            wait,
            Action::Wait(Wait {
                thread: "t1".into(),
                timeout_secs: None
            })
        );
    }

    #[test]
    fn a_wrong_call_says_how_the_tool_is_called() {
        let error = parse::<Action>(&json!({ "action": "launch" }), USAGE).unwrap_err();
        assert!(error.error);
        assert!(error.text.contains("brief"), "{}", error.text);
        assert!(error.text.contains(USAGE));
        let error = parse::<Action>(&json!({ "action": "fly" }), USAGE).unwrap_err();
        assert!(error.text.contains("unknown variant"), "{}", error.text);
    }
}
