//! Automations: the commander's one scheduler (`docs/COMMANDER.md` §3.6), which merges B3's
//! timers and T3's scheduled tasks.
//!
//! An [`Automation`] belongs to a project. Its [`Trigger`] is a [`Schedule`] (once, an interval,
//! or a time of day on some weekdays in a time zone), a thread finishing, a pull request changing,
//! or a webhook; its [`Action`] wakes the project's swarm, starts a thread from a [`Template`], or
//! continues a thread. Agents set follow-up timers for themselves through the `project_hub` tool;
//! people make the rest in the Automations view.
//!
//! The time-zone arithmetic happens on the commander, which owns the clock: what reaches clients
//! is already in words ([`Automation::words`], [`Automation::next`]), and the editor asks for a
//! schedule's words and next fire times with `automation.preview`.
//!
//! It has its own [`Command`], [`Reply`] and [`Event`]; the top-level [`crate::Command`],
//! [`crate::Reply`] and [`crate::Event`] wrap them, and their wire names are dotted under
//! `automation.`. Clients follow every automation with [`crate::Request::SubscribeAutomations`].

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::captain::CaptainId;
use crate::ids::{MachineId, ProjectId, ThreadId, id};
use crate::swarm::{self, Collect, ItemSpec, Owner, Placement, Retry};

id!(
    /// One automation, on the commander.
    AutomationId
);

/// The longest name an automation takes.
pub const MAX_NAME: usize = 120;
/// The longest brief, hint or message an action carries.
pub const MAX_TEXT: usize = 8 * 1024;
/// The shortest interval: once a minute.
pub const MIN_INTERVAL_MS: u64 = 60_000;
/// The longest interval: a year.
pub const MAX_INTERVAL_MS: u64 = 366 * 24 * 60 * 60 * 1000;
/// The most automations one project holds.
pub const MAX_PER_PROJECT: usize = 200;
/// Where a webhook automation listens on the commander's port: `POST /hooks/<id>`.
pub const HOOK_PREFIX: &str = "/hooks/";
/// The largest webhook body the commander reads.
pub const MAX_HOOK_BODY: usize = 64 * 1024;
/// How many past fires an automation carries to clients.
pub const SHOWN_FIRES: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weekday {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}

impl Weekday {
    pub const ALL: [Weekday; 7] = [
        Weekday::Mon,
        Weekday::Tue,
        Weekday::Wed,
        Weekday::Thu,
        Weekday::Fri,
        Weekday::Sat,
        Weekday::Sun,
    ];

    /// Monday is 0.
    pub fn index(self) -> usize {
        self as usize
    }

    /// "Mon".
    pub fn short(self) -> &'static str {
        ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"][self.index()]
    }
}

/// When a scheduled automation fires. Times of day are a 24-hour `HH:MM` and dates `YYYY-MM-DD`,
/// both civil time in `timezone` (an IANA name, `Europe/London`), so a fixed time stays at 09:00
/// across a daylight-saving change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Schedule {
    /// Once, at `time` on `date`.
    Once {
        date: String,
        time: String,
        timezone: String,
    },
    /// Every `every_ms`, from when it was made.
    Interval { every_ms: u64 },
    /// At `time` on each of `weekdays` (every day when empty).
    FixedTime {
        time: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        weekdays: Vec<Weekday>,
        timezone: String,
    },
}

/// `HH:MM` (or `HH:MM:SS`) as hours, minutes and seconds.
pub fn parse_time(text: &str) -> Option<(u8, u8, u8)> {
    let mut parts = text.trim().split(':');
    let mut next = |max: u8| -> Option<u8> {
        let part = parts.next()?;
        (part.len() == 2 && part.bytes().all(|b| b.is_ascii_digit()))
            .then(|| part.parse::<u8>().ok())
            .flatten()
            .filter(|n| *n <= max)
    };
    let (hour, minute) = (next(23)?, next(59)?);
    let second = match parts.next() {
        None => 0,
        Some(part) if part.len() == 2 && part.bytes().all(|b| b.is_ascii_digit()) => {
            part.parse::<u8>().ok().filter(|n| *n <= 59)?
        }
        Some(_) => return None,
    };
    parts.next().is_none().then_some((hour, minute, second))
}

/// `YYYY-MM-DD` as year, month and day (the day not yet checked against its month).
pub fn parse_date(text: &str) -> Option<(i16, i8, i8)> {
    let mut parts = text.trim().split('-');
    let year = parts.next().filter(|p| p.len() == 4)?.parse::<i16>().ok()?;
    let month = parts.next().filter(|p| p.len() == 2)?.parse::<i8>().ok()?;
    let day = parts.next().filter(|p| p.len() == 2)?.parse::<i8>().ok()?;
    (parts.next().is_none() && (1..=12).contains(&month) && (1..=31).contains(&day))
        .then_some((year, month, day))
}

impl Schedule {
    /// What is wrong with it, before the commander checks the zone and the date exist.
    pub fn check(&self) -> Result<(), String> {
        match self {
            Schedule::Once { date, time, timezone } => {
                parse_date(date).ok_or_else(|| format!("{date:?} is not a date like 2026-12-24"))?;
                parse_time(time).ok_or_else(|| format!("{time:?} is not a time like 09:00"))?;
                zone_named(timezone)
            }
            Schedule::Interval { every_ms } => {
                if *every_ms < MIN_INTERVAL_MS {
                    Err("an interval is a minute at least".into())
                } else if *every_ms > MAX_INTERVAL_MS {
                    Err("an interval is a year at most".into())
                } else {
                    Ok(())
                }
            }
            Schedule::FixedTime { time, timezone, .. } => {
                parse_time(time).ok_or_else(|| format!("{time:?} is not a time like 09:00"))?;
                zone_named(timezone)
            }
        }
    }
}

fn zone_named(timezone: &str) -> Result<(), String> {
    if timezone.trim().is_empty() {
        Err("name a time zone, like Europe/London or UTC".into())
    } else {
        Ok(())
    }
}

/// How a thread's turn ended, for a [`Trigger::ThreadFinished`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ending {
    /// It finished or failed.
    #[default]
    Any,
    Completed,
    /// It failed or was stopped.
    Failed,
}

/// What makes an automation fire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Trigger {
    Schedule {
        schedule: Schedule,
    },
    /// A thread of the project ended a turn (`thread`: only that one). A thread this automation
    /// started never fires it again.
    ThreadFinished {
        #[serde(default)]
        ending: Ending,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread: Option<ThreadId>,
    },
    /// A thread's pull request changed state, checks or review.
    PrChanged {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        thread: Option<ThreadId>,
    },
    /// A `POST` to `/hooks/<id>` on the commander's port, from this machine or a nearby
    /// network, with the automation's secret as `Authorization: Bearer <secret>`.
    Webhook,
    /// A Board task of the project changed. `state` narrows it: a status a task moved to
    /// (`todo`, `in_progress`, `in_review`, `done`, `cancelled`), `unblocked` (its last open
    /// dependency settled) or `lease_expired`; any of them when left out.
    TaskChanged {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        state: Option<String>,
    },
    // Issues agents file (I1)
    /// An agent of the project filed a new issue (not another report of an open one).
    IssueFiled,
}

/// The thread an automation starts.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Template {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Its first message. What fired it (the thread that finished, the webhook's body) follows.
    pub brief: String,
    /// `provider/model`; the project's default when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Where it runs; placement picks an online machine with the project when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<MachineId>,
    // Batches (H10)
    /// The named swarm it joins, placed where that swarm's agents run; none: an ordinary thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub captain: Option<CaptainId>,
}

/// The batch an automation launches (H10): what `swarm.launch` takes, with its items fixed here or
/// read from what fired it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BatchAction {
    /// The template each item's brief is made from (`{key}`, `{input}`).
    #[serde(default)]
    pub brief: String,
    /// The batch's title; the automation's name when empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// The named swarm it belongs to; none: the project's own swarm.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub captain: Option<CaptainId>,
    /// A fixed list of items.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<ItemSpec>,
    /// Or the items in a webhook's JSON body: a JSON pointer (`/repos`, or `""` for the whole
    /// body) to an array of keys, or of `{key, input, brief}`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items_from: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
    #[serde(default = "four")]
    pub max_parallel: u32,
    #[serde(default)]
    pub retry: Retry,
    #[serde(default)]
    pub collect: Collect,
    /// Up to seven subsequent steps, one new agent per successful result at each step.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stages: Vec<String>,
}

fn four() -> u32 {
    4
}

impl Default for BatchAction {
    fn default() -> Self {
        BatchAction {
            brief: String::new(),
            title: String::new(),
            captain: None,
            items: Vec::new(),
            items_from: None,
            models: Vec::new(),
            max_parallel: four(),
            retry: Retry::default(),
            collect: Collect::default(),
            stages: Vec::new(),
        }
    }
}

/// The most bytes of a webhook body's items, as JSON, kept with a fire.
pub const MAX_PAYLOAD_ITEMS: usize = 64 * 1024;

impl BatchAction {
    /// The launch it makes under `batch` in `project`, `name` its title when it has none.
    pub fn launch(&self, batch: swarm::BatchId, project: ProjectId, name: &str) -> swarm::Launch {
        swarm::Launch {
            batch,
            project,
            owner: match &self.captain {
                Some(captain) => Owner::Named {
                    captain: captain.clone(),
                },
                None => Owner::Project,
            },
            title: if self.title.trim().is_empty() {
                name.trim().to_owned()
            } else {
                self.title.trim().to_owned()
            },
            brief: self.brief.clone(),
            items: self.items.clone(),
            models: self.models.clone(),
            placement: Placement::Any,
            max_parallel: self.max_parallel,
            retry: self.retry,
            collect: self.collect,
            stages: self.stages.clone(),
            worktree: false,
        }
    }

    /// This action with its items read from a webhook's `body`, at `items_from`, checked against
    /// `swarm.launch`'s bounds. Unchanged when its items are fixed.
    pub fn with_payload(&self, body: &str) -> Result<BatchAction, String> {
        let Some(pointer) = &self.items_from else {
            return Ok(self.clone());
        };
        let value: serde_json::Value =
            serde_json::from_str(body).map_err(|e| format!("the body is not JSON: {e}"))?;
        let Some(found) = value.pointer(pointer) else {
            return Err(format!("the body has nothing at {pointer:?}"));
        };
        let Some(list) = found.as_array() else {
            return Err(format!("{pointer:?} in the body is not a list"));
        };
        if list.len() > swarm::MAX_ITEMS {
            return Err(format!(
                "{} items; a batch runs at most {}",
                list.len(),
                swarm::MAX_ITEMS
            ));
        }
        let items = list
            .iter()
            .map(|item| match item {
                serde_json::Value::String(key) => Ok(ItemSpec {
                    project: None,
                    key: key.clone(),
                    input: None,
                    brief: None,
                }),
                serde_json::Value::Number(n) => Ok(ItemSpec {
                    project: None,
                    key: n.to_string(),
                    input: None,
                    brief: None,
                }),
                serde_json::Value::Object(_) => serde_json::from_value(item.clone())
                    .map_err(|e| format!("an item doesn't read as {{key, input, brief}}: {e}")),
                other => Err(format!("an item is a key or an object, not {other}")),
            })
            .collect::<Result<Vec<_>, _>>()?;
        if items.iter().any(|item| item.project.is_some()) {
            return Err("a webhook cannot select a batch repository".into());
        }
        Ok(BatchAction {
            items,
            items_from: None,
            ..self.clone()
        })
    }

    /// What is wrong with it, before any payload: one source of items, and `swarm.launch`'s
    /// bounds on the rest.
    pub fn check(&self, trigger: &Trigger) -> Result<(), String> {
        text_ok("brief", &self.brief, swarm::MAX_BRIEF)?;
        match (&self.items_from, self.items.is_empty()) {
            (Some(_), false) => return Err("give the items, or items_from, not both".into()),
            (None, true) => {
                return Err("give the batch its items, or items_from with a webhook trigger".into());
            }
            (Some(pointer), true) => {
                if !matches!(trigger, Trigger::Webhook) {
                    return Err(
                        "items_from reads a webhook's body: give the automation a webhook trigger".into(),
                    );
                }
                if !(pointer.is_empty() || pointer.starts_with('/')) {
                    return Err(format!("{pointer:?} is not a JSON pointer like /items"));
                }
            }
            (None, false) => {}
        }
        // The rest of swarm.launch's bounds, on a stand-in for items that come with a payload.
        let mut probe = self.clone();
        if probe.items.is_empty() {
            probe.items = vec![ItemSpec {
                project: None,
                key: "item".into(),
                input: None,
                brief: probe.brief.trim().is_empty().then(|| "brief".into()),
            }];
        }
        probe
            .launch("probe".into(), "project".into(), "Batch")
            .planned()
            .map(|_| ())
    }
}

/// What an automation does when it fires.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    /// Wake the project's swarm (or the named swarm `captain`), with `hint` in its wake.
    WakeSwarm {
        #[serde(default)]
        hint: String,
        // Batches (H10)
        #[serde(default, skip_serializing_if = "Option::is_none")]
        captain: Option<CaptainId>,
    },
    StartThread {
        template: Template,
    },
    /// Send `message` to `thread`.
    ContinueThread {
        thread: ThreadId,
        message: String,
    },
    /// Launch a batch (H10), its items fixed or read from a webhook's body.
    LaunchSwarm(Box<BatchAction>),
}

/// What a person or an agent asks for: everything but the project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    pub name: String,
    pub trigger: Trigger,
    pub action: Action,
}

fn text_ok(what: &str, text: &str, max: usize) -> Result<(), String> {
    if text.len() > max {
        Err(format!("the {what} is longer than {max} bytes"))
    } else {
        Ok(())
    }
}

impl Draft {
    /// What is wrong with it, as one sentence for a person or an agent. Kinds that wait for
    /// another unit are refused by the commander, as unsupported.
    pub fn check(&self) -> Result<(), String> {
        let name = self.name.trim();
        if name.is_empty() {
            return Err("give the automation a name".into());
        }
        if name.chars().count() > MAX_NAME {
            return Err(format!("a name is {MAX_NAME} characters at most"));
        }
        if let Trigger::Schedule { schedule } = &self.trigger {
            schedule.check()?;
        }
        match &self.action {
            Action::WakeSwarm { hint, .. } => text_ok("hint", hint, MAX_TEXT),
            Action::StartThread { template } => {
                if template.brief.trim().is_empty() {
                    return Err("write the brief the new thread starts from".into());
                }
                text_ok("brief", &template.brief, MAX_TEXT)?;
                text_ok("title", template.title.as_deref().unwrap_or_default(), 1024)
            }
            Action::ContinueThread { message, .. } => {
                if message.trim().is_empty() {
                    return Err("write the message to send".into());
                }
                text_ok("message", message, MAX_TEXT)
            }
            Action::LaunchSwarm(batch) => batch.check(&self.trigger),
        }
    }
}

/// How a fire went.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FireState {
    /// Claimed, and being carried out.
    Pending,
    Done,
    Failed,
}

/// One time an automation fired.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fire {
    /// Its idempotency key: every command it sends goes under an id made from it.
    pub key: String,
    pub at: Millis,
    /// Why, in words: "on schedule", "missed while the commander was down", "Fix the login
    /// finished".
    pub reason: String,
    pub state: FireState,
    /// The thread it started or continued.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    /// What came of it, when it failed or there is something to say.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub message: String,
}

/// One automation as clients see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Automation {
    pub id: AutomationId,
    pub project: ProjectId,
    pub name: String,
    pub trigger: Trigger,
    pub action: Action,
    /// Paused: it keeps its place and fires nothing until resumed.
    pub paused: bool,
    /// An agent's follow-up timer: the thread that set it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<ThreadId>,
    /// The event that cancels it (`thread_finished:<thread>`), for an agent's follow-up.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cancel_on: Option<String>,
    /// The trigger in words: "Every weekday at 09:00, Europe/London".
    pub words: String,
    /// When a schedule fires next, if it will.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_at: Option<Millis>,
    /// That time in its zone: "Thu 11 Dec, 09:00 GMT".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// The latest fires, newest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fires: Vec<Fire>,
    pub created_at: Millis,
}

impl Automation {
    /// The latest fire.
    pub fn last(&self) -> Option<&Fire> {
        self.fires.first()
    }
}

/// Every automation, as `subscribe_automations` sends them whole.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Automations {
    pub automations: Vec<Automation>,
    /// The commander's own time zone, which a new schedule starts in.
    #[serde(default)]
    pub timezone: String,
    /// Where webhooks reach the commander from other machines: `http://192.168.1.4:7420`. The
    /// path is [`HOOK_PREFIX`] and the automation's id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hook_base: Option<String>,
}

impl Automations {
    pub fn get(&self, id: &AutomationId) -> Option<&Automation> {
        self.automations.iter().find(|a| &a.id == id)
    }
}

/// A schedule as the editor shows it before it is saved.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Preview {
    pub words: String,
    /// The next fire times in the schedule's zone, at most three.
    pub next: Vec<String>,
}

/// Automation commands a client sends its commander.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// Answers [`Reply::Created`], with the webhook's secret for a webhook automation (shown this
    /// once).
    #[serde(rename = "automation.create")]
    Create { project: ProjectId, draft: Draft },
    /// Replaces its name, trigger and action. A new schedule starts from now.
    #[serde(rename = "automation.update")]
    Update { automation: AutomationId, draft: Draft },
    #[serde(rename = "automation.pause")]
    Pause { automation: AutomationId },
    /// Resumes in place: a schedule goes on from its next time after now, never firing for the
    /// time it was paused.
    #[serde(rename = "automation.resume")]
    Resume { automation: AutomationId },
    #[serde(rename = "automation.delete")]
    Delete { automation: AutomationId },
    /// Fire it now, once, whatever its trigger.
    #[serde(rename = "automation.run")]
    Run { automation: AutomationId },
    /// A new webhook secret, answered as [`Reply::Created`]; the old one stops working.
    #[serde(rename = "automation.rotate_secret")]
    RotateSecret { automation: AutomationId },
    /// A schedule in words, with its next fire times ([`Reply::Preview`]).
    #[serde(rename = "automation.preview")]
    Preview { schedule: Schedule },
}

/// The answers to [`Command`]s that say more than accepted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    #[serde(rename = "automation.created")]
    Created {
        automation: AutomationId,
        /// A webhook's secret, given this once.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        secret: Option<String>,
    },
    #[serde(rename = "automation.preview")]
    Preview { preview: Preview },
}

/// What happened, in the commander's log, for the record. The live state is the commander's
/// tables, served whole on `subscribe_automations`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event")]
pub enum Event {
    #[serde(rename = "automation.created")]
    Created {
        automation: AutomationId,
        project: ProjectId,
        name: String,
    },
    #[serde(rename = "automation.updated")]
    Updated { automation: AutomationId },
    #[serde(rename = "automation.paused")]
    Paused {
        automation: AutomationId,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        reason: String,
    },
    #[serde(rename = "automation.resumed")]
    Resumed { automation: AutomationId },
    #[serde(rename = "automation.deleted")]
    Deleted {
        automation: AutomationId,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        reason: String,
    },
    /// It fired: a durable job under `key`, carried out once however often it is retried.
    #[serde(rename = "automation.fired")]
    Fired {
        automation: AutomationId,
        key: String,
        reason: String,
    },
    #[serde(rename = "automation.settled")]
    Settled { key: String, state: FireState },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn automation_commands_ride_the_top_level_command_and_drafts_are_checked() {
        let command = crate::Command::Automation(Command::Create {
            project: "p1".into(),
            draft: Draft {
                name: "Standup".into(),
                trigger: Trigger::Schedule {
                    schedule: Schedule::FixedTime {
                        time: "09:00".into(),
                        weekdays: vec![Weekday::Mon, Weekday::Fri],
                        timezone: "Europe/London".into(),
                    },
                },
                action: Action::WakeSwarm {
                    captain: None,
                    hint: "Plan the day".into(),
                },
            },
        });
        let wire = serde_json::to_value(&command).unwrap();
        assert_eq!(wire["command"], "automation.create");
        assert_eq!(wire["draft"]["trigger"]["schedule"]["kind"], "fixed_time");
        assert_eq!(serde_json::from_value::<crate::Command>(wire).unwrap(), command);
        let reply = crate::Reply::Automation(Reply::Created {
            automation: "a1".into(),
            secret: None,
        });
        let wire = serde_json::to_string(&reply).unwrap();
        assert_eq!(serde_json::from_str::<crate::Reply>(&wire).unwrap(), reply);

        assert_eq!(parse_time("09:30"), Some((9, 30, 0)));
        assert_eq!(parse_time("23:59:59"), Some((23, 59, 59)));
        for bad in ["9:30", "24:00", "09:60", "09:30:00:00", "ab:cd"] {
            assert_eq!(parse_time(bad), None, "{bad}");
        }
        assert_eq!(parse_date("2026-03-29"), Some((2026, 3, 29)));
        assert_eq!(parse_date("2026-13-01"), None);
        let every = |every_ms| Draft {
            name: "x".into(),
            trigger: Trigger::Schedule {
                schedule: Schedule::Interval { every_ms },
            },
            action: Action::WakeSwarm {
                hint: String::new(),
                captain: None,
            },
        };
        assert!(every(MIN_INTERVAL_MS).check().is_ok());
        assert!(every(1_000).check().unwrap_err().contains("minute"));
    }

    // Batches (H10)
    #[test]
    fn a_batch_action_takes_fixed_items_or_a_webhooks_and_keeps_launchs_bounds() {
        // An action written before batches still reads, and is refused for having no items.
        let old: Action = serde_json::from_str(r#"{"kind":"launch_swarm","brief":"Say {key}"}"#).unwrap();
        let Action::LaunchSwarm(old) = old else {
            panic!("a batch");
        };
        assert!(old.check(&Trigger::Webhook).unwrap_err().contains("items"));
        let from_hook = BatchAction {
            brief: "Review {key}: {input}".into(),
            items_from: Some("/repos".into()),
            ..BatchAction::default()
        };
        assert!(from_hook.check(&Trigger::Webhook).is_ok());
        let on_schedule = Trigger::Schedule {
            schedule: Schedule::Interval {
                every_ms: MIN_INTERVAL_MS,
            },
        };
        assert!(from_hook.check(&on_schedule).unwrap_err().contains("webhook"));
        let body = r#"{"repos": ["api", {"key": "web", "input": "main only"}, 7]}"#;
        let resolved = from_hook.with_payload(body).unwrap();
        assert_eq!(resolved.items_from, None);
        let planned = resolved
            .launch("b".into(), "p".into(), "Nightly")
            .planned()
            .unwrap();
        assert_eq!(planned.len(), 3);
        assert_eq!(planned[1].brief, "Review web: main only");
        assert!(
            from_hook
                .with_payload(r#"{"repos": 3}"#)
                .unwrap_err()
                .contains("not a list")
        );
        assert!(from_hook.with_payload("nope").unwrap_err().contains("JSON"));
        assert!(
            from_hook
                .with_payload(r#"{"repos": [{"key":"web","project":"private"}]}"#)
                .unwrap_err()
                .contains("cannot select")
        );
        let too_wide = BatchAction {
            items: vec![ItemSpec {
                project: None,
                key: "a".into(),
                input: None,
                brief: None,
            }],
            brief: "x".into(),
            max_parallel: 99,
            ..BatchAction::default()
        };
        assert!(
            too_wide
                .check(&Trigger::Webhook)
                .unwrap_err()
                .contains("max_parallel")
        );
    }
}
