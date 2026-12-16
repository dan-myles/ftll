//! The Chief of Staff (C1, `docs/CHIEF.md`): the commander's own orchestrator, the one the user
//! talks to. The app calls it **Commander**. It is a named swarm (captain) of kind `chief`, one per
//! commander, whose thread lives in a scratch project of its own and whose reach is the whole
//! commander, never `admin`.

use serde::{Deserialize, Serialize};

use crate::{MachineId, Millis, ProjectId, ThreadId};

/// The captain id the chief is kept under.
pub const ID: &str = "chief";

/// The profile a person edits in Commander’s Memory panel.
pub const PROFILE: &str = "memory/USER.md";

/// The small part of Commander that travels on the hub stream. Clients fetch the
/// full rollup and audit entries only while looking at Commander.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Presence {
    pub state: State,
    pub thread: Option<ThreadId>,
    pub project: Option<ProjectId>,
    pub machine: Option<MachineId>,
    pub drive_revision: u64,
    pub audit_revision: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Activity {
    /// Present only while the person can withdraw this route.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub idea: Option<u64>,
    pub action: String,
    pub target: Option<String>,
    pub summary: String,
    pub reason: String,
    pub outcome: String,
    pub at: Millis,
}

/// Where the chief stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Never opened: nothing made, no model running.
    Off,
    /// Being made: its project and thread on their way.
    Starting,
    /// Its thread is waiting for something to happen.
    Idle,
    /// Its thread is in a turn.
    Working,
    /// A person paused it: no wakes, no new delegation.
    Paused,
    /// No captain host is online to run it on.
    NoHost,
}

/// The brief and optional text file to collect. By default the final reply is
/// the deliverable. A caller may lower either limit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ErrandSpec {
    pub brief: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    #[serde(default = "limit")]
    pub minutes: u32,
    #[serde(default = "limit")]
    pub turns: u32,
}

fn limit() -> u32 {
    30
}

impl ErrandSpec {
    pub fn check(&self) -> Result<(), String> {
        if self.brief.trim().is_empty() || self.brief.len() > 8192 {
            return Err("Give the errand a brief of 1 to 8192 bytes.".into());
        }
        if !(1..=limit()).contains(&self.minutes) || !(1..=limit()).contains(&self.turns) {
            return Err("An errand takes 1 to 30 minutes and 1 to 30 turns.".into());
        }
        if let Some(file) = &self.output
            && (file.is_empty()
                || file.len() > 120
                || file.starts_with('.')
                || !file
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.')))
        {
            return Err("Use a plain file name in the scratch folder, such as report.md.".into());
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrandState {
    Starting,
    Running,
    Finished,
    Failed,
    Partial,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Errand {
    pub id: String,
    pub thread: Option<ThreadId>,
    pub state: ErrandState,
    pub at: Millis,
    pub deadline: Millis,
}

/// What is going on across the commander, as the chief and its screen see it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Today {
    /// Ideas delivered since local midnight and still assigned.
    #[serde(default)]
    pub ideas_today: u32,
    /// Active errands first, then the newest results. At most 20.
    #[serde(default)]
    pub errands: Vec<Errand>,
    /// Threads in a turn now, per project: `(project name, count)`, busiest first.
    pub running: Vec<(String, u32)>,
    /// Batches still running.
    pub batches: u32,
    /// Entries in the decision queue waiting on the user.
    pub waiting_on_you: u32,
    /// The newest open issues agents filed: `(#seq, priority, title)`, at most 5.
    pub issues: Vec<(u64, u8, String)>,
    /// Total open across all repositories, including issues outside the five shown.
    #[serde(default)]
    pub open_issues: u32,
    #[serde(default)]
    pub cleanup: crate::feedback::CleanupCounts,
    /// Machines online, and offline.
    pub online: u32,
    pub offline: u32,
    /// Tokens its tree spent today, held for running work, and its daily budget (C1 1b).
    #[serde(default)]
    pub tokens: u64,
    #[serde(default)]
    pub reserved: u64,
    #[serde(default)]
    pub budget: u64,
    /// Why it is paused, when it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paused: Option<String>,
}

/// An addition from a dream that a person has yet to accept or dismiss.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    pub thread: Option<ThreadId>,
    pub id: u64,
    pub run: u64,
    pub path: String,
    pub text: String,
}

/// The chief as clients see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chief {
    pub state: State,
    /// Its thread now, once made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<ProjectId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<MachineId>,
    pub today: Today,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proposals: Vec<Proposal>,
    pub at: Millis,
}

/// App to commander.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// The chief now. Needs `read`. Replies [`Reply::Chief`].
    #[serde(rename = "chief.snapshot")]
    Snapshot,
    /// The last 100 audit entries, newest first. Needs read.
    #[serde(rename = "chief.activity")]
    Activity,
    /// A person accepts the suggestion against the displayed revision, or dismisses it (None).
    #[serde(rename = "chief.review")]
    Review { proposal: u64, revision: Option<u64> },
    /// Recall an unread idea, or ask the lead to stop if it already read it.
    #[serde(rename = "chief.undo_idea")]
    UndoIdea { idea: u64 },
    /// Turns the chief on the first time: makes its project, its named swarm and its drive, on
    /// the captain host. Again later, it changes nothing. Needs `operate`. Replies [`Reply::Chief`].
    #[serde(rename = "chief.open")]
    Open,
    /// Run a job in its own scratch folder. Needs operate.
    #[serde(rename = "chief.errand")]
    Errand { spec: ErrandSpec },
    /// Stops its wakes and new delegation until [`Command::Resume`]; with `stop_work`, also stops
    /// every thread of its crew that is in a turn. Needs `operate`. Replies [`Reply::Chief`].
    #[serde(rename = "chief.pause")]
    Pause {
        #[serde(default)]
        stop_work: bool,
    },
    /// Pause until a deadline chosen in the person's local time zone, even across restarts.
    #[serde(rename = "chief.pause_until")]
    PauseUntil {
        until: Millis,
        #[serde(default)]
        stop_work: bool,
    },
    /// Needs `operate`. Replies [`Reply::Chief`].
    #[serde(rename = "chief.resume")]
    Resume,
}

impl Command {
    pub fn changes(&self) -> bool {
        !matches!(self, Command::Snapshot | Command::Activity)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    #[serde(rename = "chief.activity")]
    Activity { entries: Vec<Activity> },
    /// The accepted job. Follow it by id in Today.
    #[serde(rename = "chief.errand")]
    Errand { id: String },
    #[serde(rename = "chief.chief")]
    Chief(Box<Chief>),
}
