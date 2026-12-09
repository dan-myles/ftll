//! What a client asks the daemon to do. Each command goes in a [`crate::Request`] whose id makes a
//! retry safe: the daemon runs a request id once and answers every repeat, including one sent while
//! the first is still running, with the first outcome (a [`Reply`] or an error).

use serde::{Deserialize, Serialize};

use crate::ids::{ApprovalId, ProjectId, RunId, ThreadId, TurnItemId};
use crate::model::{ApprovalDecision, Project, Thread};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// Add a folder on the daemon's machine. Adding the same path again returns the existing project.
    #[serde(rename = "project.add")]
    ProjectAdd { path: String },
    #[serde(rename = "project.list")]
    ProjectList,
    #[serde(rename = "thread.create")]
    ThreadCreate {
        project: ProjectId,
        title: Option<String>,
        /// `provider/model`, or `None` for the backend's default.
        model: Option<String>,
    },
    /// Start a run with this message. Fails while the thread already has a run going.
    #[serde(rename = "message.send")]
    MessageSend { thread: ThreadId, text: String },
    /// Ask the backend to stop `run`. The run ends with a `run.finished` event. Fails with
    /// `Conflict` once `run` is no longer the thread's running run, so a replayed interrupt can't
    /// stop a later one.
    #[serde(rename = "run.interrupt")]
    RunInterrupt { thread: ThreadId, run: RunId },
    #[serde(rename = "approval.respond")]
    ApprovalRespond {
        thread: ThreadId,
        approval: ApprovalId,
        decision: ApprovalDecision,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "reply", rename_all = "snake_case")]
pub enum Reply {
    Project {
        project: Project,
    },
    Projects {
        projects: Vec<Project>,
    },
    Thread {
        thread: Thread,
    },
    MessageSent {
        run: RunId,
        item: TurnItemId,
    },
    /// The command was accepted; its effects arrive as events.
    Accepted,
    /// A subscription started; its items arrive as [`crate::DaemonMessage::Stream`].
    Subscribed,
}
