//! The Chief of Staff (C1, `docs/CHIEF.md`): the commander's own orchestrator, the one the user
//! talks to. The app calls it **Commander**. It is a named swarm (captain) of kind `chief`, one per
//! commander, whose thread lives in a scratch project of its own and whose reach is the whole
//! commander, never `admin`.

use serde::{Deserialize, Serialize};

use crate::{MachineId, Millis, ProjectId, ThreadId};

/// The captain id the chief is kept under.
pub const ID: &str = "chief";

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

/// What is going on across the commander, as the chief and its screen see it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Today {
    /// Threads in a turn now, per project: `(project name, count)`, busiest first.
    pub running: Vec<(String, u32)>,
    /// Batches still running.
    pub batches: u32,
    /// Entries in the decision queue waiting on the user.
    pub waiting_on_you: u32,
    /// The newest open issues agents filed: `(#seq, priority, title)`, at most 5.
    pub issues: Vec<(u64, u8, String)>,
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
    pub at: Millis,
}

/// App to commander.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// The chief now. Needs `read`. Replies [`Reply::Chief`].
    #[serde(rename = "chief.snapshot")]
    Snapshot,
    /// Turns the chief on the first time: makes its project, its named swarm and its drive, on
    /// the captain host. Again later, it changes nothing. Needs `operate`. Replies [`Reply::Chief`].
    #[serde(rename = "chief.open")]
    Open,
    /// Stops its wakes and new delegation until [`Command::Resume`]; with `stop_work`, also stops
    /// every thread of its crew that is in a turn. Needs `operate`. Replies [`Reply::Chief`].
    #[serde(rename = "chief.pause")]
    Pause {
        #[serde(default)]
        stop_work: bool,
    },
    /// Needs `operate`. Replies [`Reply::Chief`].
    #[serde(rename = "chief.resume")]
    Resume,
}

impl Command {
    pub fn changes(&self) -> bool {
        !matches!(self, Command::Snapshot)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    #[serde(rename = "chief.chief")]
    Chief(Box<Chief>),
}
