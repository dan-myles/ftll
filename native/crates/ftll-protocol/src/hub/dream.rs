//! Dreaming (unit H8, `docs/COMMANDER.md` §3.3): how a swarm consolidates its memory while the
//! user is away. A **dream** is one run of a read-only worker thread: it reads the journal and
//! the swarm's recent activity (`dream_inputs`), folds what it learned into `facts/`, `topics/`
//! and `MEMORY.md` through revision-checked `project_memory` writes, and ends with `dream_finish`:
//! a summary, and tasks and habits it proposes for a person to accept.
//!
//! - **Triggers**: a person ("Dream now"), idle (the swarm quiet for `idle_minutes` with at least
//!   `min_events` new inputs), and nightly at `nightly_at`; the commander's one scheduler checks
//!   them.
//! - **Coverage**: what a dream read, so the next starts where it stopped.
//! - **The cap**: a dream still running `cap_minutes` after it started ends `partial`, its edits
//!   kept. So does one whose worker stops without finishing, or asks the user anything.
//! - **Revert**: a run's every file goes back to the revision before the run's first write, as
//!   the user's revision, unless a newer edit came after the run's.
//!
//! Clients see each swarm's dreams on its [`crate::hub::Hub`] ([`Dreams`]) and act with
//! `dream.*` commands ([`Command`]).

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::ids::{MachineId, ProjectId, ThreadId};

/// Defaults: a dream after an hour quiet with 5 new inputs, every night at 03:00, at most 20
/// minutes long.
pub const IDLE_MINUTES: u32 = 60;
pub const MIN_EVENTS: u32 = 5;
pub const NIGHTLY_AT: &str = "03:00";
pub const CAP_MINUTES: u32 = 20;
/// The longest cap a person may set.
pub const MAX_CAP_MINUTES: u32 = 240;
/// The most characters of a dream's summary.
pub const MAX_SUMMARY: usize = 2_000;
/// The most tasks and habits one dream may propose.
pub const MAX_TASKS: usize = 5;
pub const MAX_HABITS: usize = 5;
/// The most bytes of a proposed task's title and body.
pub const MAX_TASK_TITLE: usize = 200;
pub const MAX_TASK_BODY: usize = 4_000;
/// One page of `dream_inputs`: journal revisions and activity, and the most characters of each
/// journal entry's text it carries.
pub const PAGE_JOURNAL: usize = 20;
pub const PAGE_ACTIVITY: usize = 50;
pub const MAX_ENTRY: usize = 4_000;
/// Runs a hub's snapshot carries, newest first; `dream.list` returns at most [`LISTED`].
pub const SHOWN: usize = 10;
pub const LISTED: usize = 100;
/// The line every dream worker's context block carries, so a backend reading a session's entry
/// back can tell it runs read-only.
pub const DREAM_LINE: &str =
    "Role: dream worker (read-only: no edits, no shell; memory through project_memory).";

/// When a swarm dreams by itself, and for how long at most.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    /// Dream after the swarm has been quiet `idle_minutes` with `min_events` new inputs.
    pub idle: bool,
    pub idle_minutes: u32,
    pub min_events: u32,
    /// Dream every night at `nightly_at` (`HH:MM`, in `timezone`, the commander's own when left
    /// out), when anything new came in.
    pub nightly: bool,
    pub nightly_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
    /// A dream still running this long after it started ends `partial`.
    pub cap_minutes: u32,
    /// The worker's model, `provider/model`; the swarm's own when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            idle: true,
            idle_minutes: IDLE_MINUTES,
            min_events: MIN_EVENTS,
            nightly: true,
            nightly_at: NIGHTLY_AT.into(),
            timezone: None,
            cap_minutes: CAP_MINUTES,
            model: None,
        }
    }
}

impl Config {
    /// Why this config can't be kept, if it can't.
    pub fn check(&self) -> Result<(), String> {
        if !(1..=7 * 24 * 60).contains(&self.idle_minutes) {
            return Err("idle_minutes is 1 to 10080 (a week)".into());
        }
        if !(1..=10_000).contains(&self.min_events) {
            return Err("min_events is 1 to 10000".into());
        }
        if crate::automation::parse_time(&self.nightly_at).is_none() {
            return Err(format!(
                "nightly_at `{}` isn't a time like 03:00",
                self.nightly_at
            ));
        }
        if self
            .timezone
            .as_ref()
            .is_some_and(|z| z.is_empty() || z.len() > 64)
        {
            return Err("timezone is a tz database name like Europe/London".into());
        }
        if !(1..=MAX_CAP_MINUTES).contains(&self.cap_minutes) {
            return Err(format!("cap_minutes is 1 to {MAX_CAP_MINUTES}"));
        }
        if self.model.as_ref().is_some_and(|m| m.is_empty() || m.len() > 200) {
            return Err("model is `provider/model`".into());
        }
        Ok(())
    }
}

/// What started a dream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    /// A person, or an agent for them (`dream.start`, `trigger_dream`).
    Manual,
    Idle,
    Nightly,
}

impl Trigger {
    pub fn name(self) -> &'static str {
        match self {
            Trigger::Manual => "manual",
            Trigger::Idle => "idle",
            Trigger::Nightly => "nightly",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Trigger::Manual, Trigger::Idle, Trigger::Nightly]
            .into_iter()
            .find(|t| t.name() == text)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    /// Its worker thread is being made and briefed.
    Starting,
    Running,
    /// It called `dream_finish`.
    Finished,
    /// It hit its cap, or stopped without finishing: what it wrote is kept.
    Partial,
    /// It never ran, or its worker failed before writing anything.
    Failed,
    /// A person reverted it: every file it touched is back as it was.
    Reverted,
}

impl RunState {
    pub fn name(self) -> &'static str {
        match self {
            RunState::Starting => "starting",
            RunState::Running => "running",
            RunState::Finished => "finished",
            RunState::Partial => "partial",
            RunState::Failed => "failed",
            RunState::Reverted => "reverted",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [
            RunState::Starting,
            RunState::Running,
            RunState::Finished,
            RunState::Partial,
            RunState::Failed,
            RunState::Reverted,
        ]
        .into_iter()
        .find(|s| s.name() == text)
    }

    /// Still going: at most one run per swarm is.
    pub fn live(self) -> bool {
        matches!(self, RunState::Starting | RunState::Running)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    /// The worker is reading it now.
    Reading,
    /// Its revisions landed.
    Done,
}

/// One thing a dream reached, in the order it reached them: its inputs, then each memory file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    /// A memory file's path, or `inputs` for what it read from the journal and activity.
    pub path: String,
    pub state: StepState,
    /// The file's revision before the run's first write (0 for a file it made), and after its
    /// last. Both 0 for a file only read.
    #[serde(default)]
    pub before: u64,
    #[serde(default)]
    pub after: u64,
    /// The run's writes to it.
    #[serde(default)]
    pub writes: u32,
}

/// The path of the step for a dream's inputs.
pub const INPUTS: &str = "inputs";

/// A task a dream proposed, on the Board as `#seq`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposedTask {
    pub seq: u64,
    pub title: String,
}

/// A habit a dream proposed, on probation as habit `id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposedHabit {
    pub id: u32,
    pub text: String,
}

/// One dream.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub id: u64,
    pub project: ProjectId,
    pub trigger: Trigger,
    pub state: RunState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<MachineId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    pub started: Millis,
    /// When the cap ends it.
    pub cap_at: Millis,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended: Option<Millis>,
    /// What it did, in the worker's words (`dream_finish`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// Why it ended the way it did, when that isn't `dream_finish`: the cap, a failure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// Journal entries and activity it read.
    #[serde(default)]
    pub inputs: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<Step>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<ProposedTask>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub habits: Vec<ProposedHabit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reverted: Option<Millis>,
}

impl Run {
    /// The files it revised (steps with a write).
    pub fn revised(&self) -> impl Iterator<Item = &Step> {
        self.steps.iter().filter(|s| s.writes > 0)
    }
}

/// A swarm's dreams, carried on its [`crate::hub::Hub`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Dreams {
    #[serde(default)]
    pub config: Config,
    /// The latest runs, newest first (at most [`SHOWN`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub runs: Vec<Run>,
    /// Inputs come in since the last dream read: what the next one would fold.
    #[serde(default)]
    pub waiting: u32,
}

impl Dreams {
    /// The run going now, if one is.
    pub fn live(&self) -> Option<&Run> {
        self.runs.iter().find(|r| r.state.live())
    }
}

/// Dream commands a client sends its commander.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// The swarm's dreams and config. Replies [`Reply::Runs`].
    #[serde(rename = "dream.list")]
    List { project: ProjectId },
    /// Dream now. Refused while a dream runs. Replies [`Reply::Started`].
    #[serde(rename = "dream.start")]
    Start { project: ProjectId },
    /// Stop just this run and keep its completed writes. Replies [`crate::Reply::Accepted`].
    #[serde(rename = "dream.stop")]
    Stop { project: ProjectId, run: u64 },
    /// Replace the swarm's dream config. Replies [`crate::Reply::Accepted`].
    #[serde(rename = "dream.configure")]
    Configure { project: ProjectId, config: Config },
    /// Put every file `run` revised back to its revision before the run, as the user. Refused
    /// when a file changed after the run's last write to it. Replies [`Reply::Reverted`].
    #[serde(rename = "dream.revert")]
    Revert { project: ProjectId, run: u64 },
}

impl Command {
    pub fn project(&self) -> &ProjectId {
        match self {
            Command::List { project }
            | Command::Start { project }
            | Command::Stop { project, .. }
            | Command::Configure { project, .. }
            | Command::Revert { project, .. } => project,
        }
    }

    pub fn changes(&self) -> bool {
        !matches!(self, Command::List { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    #[serde(rename = "dream.runs")]
    Runs {
        project: ProjectId,
        config: Config,
        runs: Vec<Run>,
    },
    #[serde(rename = "dream.started")]
    Started { project: ProjectId, run: u64 },
    #[serde(rename = "dream.reverted")]
    Reverted {
        project: ProjectId,
        run: u64,
        /// Each file put back, and the revision it now is.
        files: Vec<(String, u64)>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dream_commands_ride_the_top_level_command_and_bad_configs_are_refused() {
        let start = crate::Command::Dream(Command::Start { project: "p".into() });
        let wire = serde_json::to_value(&start).unwrap();
        assert_eq!(wire["command"], "dream.start");
        assert_eq!(serde_json::from_value::<crate::Command>(wire).unwrap(), start);
        let reply = crate::Reply::Dream(Reply::Started {
            project: "p".into(),
            run: 3,
        });
        let wire = serde_json::to_string(&reply).unwrap();
        assert_eq!(serde_json::from_str::<crate::Reply>(&wire).unwrap(), reply);
        assert!(Config::default().check().is_ok());
        for bad in [
            Config {
                nightly_at: "25:00".into(),
                ..Config::default()
            },
            Config {
                cap_minutes: 0,
                ..Config::default()
            },
            Config {
                min_events: 0,
                ..Config::default()
            },
        ] {
            assert!(bad.check().is_err(), "{bad:?}");
        }
    }
}
