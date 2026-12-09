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
    // Commander
    /// Every folder holding this project, one per machine, filled by a commander. Empty from a
    /// satellite, whose project is the one folder at `path`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checkouts: Vec<crate::placement::Checkout>,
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
    // git
    /// Where it works when not in its project's folder: a worktree. Boxed: most threads have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<Box<crate::git::Workspace>>,
    // Commander
    /// The machine it runs on, filled by a commander. `None` from a satellite: it is that one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<crate::ids::MachineId>,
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
    // Transcript
    /// The [`TurnItemBody::Subagent`] item this one belongs to: work done in a child session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<TurnItemId>,
    /// When the daemon first saw the item.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<Millis>,
    /// When it stopped running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<Millis>,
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
        /// One patch per file the call changed, when the backend reports them.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        diffs: Vec<FilePatch>,
    },
    /// Any other tool call.
    Tool {
        name: String,
        input: serde_json::Value,
        output: Option<String>,
        /// Images the tool returned, such as a screenshot or an image file it read.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        images: Vec<ImagePart>,
        /// What the backend reports about the call beyond its output, such as nested calls.
        #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
        metadata: serde_json::Value,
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
    // Transcript
    /// The agent's plan, as its latest todo update left it.
    TodoList {
        todos: Vec<Todo>,
    },
    /// Work handed to a child session. Items done there carry this item as their `parent`.
    Subagent {
        /// The backend's id for the child session.
        session: String,
        agent: String,
        description: String,
        prompt: String,
        /// What the child reported back once it finished.
        result: Option<String>,
    },
    /// The conversation so far was summarised to free context.
    Compaction {
        /// `auto` or `manual`.
        reason: String,
        summary: Option<String>,
    },
    /// Tokens and cost of one run, summed over its steps.
    Usage {
        usage: TokenUsage,
    },
}

// Transcript
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilePatch {
    /// Relative to the project, as the backend reports it.
    pub path: String,
    /// A unified diff of the change.
    pub patch: String,
    pub additions: u32,
    pub deletions: u32,
}

/// An image as a URI: `data:` with the bytes inline, so a client never reads the daemon's disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImagePart {
    pub mime: String,
    pub uri: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Todo {
    pub content: String,
    pub status: TodoStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TodoStatus {
    Pending,
    InProgress,
    Completed,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct TokenUsage {
    pub input: u64,
    pub output: u64,
    pub reasoning: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    /// US dollars, when the provider charges for the model.
    pub cost: f64,
}

impl TurnItemBody {
    /// Appends streamed text to a message or reasoning body, or a running command's output. Other
    /// kinds have no text to grow.
    pub fn append_text(&mut self, delta: &str) -> bool {
        match self {
            TurnItemBody::AssistantMessage { text, .. } | TurnItemBody::Reasoning { text, .. } => {
                text.push_str(delta);
                true
            }
            TurnItemBody::CommandExecution { output, .. } => {
                output.get_or_insert_default().push_str(delta);
                true
            }
            _ => false,
        }
    }
}
