//! `project_hub` (the model sees `ftll_project_hub`): a project's own tools, one tool with an
//! `action` each. The Outbox's `notify_user` (H4) and the follow-up timers (`schedule_timer`,
//! `list_timers`, `cancel_timer`, [`super::timers`], H6); other units add their actions here.
//! [`Args::parse`] picks the action's arguments by its name.

use ftll_protocol::hub::outbox::{Ask, Level, MAX_BODY, MAX_OPTIONS, MAX_TITLE, MIN_OPTIONS};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{federation, parse, timers};
use crate::ToolResult;
use crate::registry::ToolSpec;

pub const NAME: &str = "project_hub";

pub const SPEC: ToolSpec = ToolSpec {
    name: NAME,
    description: "Your project's own tools, by `action`.\n\n\
Construct and project leads can call `notify_user` to report news or ask for a decision. It runs without waiting: it returns at once, and the \
user's answer comes back later as an `outbox_answered` event in your inbox. Pick the level by what the user \
must do: `silent` (only kept, for their catch-up brief), `digest` (gathered into one update every so often), \
`attention` (waits for them in their Inbox; the default) or `urgent` (first in their Inbox, and it notifies \
at night too: use it only when work is stopped and costly). To ask, give 2 to 6 `options` and the place of \
the one you recommend in `recommended`, with `decision_card` explaining the options; the user can always write their own answer instead. Give a `dedupe` \
key to keep repeats of the same news to one notice.\n\n\
`schedule_timer` sets a follow-up for yourself: when it fires, FTLL sends you its `note` as a new message \
(or, for a swarm's orchestrator, wakes you with it). Give exactly one of `in_minutes`, `at` \
(`YYYY-MM-DD HH:MM`), `every_minutes`, or `daily_at` (`HH:MM`, with optional `weekdays`); `at` and \
`daily_at` are in `timezone`, the commander's own when left out. `cancel_on` drops the timer when an event \
happens first: `thread_finished:<thread>`, `thread_completed:<thread>`, `thread_failed:<thread>` or \
`pr_changed:<thread>`. `list_timers` lists yours; `cancel_timer` drops one. Use these, never cron, `sleep` \
or the OS, to come back to something later.\n\n\
`trigger_dream` starts a dream now: a read-only worker that folds the journal and recent activity into the \
project's memory and proposes tasks and habits for the user. One runs at a time.\n\n\
`list_hubs` lists every project with a swarm on. `message_project` (orchestrators only) writes to another \
project's orchestrator: it arrives in its inbox as a `project_message` event, and it may answer once with \
`reply_to`; a reply to that answer is refused, as is a project that turned messages off. Give a `dedupe` key \
so a retry delivers once. `bootstrap_project` sets up a project's swarm in one call (goal, rules, notes, \
artifacts, Board tasks, models) when it has never been configured; with a `dedupe` key a retry returns the \
same result and creates nothing twice. `groom_board` suggests what to tidy on the Board: stale tasks, labels \
that are the same label spelled twice, and urgent tasks nobody has touched.",
    schema,
};

/// The Outbox's action.
pub const NOTIFY: &str = "notify_user";
// Dreaming (H8)
/// Start a dream now.
pub const TRIGGER_DREAM: &str = "trigger_dream";

fn schema() -> Value {
    let mut properties = timers::properties();
    let mut actions = vec![NOTIFY];
    actions.extend(timers::ACTIONS);
    // Dreaming (H8)
    actions.push(TRIGGER_DREAM);
    // Hub finish (H11)
    actions.extend(federation::ACTIONS);
    properties.extend(federation::properties());
    properties.insert("action".into(), json!({ "type": "string", "enum": actions }));
    let notify = json!({
        "level": {
            "type": "string",
            "enum": Level::ALL.iter().map(|l| l.name()).collect::<Vec<_>>(),
            "description": "notify_user: how loudly to ask for the user. `attention` when left out."
        },
        "title": {
            "type": "string",
            "maxLength": MAX_TITLE,
            "description": "notify_user: one line the user reads first: the news, or the decision to make."
        },
        "body": {
            "type": "string",
            "maxLength": MAX_BODY,
            "description": "notify_user: what the user needs to know to decide."
        },
        "decision_card": super::decision::schema(),
        "options": {
            "type": "array",
            "items": { "type": "string" },
            "minItems": MIN_OPTIONS,
            "maxItems": MAX_OPTIONS,
            "description": "notify_user: answers to pick from, when you ask."
        },
        "recommended": {
            "type": "integer",
            "description": "notify_user: the place in `options` (from 0) of the answer you recommend."
        },
        "dedupe": {
            "type": "string",
            "description": "notify_user: notices with the same key a short while apart are one."
        }
    });
    if let Value::Object(notify) = notify {
        properties.extend(notify);
    }
    json!({
        "type": "object",
        "properties": properties,
        "required": ["action"]
    })
}

pub const USAGE: &str = "Call it with `action: \"notify_user\"`, a `title`, and optionally `level`, \
`body`, `options` with `recommended` and `decision_card`, and `dedupe`.";

/// `notify_user`'s arguments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum NotifyArgs {
    NotifyUser {
        #[serde(default)]
        level: Option<Level>,
        title: String,
        #[serde(default)]
        body: String,
        #[serde(default)]
        options: Vec<String>,
        #[serde(default)]
        recommended: Option<u32>,
        #[serde(default)]
        decision_card: Option<Box<ftll_protocol::queue::Decision>>,
        #[serde(default)]
        dedupe: Option<String>,
    },
}

impl NotifyArgs {
    /// The notice to send, checked.
    pub fn ask(self) -> Result<Ask, ToolResult> {
        let NotifyArgs::NotifyUser {
            level,
            title,
            body,
            options,
            recommended,
            decision_card,
            dedupe,
        } = self;
        Ask {
            level,
            title,
            body,
            options,
            recommended,
            decision_card,
            dedupe,
        }
        .check()
        .map_err(|error| ToolResult::error(format!("{error} {USAGE}")))
    }
}

/// One `project_hub` call, by its action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Args {
    Notify(NotifyArgs),
    Timer(timers::TimerArgs),
    // Dreaming (H8)
    TriggerDream,
    // Hub finish (H11)
    Federation(federation::FederationArgs),
}

impl Args {
    /// `arguments` as the action they name, or an error result for the agent saying how to call.
    pub fn parse(arguments: &Value) -> Result<Args, ToolResult> {
        match arguments.get("action").and_then(Value::as_str) {
            Some(NOTIFY) => parse(arguments, USAGE).map(Args::Notify),
            Some(action) if timers::ACTIONS.contains(&action) => {
                parse(arguments, timers::USAGE).map(Args::Timer)
            }
            Some(TRIGGER_DREAM) => Ok(Args::TriggerDream),
            // Hub finish (H11)
            Some(action) if federation::ACTIONS.contains(&action) => {
                parse(arguments, federation::USAGE).map(Args::Federation)
            }
            _ => Err(ToolResult::error(format!(
                "`action` is one of {NOTIFY}, {}, {TRIGGER_DREAM}, {}. {USAGE} {} {}",
                timers::ACTIONS.join(", "),
                federation::ACTIONS.join(", "),
                timers::USAGE,
                federation::USAGE
            ))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_tool_routes_notify_user_and_the_timers_by_action() {
        let notify = Args::parse(&json!({
            "action": "notify_user", "level": "urgent", "title": "Merge?",
            "options": ["Merge", "Hold"], "recommended": 1
        }))
        .unwrap();
        let Args::Notify(notify) = notify else {
            panic!("notify_user")
        };
        let ask = notify.ask().unwrap();
        assert_eq!((ask.level(), ask.recommended), (Level::Urgent, Some(1)));
        let Args::Notify(bad) =
            Args::parse(&json!({ "action": "notify_user", "title": "x", "options": ["a", "b"] })).unwrap()
        else {
            panic!("notify_user")
        };
        assert!(bad.ask().unwrap_err().text.contains("recommended"));
        assert_eq!(
            Args::parse(&json!({ "action": "list_timers" })).unwrap(),
            Args::Timer(timers::TimerArgs::ListTimers)
        );
        assert!(
            Args::parse(&json!({ "action": "nope" }))
                .unwrap_err()
                .text
                .contains("schedule_timer")
        );
        let listed = (SPEC.schema)();
        let actions = &listed["properties"]["action"]["enum"];
        assert_eq!(actions.as_array().map(Vec::len), Some(9), "{actions}");
        assert_eq!(
            Args::parse(&json!({ "action": "list_hubs" })).unwrap(),
            Args::Federation(federation::FederationArgs::ListHubs)
        );
        assert_eq!(
            Args::parse(&json!({ "action": "trigger_dream" })).unwrap(),
            Args::TriggerDream
        );
        assert!(listed["properties"]["note"].is_object() && listed["properties"]["title"].is_object());
    }
}
