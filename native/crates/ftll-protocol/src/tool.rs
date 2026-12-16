//! FTLL's agent tools: what an agent's tool call looks like on its way from the satellite that
//! hosts the `ftll` MCP server to the commander that runs it, and the questions agents ask the
//! user.
//!
//! **Tool calls.** An agent in OpenCode calls a tool of the `ftll` MCP server its satellite hosts.
//! The satellite works out which thread is calling from the session OpenCode names (never from the
//! call's arguments), and sends the call up its link as [`crate::machine::Uplink::ToolCall`]. The
//! commander checks that the thread is that satellite's, runs the tool with the thread's
//! permissions, and answers [`crate::Reply::ToolResult`]. The call's [`ToolCall::request`] is its
//! idempotency key: a call resent on a new link after the old one dropped runs once.
//!
//! **Questions.** `ask_user` puts a [`Question`] in the commander's log (`tool.asked`) and waits
//! for the user's answer (`tool.answered`), which a client gives with [`Command::Answer`].
//!
//! Wire names are dotted under `tool.`.

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::ids::{MachineId, ProjectId, RequestId, ThreadId};

/// The most bytes a tool call's arguments may take, as JSON.
pub const MAX_ARGUMENTS: usize = 64 * 1024;
/// The most bytes of text a tool result carries; longer results are cut, saying so.
pub const MAX_RESULT: usize = 64 * 1024;
/// The most bytes a question, or its answer, may take.
pub const MAX_QUESTION: usize = 4 * 1024;
/// The most options a question may offer.
pub const MAX_OPTIONS: usize = 8;

/// An agent's call to one of FTLL's tools, as its satellite forwards it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolCall {
    /// Chosen by the satellite for this one call, and kept when the call is resent.
    pub request: RequestId,
    /// The thread whose agent called, as the satellite resolved it from the calling session.
    pub caller: ThreadId,
    /// The active run on that satellite, if any. A later turn must not inherit its waits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<crate::RunId>,
    /// The tool's name in the `ftll` server, such as `thread`.
    pub tool: String,
    /// A JSON object, as the agent wrote it.
    pub arguments: serde_json::Value,
    // Artifacts (H5)
    /// A file the satellite read from the caller's checkout and put on the commander as a blob
    /// before sending the call: what an agent's `path` argument became. Set by the satellite,
    /// never from arguments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upload: Option<Upload>,
    // Issues agents file (I1)
    /// The caller's checkout, read by the satellite for an `ftll_issue` call. Set by the
    /// satellite, never from arguments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkout: Option<crate::feedback::Checkout>,
}

// Artifacts (H5)
/// A file an agent named, uploaded by its satellite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Upload {
    pub blob: crate::lane::BlobId,
    pub size: u64,
    /// The path the agent gave, relative to its checkout.
    pub path: String,
}

/// What a tool gives the agent back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolResult {
    pub text: String,
    /// The call failed; `text` says why and what to do.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub error: bool,
}

impl ToolResult {
    pub fn ok(text: impl Into<String>) -> Self {
        Self {
            text: cut(text.into()),
            error: false,
        }
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self {
            text: cut(text.into()),
            error: true,
        }
    }

    /// `value` as pretty JSON.
    pub fn json(value: &impl Serialize) -> Self {
        match serde_json::to_string_pretty(value) {
            Ok(text) => Self::ok(text),
            Err(error) => Self::error(format!("FTLL could not encode the result: {error}")),
        }
    }
}

/// `text` cut to [`MAX_RESULT`] bytes on a character boundary, saying so.
fn cut(mut text: String) -> String {
    if text.len() <= MAX_RESULT {
        return text;
    }
    let mut end = MAX_RESULT - 64;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
    text.push_str("\n… (cut: the result was too long)");
    text
}

crate::ids::id!(
    /// A question an agent asked the user.
    QuestionId
);

/// A question from an agent, waiting for the user or answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    pub id: QuestionId,
    /// The thread whose agent asked.
    pub thread: ThreadId,
    pub machine: MachineId,
    pub project: ProjectId,
    pub text: String,
    /// Answers to pick from; the user may also write their own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision_card: Option<Box<crate::queue::Decision>>,
    pub asked_at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answered_at: Option<Millis>,
    // Push hooks (N3)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push_hooks: Option<Box<crate::git::PushHooks>>,
    // Private requests (N3). Only the vault name is public.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_name: Option<String>,
}

/// Tool commands a client sends its commander.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// Questions agents asked that wait for an answer, oldest first. Replies
    /// [`crate::Reply::Questions`].
    #[serde(rename = "tool.questions")]
    Questions,
    /// Answer a question. Answering again with the same answer is accepted; with another, refused.
    #[serde(rename = "tool.answer")]
    Answer { question: QuestionId, answer: String },
    // Private requests (N3)
    /// An admin's private reply. Only the outcome goes into the question log.
    #[serde(rename = "tool.secret_answer")]
    SecretAnswer {
        question: QuestionId,
        value: crate::config::SecretValue,
        one_password: bool,
    },
    // MCP for everything
    /// Run one of FTLL's agent tools as this device: an outside agent (`ftll mcp`, `ftll call`)
    /// calling `tool` with `arguments`, a JSON object, exactly as an agent in a thread would. The
    /// request id is the call's idempotency key. Replies [`crate::Reply::ToolResult`]; what the
    /// call may do is the device's scopes, checked per action.
    #[serde(rename = "tool.call")]
    Call {
        tool: String,
        #[serde(default)]
        arguments: serde_json::Value,
    },
}

/// What happened, in the commander's log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event")]
pub enum Event {
    /// An agent asked the user `question`, which waits for an answer.
    #[serde(rename = "tool.asked")]
    Asked { question: Question },
    #[serde(rename = "tool.answered")]
    Answered { question: QuestionId, answer: String },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::machine::Uplink;

    #[test]
    fn a_tool_call_goes_up_under_its_name() {
        let call = Uplink::ToolCall(ToolCall {
            request: "tool:1".into(),
            caller: "t1".into(),
            run: Some("run1".into()),
            tool: "thread".into(),
            arguments: serde_json::json!({ "action": "list" }),
            upload: None,
            checkout: None,
        });
        let json = serde_json::to_string(&call).unwrap();
        assert!(
            json.starts_with(r#"{"uplink":"hub.tool_call","request":"tool:1","caller":"t1""#),
            "{json}"
        );
        assert_eq!(serde_json::from_str::<Uplink>(&json).unwrap(), call);
    }

    #[test]
    fn tool_commands_and_events_sit_flat_under_their_names() {
        let answer: crate::Command =
            serde_json::from_str(r#"{"command":"tool.answer","question":"q1","answer":"yes"}"#).unwrap();
        assert_eq!(
            answer,
            crate::Command::Tool(Command::Answer {
                question: "q1".into(),
                answer: "yes".into()
            })
        );
        let answered = crate::Event::Tool(Event::Answered {
            question: "q1".into(),
            answer: "yes".into(),
        });
        let json = serde_json::to_string(&answered).unwrap();
        assert_eq!(
            json,
            r#"{"event":"tool.answered","question":"q1","answer":"yes"}"#
        );
        assert_eq!(serde_json::from_str::<crate::Event>(&json).unwrap(), answered);
        assert!(answered.is_commander_event() && !answered.in_shell());
    }

    #[test]
    fn long_results_are_cut_on_a_character_boundary() {
        let long = "é".repeat(MAX_RESULT);
        let result = ToolResult::ok(long);
        assert!(result.text.len() <= MAX_RESULT);
        assert!(result.text.ends_with("(cut: the result was too long)"));
        assert!(!ToolResult::ok("short").error);
        assert!(ToolResult::error("no").error);
    }
}
