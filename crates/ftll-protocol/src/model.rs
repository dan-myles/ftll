//! What a daemon owns: projects, threads, runs and the turn items in a thread's transcript.
//!
//! [`TurnItemBody`] follows T3 Code's `OrchestrationV2TurnItem` union
//! (`packages/contracts/src/orchestrationV2.ts`), starting with the kinds OpenCode produces.

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::ids::{ApprovalId, ProjectId, RunId, ThreadId, TurnItemId};
use crate::sidebar::{ProjectSidebar, ThreadSidebar};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    pub id: ProjectId,
    pub name: String,
    /// Absolute path of the folder on the daemon's machine.
    pub path: String,
    pub created_at: Millis,
    // Sidebar & thread management
    #[serde(default)]
    pub sidebar: ProjectSidebar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThreadStatus {
    #[default]
    Idle,
    Running,
    // Sidebar & thread management: statuses the sidebar shows. The approvals unit sets the two
    // `Needs*` while an agent waits on the user.
    NeedsApproval,
    NeedsInput,
    /// The last run failed.
    Failed,
    /// The last run was stopped, by the user or a daemon restart. It can be resumed.
    Interrupted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thread {
    pub id: ThreadId,
    pub project: ProjectId,
    pub title: String,
    /// Which backend drives it, such as `"opencode"`.
    pub backend: String,
    /// `provider/model`, or `None` for the backend's default.
    pub model: Option<String>,
    pub status: ThreadStatus,
    pub created_at: Millis,
    pub updated_at: Millis,
    // Sidebar & thread management
    #[serde(default)]
    pub sidebar: ThreadSidebar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunStatus {
    Running,
    Completed,
    Interrupted,
    Failed,
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum RunOutcome {
    Completed,
    Interrupted { reason: String },
    Failed { message: String },
}

impl RunOutcome {
    pub fn status(&self) -> RunStatus {
        match self {
            RunOutcome::Completed => RunStatus::Completed,
            RunOutcome::Interrupted { .. } => RunStatus::Interrupted,
            RunOutcome::Failed { .. } => RunStatus::Failed,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    pub id: RunId,
    pub thread: ThreadId,
    pub status: RunStatus,
    pub started_at: Millis,
    pub ended_at: Option<Millis>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemStatus {
    Running,
    Completed,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalDecision {
    /// Allow this request only.
    Once,
    /// Allow this request and others like it for the session.
    Always,
    Reject,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TurnItem {
    pub id: TurnItemId,
    pub thread: ThreadId,
    pub run: Option<RunId>,
    /// Position in the transcript; strictly increasing per thread.
    pub ordinal: u64,
    pub status: ItemStatus,
    pub body: TurnItemBody,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TurnItemBody {
    UserMessage {
        text: String,
    },
    /// Markdown. `streaming` while deltas may still arrive.
    AssistantMessage {
        text: String,
        streaming: bool,
    },
    Reasoning {
        text: String,
        streaming: bool,
    },
    /// A shell command the agent ran.
    CommandExecution {
        command: String,
        output: Option<String>,
        exit_code: Option<i32>,
    },
    /// A file the agent wrote or edited.
    FileChange {
        path: String,
    },
    /// Any other tool call.
    Tool {
        name: String,
        input: serde_json::Value,
        output: Option<String>,
    },
    ApprovalRequest {
        approval: ApprovalId,
        /// What the agent wants to do, such as `"shell"` or `"edit"`.
        action: String,
        /// What it would act on: commands, paths, URLs.
        resources: Vec<String>,
        decision: Option<ApprovalDecision>,
    },
    Error {
        message: String,
    },
    SystemNotice {
        message: String,
    },
}

impl TurnItemBody {
    /// Appends streamed text to a message or reasoning body. Other kinds have no text to grow.
    pub fn append_text(&mut self, delta: &str) -> bool {
        match self {
            TurnItemBody::AssistantMessage { text, .. } | TurnItemBody::Reasoning { text, .. } => {
                text.push_str(delta);
                true
            }
            _ => false,
        }
    }
}
