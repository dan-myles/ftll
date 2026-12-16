//! `ask_user` (the model sees `ftll_ask_user`): one question for the user, answered in FTLL.

use ftll_protocol::tool::{MAX_OPTIONS, MAX_QUESTION, QuestionId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ToolResult;
use crate::registry::ToolSpec;

pub const NAME: &str = "ask_user";

/// How long one call waits for the answer before it returns and the agent calls again with
/// `wait_for`. Below the execution timeout FTLL gives OpenCode for its tools.
pub const WAIT_SECS: u64 = 600;

pub const SPEC: ToolSpec = ToolSpec {
    name: NAME,
    description: "Ask the user one question and wait for the answer, which comes back as this tool's \
result. Use it when you can't go on without the user's decision. Include `decision_card` with every new question. Give `options` when there are a few \
likely answers; the user can always write their own. If the user hasn't answered within ten minutes, the \
result says so with the question's id: call again with `wait_for` set to it to keep waiting.",
    schema,
};

/// A thread can ask for a named secret. No argument takes its value or vault reference.
pub const PRIVATE: ToolSpec = ToolSpec {
    name: "request_secret",
    description: "Ask the user to add a new named secret to FTLL's encrypted configuration vault. \
Give its name and why the project needs it. Only the outcome comes back. Never ask for a value in chat. \
Use wait_for with an earlier request ID to keep waiting.",
    schema: || {
        json!({
            "type": "object", "additionalProperties": false,
            "properties": {
                "name": {"type": "string", "description": "New FTLL secret name, such as REGISTRY_TOKEN."},
                "reason": {"type": "string", "description": "What will use it and why."},
                "wait_for": {"type": "string"}
            }
        })
    },
};

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "question": {
                "type": "string",
                "description": "The question, complete enough to answer without other context."
            },
            "decision_card": super::decision::schema(),
            "options": {
                "type": "array",
                "items": { "type": "string" },
                "maxItems": MAX_OPTIONS,
                "description": "Answers to pick from."
            },
            "wait_for": {
                "type": "string",
                "description": "A question's id from an earlier call, to keep waiting for its answer."
            }
        }
    })
}

pub const USAGE: &str = "Call it with `question` (and optionally `options`), or with `wait_for` set to \
an earlier question's id.";

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Args {
    #[serde(default)]
    pub question: Option<String>,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default)]
    pub wait_for: Option<QuestionId>,
}

/// What a call asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    New { question: String, options: Vec<String> },
    Wait(QuestionId),
}

impl Args {
    /// The call, checked against the limits.
    pub fn ask(self) -> Result<Ask, ToolResult> {
        match (self.question, self.wait_for) {
            (Some(_), Some(_)) => Err(ToolResult::error(format!(
                "Give `question` or `wait_for`, not both. {USAGE}"
            ))),
            (None, None) => Err(ToolResult::error(format!("Nothing to ask. {USAGE}"))),
            (None, Some(id)) => Ok(Ask::Wait(id)),
            (Some(question), None) => {
                let question = question.trim().to_owned();
                if question.is_empty() || question.len() > MAX_QUESTION {
                    return Err(ToolResult::error(format!(
                        "The question must be 1 to {MAX_QUESTION} bytes."
                    )));
                }
                let options: Vec<String> = self
                    .options
                    .into_iter()
                    .map(|option| option.trim().to_owned())
                    .filter(|option| !option.is_empty())
                    .collect();
                if options.len() > MAX_OPTIONS || options.iter().any(|o| o.len() > MAX_QUESTION) {
                    return Err(ToolResult::error(format!(
                        "Give at most {MAX_OPTIONS} options of at most {MAX_QUESTION} bytes each."
                    )));
                }
                Ok(Ask::New { question, options })
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::parse;

    #[test]
    fn a_question_or_a_wait_but_not_both() {
        let args: Args = parse(
            &json!({ "question": " Ship it? ", "options": ["yes", " ", "no"] }),
            USAGE,
        )
        .unwrap();
        assert_eq!(
            args.ask().unwrap(),
            Ask::New {
                question: "Ship it?".into(),
                options: vec!["yes".into(), "no".into()]
            }
        );
        let args: Args = parse(&json!({ "wait_for": "q1" }), USAGE).unwrap();
        assert_eq!(args.ask().unwrap(), Ask::Wait("q1".into()));
        let both: Args = parse(&json!({ "question": "a", "wait_for": "q1" }), USAGE).unwrap();
        assert!(both.ask().is_err());
        assert!(Args::default().ask().is_err());
        let many: Args = parse(&json!({ "question": "a", "options": vec!["x"; 9] }), USAGE).unwrap();
        assert!(many.ask().is_err());
    }
}
