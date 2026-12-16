//! One opt-in per linked pull request. All policy and work live on the commander.

use crate::{Millis, ThreadId};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    #[default]
    Off,
    Waiting,
    Working,
    NeedsYou,
    Ready,
    Paused,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Limits {
    pub attempts: u8,
    pub tokens: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            attempts: 3,
            tokens: 300_000,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub thread: ThreadId,
    pub number: u64,
    pub state: State,
    pub summary: String,
    pub limits: Limits,
    pub spent: u64,
    pub turns: u8,
    pub merge_when_ready: bool,
    pub globally_paused: bool,
    pub chief_paused: bool,
    pub paused: bool,
    pub observed: Option<Millis>,
    pub ahead: Option<u32>,
    pub behind: Option<u32>,
    pub conflicts: bool,
    pub risky: bool,
    pub passed: u32,
    pub checks: u32,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command", deny_unknown_fields)]
pub enum Command {
    #[serde(rename = "autopilot.status")]
    Status { thread: ThreadId },
    #[serde(rename = "autopilot.on")]
    On { thread: ThreadId },
    #[serde(rename = "autopilot.off")]
    Off { thread: ThreadId },
    #[serde(rename = "autopilot.pause")]
    Pause { thread: ThreadId },
    /// Only a person can change the limits or the repository's merge policy.
    #[serde(rename = "autopilot.configure")]
    Configure {
        thread: ThreadId,
        limits: Limits,
        merge_when_ready: bool,
    },
    #[serde(rename = "autopilot.pause_all")]
    PauseAll { paused: bool },
}

impl Command {
    pub fn thread(&self) -> Option<&ThreadId> {
        match self {
            Self::Status { thread }
            | Self::On { thread }
            | Self::Off { thread }
            | Self::Pause { thread }
            | Self::Configure { thread, .. } => Some(thread),
            Self::PauseAll { .. } => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    #[serde(rename = "autopilot.status")]
    Status(Box<Status>),
}
