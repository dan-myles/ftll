//! What a daemon owns: projects, threads, runs and the turn items in a thread's transcript.
//!
//! [`TurnItemBody`] follows T3 Code's `OrchestrationV2TurnItem` union
//! (`packages/contracts/src/orchestrationV2.ts`), starting with the kinds OpenCode produces.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::composer::AttachmentMeta;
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
    // Approvals
    /// What the user chose about the project's own OpenCode config.
    #[serde(default)]
    pub trust: ProjectTrust,
    // Repos, not folders (G1)
    /// Whether its folder is a git repository: `Some(false)` for a folder that isn't, which takes
    /// no new thread until it is made one; `None` when it hasn't been looked at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git: Option<bool>,
    /// Its `origin` remote, as written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<String>,
    /// The repository it is, named by its remote: any machine can run it, cloned there on demand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<crate::repos::RepoKey>,
}

/// What the user chose for a project with OpenCode config of its own (`opencode.json`,
/// `opencode.jsonc` or `.opencode/`, in its folder or one above), which can run plugins, MCP
/// servers and formatter commands outside FTLL's modes. A project without any needs no choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectTrust {
    /// Not asked yet.
    #[default]
    Undecided,
    /// Its config runs, later edits included.
    Trusted,
    /// Its new threads run without its config; the agent still gets its `AGENTS.md`.
    WithoutProjectConfig,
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
    // Composer
    /// The model's variant (reasoning effort), or `None` for its default.
    #[serde(default)]
    pub variant: Option<String>,
    pub status: ThreadStatus,
    /// The current run's short activity line, safe to show outside the transcript.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
    pub created_at: Millis,
    pub updated_at: Millis,
    // Sidebar & thread management
    #[serde(default)]
    pub sidebar: ThreadSidebar,
    // git
    /// Where it works when not in its project's folder: a worktree. Boxed: most threads have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<Box<crate::git::Workspace>>,
    // Git actions
    /// The pull request it is linked to, as last synced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<crate::git::ThreadPr>,
    // Issues (N3)
    /// The issue the thread works on, linked by the user.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<crate::issues::ThreadIssue>,
    // Commander
    /// The machine it runs on, filled by a commander. `None` from a satellite: it is that one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<crate::ids::MachineId>,
    // Approvals
    #[serde(default)]
    pub runtime_mode: RuntimeMode,
    /// What "always allow" let through in this thread, on top of `runtime_mode`.
    #[serde(default)]
    pub grants: Vec<PermissionGrant>,
    /// Whether its agent reads the project's own config; false when the user chose to run the
    /// project without it.
    #[serde(default = "yes")]
    pub project_config: bool,
    // Thread extras (U4)
    /// The thread and response this one was forked from. Boxed: most threads have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forked_from: Option<Box<ForkOrigin>>,
    // Resume at reset (U6)
    /// When its machine resumes it: a run stopped on a used-up usage limit, set to go on when the
    /// limit resets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resume_at: Option<ResumeAt>,
    // Per-thread login
    #[serde(default, skip_serializing_if = "crate::credential::ThreadLogin::untouched")]
    pub login: crate::credential::ThreadLogin,
    // Thread groups (N1)
    /// The group it is in, by name ([`crate::sidebar::group_name`]), when it is in one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
}

// Resume at reset (U6)
/// A thread's resume, waiting on its machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResumeAt {
    /// The thread's finished-run count when it was set, as `thread.resume` takes it: a thread
    /// the user went on with meanwhile isn't resumed.
    pub after: u64,
    pub at: Millis,
}

// Thread extras (U4)
/// Where a fork came from, kept on the fork so it can link back, also once the source is gone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForkOrigin {
    // Side chats (N1)
    #[serde(default)]
    pub side_chat: bool,
    pub thread: ThreadId,
    /// The response it was forked at; `None` for the whole thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<crate::ids::TurnItemId>,
    /// The source's title when it was forked.
    pub title: String,
}

fn yes() -> bool {
    true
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
    /// Vault login captured at admission, if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login: Option<crate::credential::Pin>,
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
    /// Allow this request, and from now on others like it in this thread (its
    /// [`PermissionGrant`]s).
    Always,
    Reject,
}

// Approvals

/// What an agent may do without asking, per thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeMode {
    /// Ask before commands and file edits.
    #[default]
    ApprovalRequired,
    /// Edit files without asking; ask before commands.
    AutoAcceptEdits,
    /// Let the backend's own review decide. Backends without one ask, as in `ApprovalRequired`.
    Auto,
    /// Never ask.
    FullAccess,
}

impl RuntimeMode {
    pub const ALL: [RuntimeMode; 4] = [
        RuntimeMode::ApprovalRequired,
        RuntimeMode::AutoAcceptEdits,
        RuntimeMode::Auto,
        RuntimeMode::FullAccess,
    ];
}

/// An "always allow" for one thread: requests for `action` on resources matching `pattern` (a
/// glob, such as `"git push *"`) pass without asking.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PermissionGrant {
    pub action: String,
    pub pattern: String,
}

/// What an approval request would let the agent do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalKind {
    Command,
    FileEdit,
    #[default]
    Other,
}

/// One question in a [`TurnItemBody::UserInputRequest`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    /// Names this question's entry in [`Answers`].
    pub key: String,
    /// A short label, such as "Color".
    pub header: String,
    pub question: String,
    pub options: Vec<QuestionOption>,
    /// More than one option may be picked.
    pub multiple: bool,
    /// The user may type their own answer.
    pub custom: bool,
    pub required: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuestionOption {
    /// What the answer carries when picked.
    pub value: String,
    pub label: String,
    pub description: Option<String>,
}

/// Answers by [`Question::key`]: the picked option values, then any typed answer.
pub type Answers = BTreeMap<String, Vec<String>>;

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
        // Composer
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        attachments: Vec<AttachmentMeta>,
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
    /// The agent asks before acting. While pending the item is `Running`; once answered it is
    /// `Completed` with a `decision`; when the agent stopped waiting first it is `Failed` (expired).
    ApprovalRequest {
        approval: ApprovalId,
        /// What the agent wants to do, such as `"shell"` or `"edit"`.
        action: String,
        /// What it would act on: commands, paths, URLs.
        resources: Vec<String>,
        decision: Option<ApprovalDecision>,
        // Approvals
        #[serde(default)]
        kind: ApprovalKind,
        /// What [`ApprovalDecision::Always`] would allow from now on, such as `"git *"`. Empty
        /// when the backend offers no "always".
        #[serde(default)]
        always: Vec<String>,
        /// A unified diff of the proposed edit.
        #[serde(default)]
        diff: Option<String>,
        /// Why the backend asks, when it says.
        #[serde(default)]
        reason: Option<String>,
        /// The subagent that asked, when it wasn't the thread's own agent.
        #[serde(default)]
        subagent: Option<String>,
    },
    // Approvals
    /// The agent asks the user questions. Pending while `Running`; `Completed` with `answers`
    /// once answered, or without them when dismissed; `Failed` when it expired. No questions
    /// means the backend asked for something FTLL can't show, which can only be dismissed.
    UserInputRequest {
        request: ApprovalId,
        title: String,
        questions: Vec<Question>,
        answers: Option<Answers>,
        subagent: Option<String>,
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
        /// `auto`, `manual` or `idle`.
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
    // Thread extras (U4)
    /// Its size in pixels, read from its header when it arrived, so a thumbnail takes its place
    /// before it decodes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<[u32; 2]>,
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

// Approvals
impl TurnItemBody {
    /// The request id of an approval or question, which the user's answer names.
    pub fn request(&self) -> Option<&ApprovalId> {
        match self {
            TurnItemBody::ApprovalRequest { approval, .. } => Some(approval),
            TurnItemBody::UserInputRequest { request, .. } => Some(request),
            _ => None,
        }
    }
}
