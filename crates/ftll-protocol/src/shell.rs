//! The shell stream: what a sidebar needs about every project and thread on one daemon.
//!
//! A subscription starts with a [`ShellSnapshot`] (or, when resuming, the events after the
//! client's cursor), then carries every event where [`crate::Event::in_shell`] holds.

use serde::{Deserialize, Serialize};

use crate::ids::{Seq, ThreadId};
use crate::model::{Project, RuntimeMode, Thread};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShellSnapshot {
    /// The last event already reflected here. Events after it follow.
    pub seq: Seq,
    pub projects: Vec<Project>,
    /// Newest first.
    pub threads: Vec<Thread>,
    // Approvals
    /// The mode new threads start in.
    #[serde(default)]
    pub default_runtime_mode: RuntimeMode,
    // S5: who started a thread
    /// The threads an agent started with FTLL's tools, filled by a commander: every one of them,
    /// whatever its age, so a client can tell an agent's thread from the user's. Later ones come
    /// as `thread.launched`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<ThreadId>,
}
