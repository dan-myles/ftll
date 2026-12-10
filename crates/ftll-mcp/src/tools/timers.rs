//! Follow-up timers, `project_hub`'s `schedule_timer`, `list_timers` and `cancel_timer`: an agent
//! sets one for itself and FTLL's commander fires it, waking the agent with its note. They are the
//! only timers agents use: never cron, `sleep` or the OS.

use ftll_protocol::automation::{MAX_TEXT, Weekday};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// What the tool's description says about timers.
pub const DESCRIBE: &str = "`schedule_timer` sets a follow-up for yourself: when it fires, FTLL \
sends you its `note` as a new message (or, for a swarm's orchestrator, wakes you with it). Give exactly one \
of `in_minutes`, `at` (`YYYY-MM-DD HH:MM`), `every_minutes`, or `daily_at` (`HH:MM`, with optional \
`weekdays`); `at` and `daily_at` are in `timezone`, the commander's own when left out. `cancel_on` drops the \
timer when an event happens first: `thread_finished:<thread>`, `thread_completed:<thread>`, \
`thread_failed:<thread>` or `pr_changed:<thread>`. `list_timers` lists yours; `cancel_timer` drops one. Use \
these, never cron, `sleep` or the OS, to come back to something later.";

/// The timer actions' names, for the tool's `action` enum.
pub const ACTIONS: [&str; 3] = ["schedule_timer", "list_timers", "cancel_timer"];

/// The timer actions' properties, for the tool's schema.
pub fn properties() -> Map<String, Value> {
    let days: Vec<&str> = Weekday::ALL.iter().map(|d| short(*d)).collect();
    let json = json!({
        "note": {
            "type": "string",
            "maxLength": MAX_TEXT,
            "description": "schedule_timer: what to do when it fires, as you will read it then."
        },
        "name": { "type": "string", "description": "schedule_timer: a short name the user sees." },
        "in_minutes": { "type": "integer", "minimum": 1, "maximum": 525600 },
        "at": { "type": "string", "description": "`YYYY-MM-DD HH:MM`, once." },
        "every_minutes": { "type": "integer", "minimum": 1, "maximum": 527040 },
        "daily_at": { "type": "string", "description": "`HH:MM`, every day or on `weekdays`." },
        "weekdays": { "type": "array", "items": { "type": "string", "enum": days } },
        "timezone": { "type": "string", "description": "An IANA zone, like Europe/London." },
        "cancel_on": { "type": "string" },
        "timer": { "type": "string", "description": "cancel_timer: the timer's id." }
    });
    match json {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

fn short(day: Weekday) -> &'static str {
    ["mon", "tue", "wed", "thu", "fri", "sat", "sun"][day.index()]
}

pub const USAGE: &str = "Call `schedule_timer` with a `note` and one of `in_minutes`, `at`, \
`every_minutes` or `daily_at`; `list_timers` with nothing else; `cancel_timer` with `timer`.";

/// One timer action's arguments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum TimerArgs {
    ScheduleTimer(Schedule),
    ListTimers,
    CancelTimer { timer: String },
}

/// `schedule_timer`'s arguments.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Schedule {
    pub note: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub in_minutes: Option<u32>,
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub every_minutes: Option<u32>,
    #[serde(default)]
    pub daily_at: Option<String>,
    #[serde(default)]
    pub weekdays: Vec<Weekday>,
    #[serde(default)]
    pub timezone: Option<String>,
    #[serde(default)]
    pub cancel_on: Option<String>,
}

/// A timer as `schedule_timer` and `list_timers` answer it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timer {
    pub timer: String,
    pub name: String,
    /// When, in words: "Every weekday at 09:00, Europe/London".
    pub when: String,
    /// When it fires next, in its zone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancel_on: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paused: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::parse;

    #[test]
    fn timers_take_one_when_and_a_note() {
        let args: TimerArgs = parse(
            &json!({ "action": "schedule_timer", "note": "check CI", "daily_at": "09:00", "weekdays": ["mon", "fri"] }),
            USAGE,
        )
        .unwrap();
        let TimerArgs::ScheduleTimer(schedule) = args else {
            panic!()
        };
        assert_eq!(schedule.weekdays, [Weekday::Mon, Weekday::Fri]);
        assert_eq!(
            parse::<TimerArgs>(&json!({ "action": "cancel_timer", "timer": "a-1" }), USAGE).unwrap(),
            TimerArgs::CancelTimer { timer: "a-1".into() }
        );
        assert!(properties().contains_key("cancel_on"));
    }
}
