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
pub struct Activity {
    pub at: Millis,
    pub summary: String,
    pub commit: Option<String>,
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
    #[serde(default)]
    pub personal: bool,
    #[serde(default)]
    pub history: Vec<Activity>,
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
    /// Only the human decision card reads an unpublished candidate.
    #[serde(rename = "autopilot.candidate")]
    Candidate { thread: ThreadId, entry: String },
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
        /// A person declares the branch private to this thread for leased rebases.
        personal: bool,
        merge_when_ready: bool,
    },
    #[serde(rename = "autopilot.pause_all")]
    PauseAll { paused: bool },
}

impl Command {
    pub fn thread(&self) -> Option<&ThreadId> {
        match self {
            Self::Status { thread }
            | Self::Candidate { thread, .. }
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
    #[serde(rename = "autopilot.candidate")]
    Candidate {
        entry: String,
        oid: String,
        diff: String,
    },
}

pub const ALLOW: &str = "Allow this change";

/// The queue key selects the proposal. The answer must also name the commit
/// the app displayed. A label alone cannot authorize publication.
pub fn allow(oid: &str) -> crate::queue::Answer {
    crate::queue::Answer::Answers {
        answers: [("candidate".into(), vec![ALLOW.into(), oid.into()])].into(),
    }
}

/// A commander-issued generation. The counter always increases, including after Off,
/// relink or a restart. A stale activation cannot undo a newer stop on the machine.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Lease {
    pub thread: ThreadId,
    pub epoch: i64,
    pub repo: crate::repos::RepoKey,
    pub number: u64,
    pub branch: String,
    pub base: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "step", rename_all = "snake_case")]
pub enum Step {
    /// Keep Watch out while bound. A paused job stays bound but cannot spend.
    Bind {
        lease: Lease,
        active: bool,
        paused: bool,
    },
    /// Recheck the managed checkout just before a push. A rewrite also needs
    /// a creation receipt for this thread and no other user of the branch.
    Verify {
        lease: Lease,
        head: String,
        rewrite: bool,
    },
    /// Move a clean checkout to the published candidate already in its object store.
    Update {
        lease: Lease,
        head: String,
        candidate: String,
    },
    /// Read a metered result without dispatching the request again.
    Receipt { lease: Lease },
    /// Check the exact candidate supplied through the managed repository bundle.
    Check {
        lease: Lease,
        head: String,
        candidate: String,
    },
    /// One turn in a disposable worktree. Record acceptance before moving the session.
    Propose {
        lease: Lease,
        head: String,
        brief: String,
    },
}

/// Only a completed, metered proposal may advance to a candidate.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum Response {
    Bound,
    Verified,
    Updated,
    Busy,
    Refused {
        reason: String,
    },
    Uncertain,
    Proposal {
        patch: Option<String>,
        tokens: u64,
        run: crate::RunId,
    },
    Checked,
    Failed {
        check: String,
    },
}
