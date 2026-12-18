//! What happened on the daemon, as appended to its event log. Every client view is a fold over
//! these, starting from a [`crate::ShellSnapshot`] or [`crate::ThreadSnapshot`].

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::composer::{QueuedMessage, Usage};
use crate::ids::{MachineId, ProjectId, QueuedId, RunId, Seq, ThreadId, TurnItemId};
use crate::model::{
    PermissionGrant, Project, ProjectTrust, Run, RunOutcome, RuntimeMode, Thread, ThreadStatus, TurnItem,
};
use crate::sidebar::Placement;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event")]
pub enum Event {
    #[serde(rename = "project.added")]
    ProjectAdded { project: Project },
    #[serde(rename = "thread.created")]
    ThreadCreated { thread: Thread },
    #[serde(rename = "thread.renamed")]
    ThreadRenamed { thread: ThreadId, title: String },
    #[serde(rename = "run.started")]
    RunStarted { run: Run },
    #[serde(rename = "run.finished")]
    RunFinished {
        thread: ThreadId,
        run: RunId,
        outcome: RunOutcome,
    },
    /// A turn item was added or changed; `item` is its whole new state.
    #[serde(rename = "item.upserted")]
    ItemUpserted { item: TurnItem },
    /// Streamed text appended to a message or reasoning item.
    #[serde(rename = "item.text_appended")]
    ItemTextAppended {
        thread: ThreadId,
        item: TurnItemId,
        text: String,
    },
    // Sidebar & thread management
    /// A project's name, place or kind changed; `project` is its whole new state.
    #[serde(rename = "project.updated")]
    ProjectUpdated { project: Project },
    /// FTLL set the thread's title (a rename, a regenerated title, a fork's name): it is the
    /// user's from now on. Backend renames are [`Event::ThreadRenamed`].
    #[serde(rename = "thread.titled")]
    ThreadTitled { thread: ThreadId, title: String },
    #[serde(rename = "thread.placed")]
    ThreadPlaced { thread: ThreadId, place: Placement },
    /// Ranks 0, 1, 2… in this order.
    #[serde(rename = "threads.reordered")]
    ThreadsReordered { threads: Vec<ThreadId> },
    #[serde(rename = "thread.unread_set")]
    ThreadUnreadSet { thread: ThreadId, unread: bool },
    // Thread groups (N1)
    /// The thread joined group `group`, or left its group when `None`.
    #[serde(rename = "thread.group_set")]
    ThreadGroupSet { thread: ThreadId, group: Option<String> },
    #[serde(rename = "thread.deleted")]
    ThreadDeleted { thread: ThreadId },
    // Approvals
    /// A thread started or stopped waiting on the user, or its current activity changed.
    #[serde(rename = "thread.status_changed")]
    ThreadStatusChanged {
        thread: ThreadId,
        status: ThreadStatus,
        /// Present only for an in-place update to a running thread. A status transition clears it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        activity: Option<String>,
    },
    #[serde(rename = "thread.runtime_mode_set")]
    ThreadRuntimeModeSet { thread: ThreadId, mode: RuntimeMode },
    #[serde(rename = "runtime_mode.default_set")]
    DefaultRuntimeModeSet { mode: RuntimeMode },
    /// "Always allow" added these to the thread's grants.
    #[serde(rename = "thread.permissions_granted")]
    ThreadPermissionsGranted {
        thread: ThreadId,
        grants: Vec<PermissionGrant>,
    },
    /// The user took back a grant.
    #[serde(rename = "thread.permission_revoked")]
    ThreadPermissionRevoked {
        thread: ThreadId,
        grant: PermissionGrant,
    },
    /// The user chose whether a project's own OpenCode config runs.
    #[serde(rename = "project.trust_set")]
    ProjectTrustSet { project: ProjectId, trust: ProjectTrust },
    // Git actions
    /// A pull request was linked to the thread, by a git action, its branch or the user.
    #[serde(rename = "thread.pr_linked")]
    ThreadPrLinked {
        thread: ThreadId,
        pr: crate::git::ThreadPr,
    },
    /// The linked pull request changed: its state, checks, review or watch.
    #[serde(rename = "thread.pr_updated")]
    ThreadPrUpdated {
        thread: ThreadId,
        pr: crate::git::ThreadPr,
    },
    #[serde(rename = "thread.pr_unlinked")]
    ThreadPrUnlinked { thread: ThreadId },
    // Cleanup (N3)
    /// Cleanup removed the thread's worktree, keeping `branch` (`Some`), or the worktree is back
    /// (`None`).
    #[serde(rename = "thread.worktree_parked")]
    ThreadWorktreeParked {
        thread: ThreadId,
        branch: Option<String>,
    },
    // Issues (N3)
    /// The issue the thread works on, or none.
    #[serde(rename = "thread.issue_set")]
    ThreadIssueSet {
        thread: ThreadId,
        issue: Option<crate::issues::ThreadIssue>,
    },
    // Resume at reset (U6)
    /// The thread's machine resumes it at `resume`'s time, or no longer (`None`).
    #[serde(rename = "thread.resume_set")]
    ThreadResumeSet {
        thread: ThreadId,
        resume: Option<crate::model::ResumeAt>,
    },
    // Composer
    /// Only the wait state crosses the shell stream. Queue contents stay on the thread.
    #[serde(rename = "thread.slot_wait")]
    ThreadSlotWait { thread: ThreadId, waiting: bool },
    // Per-thread login
    #[serde(rename = "thread.login_changed")]
    ThreadLoginChanged {
        thread: ThreadId,
        login: crate::credential::ThreadLogin,
    },
    #[serde(rename = "thread.configured")]
    ThreadConfigured {
        thread: ThreadId,
        model: Option<String>,
        variant: Option<String>,
    },
    #[serde(rename = "thread.usage")]
    ThreadUsage { thread: ThreadId, usage: Usage },
    /// Items from `ordinal` on were rewound away.
    #[serde(rename = "items.removed")]
    ItemsRemoved { thread: ThreadId, ordinal: u64 },
    /// Joins the end of the thread's queue.
    #[serde(rename = "queue.added")]
    QueueAdded {
        thread: ThreadId,
        message: QueuedMessage,
    },
    #[serde(rename = "queue.updated")]
    QueueUpdated {
        thread: ThreadId,
        id: QueuedId,
        text: String,
    },
    /// Left the queue: sent or removed.
    #[serde(rename = "queue.removed")]
    QueueRemoved { thread: ThreadId, id: QueuedId },
    /// Thread slots. The queue entry is ready to start as soon as this machine has room.
    #[serde(rename = "queue.waiting")]
    QueueWaiting { thread: ThreadId, id: QueuedId },
    #[serde(rename = "queue.moved")]
    QueueMoved { thread: ThreadId, id: QueuedId, to: u32 },
    /// A sent message wasn't taken (the agent was busy with work of its own), so it waits again
    /// at the head of the queue as `message`, which names its item (`message.item`).
    #[serde(rename = "queue.returned")]
    QueueReturned {
        thread: ThreadId,
        message: QueuedMessage,
    },
    /// A message that never reached the backend was removed from the queue it came back to: it
    /// leaves the transcript too.
    #[serde(rename = "item.withdrawn")]
    ItemWithdrawn { thread: ThreadId, item: TurnItemId },
    /// The queued message couldn't be sent, so the queue waits on it.
    #[serde(rename = "queue.failed")]
    QueueFailed {
        thread: ThreadId,
        id: QueuedId,
        message: String,
    },
    /// A fresh backend session starts with the item at `ordinal`; messages before it can't be
    /// rewound to.
    #[serde(rename = "thread.session_started")]
    ThreadSessionStarted { thread: ThreadId, ordinal: u64 },
    // Threads across machines (A2)
    /// `thread` runs on the backend's session `session` from now on, in place of any before it.
    /// `fresh`: the session holds nothing told yet (a new one, not a fork or an import).
    #[serde(rename = "thread.session_bound")]
    ThreadSessionBound {
        thread: ThreadId,
        backend: String,
        session: String,
        fresh: bool,
    },
    /// `thread` is held for the move `transfer` to `to`: nothing changes it here until it thaws
    /// or leaves.
    #[serde(rename = "thread.frozen")]
    ThreadFrozen {
        thread: ThreadId,
        transfer: String,
        to: MachineId,
    },
    /// The move `transfer` let go of `thread`: it was rolled back, or the thread left.
    #[serde(rename = "thread.thawed")]
    ThreadThawed { thread: ThreadId, transfer: String },
    /// The message for `item` may not have reached the backend.
    #[serde(rename = "delivery.failed")]
    DeliveryFailed {
        thread: ThreadId,
        item: TurnItemId,
        error: String,
        /// The backend answered no; otherwise it's unknown whether it has the message.
        refused: bool,
    },
    /// The user retried it: it's on its way again, with the id it was first sent with.
    #[serde(rename = "delivery.retrying")]
    DeliveryRetrying { thread: ThreadId, item: TurnItemId },
    /// The user gave up on it. It stays in the transcript and won't be sent again.
    #[serde(rename = "delivery.discarded")]
    DeliveryDiscarded { thread: ThreadId, item: TurnItemId },
    /// The message for `item` was delivered after all.
    #[serde(rename = "delivery.cleared")]
    DeliveryCleared { thread: ThreadId, item: TurnItemId },
    // Thread transfer (H9)
    /// A thread moved here from another machine, whole: it is new to this log, under the id it
    /// had there, with its runs (all ended) and its transcript.
    #[serde(rename = "thread.imported")]
    ThreadImported {
        thread: Thread,
        runs: Vec<Run>,
        items: Vec<TurnItem>,
    },
    // S5: who started a thread
    /// An agent started `thread` with FTLL's tools (a launch or a delegation). In the commander's
    /// log only; clients add it to [`crate::shell::ShellSnapshot::agents`].
    #[serde(rename = "thread.launched")]
    ThreadLaunched { thread: ThreadId },
    // Commander
    // One variant per subject, as in [`crate::Command`]: untagged, last, each wrapping the
    // subject's own enum with dotted names. These live in the commander's log only.
    #[serde(untagged)]
    Machine(crate::machine::Event),
    #[serde(untagged)]
    Placement(crate::placement::Event),
    #[serde(untagged)]
    Config(crate::config::Event),
    #[serde(untagged)]
    Hub(crate::hub::Event),
    #[serde(untagged)]
    Automation(crate::automation::Event),
    // Board
    #[serde(untagged)]
    Board(crate::hub::board::Event),
    #[serde(untagged)]
    Captain(crate::captain::Event),
    // Batches (H10)
    #[serde(untagged)]
    Swarm(crate::swarm::Event),
    // Agent tools
    #[serde(untagged)]
    Tool(crate::tool::Event),
    // Executor
    #[serde(untagged)]
    Executor(crate::executor::Event),
    #[serde(untagged)]
    Catalog(crate::catalog::Event),
    // Outbox and the decision queue
    #[serde(untagged)]
    Queue(crate::queue::Event),
    // Thread transfer (H9): the commander's log; clients see moves in the fleet.
    #[serde(untagged)]
    Transfer(crate::transfer::Event),
}

impl Event {
    /// The thread this event belongs to, if any. Thread streams carry exactly these.
    pub fn thread(&self) -> Option<&ThreadId> {
        match self {
            Event::ProjectAdded { .. } => None,
            Event::ThreadCreated { thread } => Some(&thread.id),
            Event::ThreadRenamed { thread, .. } => Some(thread),
            Event::RunStarted { run } => Some(&run.thread),
            Event::RunFinished { thread, .. } => Some(thread),
            Event::ItemUpserted { item } => Some(&item.thread),
            Event::ItemTextAppended { thread, .. } => Some(thread),
            // Sidebar & thread management
            Event::ProjectUpdated { .. } | Event::ThreadsReordered { .. } => None,
            Event::ThreadPlaced { thread, .. }
            | Event::ThreadTitled { thread, .. }
            | Event::ThreadUnreadSet { thread, .. }
            // Thread groups (N1)
            | Event::ThreadGroupSet { thread, .. }
            | Event::ThreadDeleted { thread } => Some(thread),
            // Approvals
            Event::ThreadStatusChanged { thread, .. }
            | Event::ThreadRuntimeModeSet { thread, .. }
            | Event::ThreadPermissionsGranted { thread, .. }
            | Event::ThreadPermissionRevoked { thread, .. } => Some(thread),
            Event::DefaultRuntimeModeSet { .. } | Event::ProjectTrustSet { .. } => None,
            // Git actions
            Event::ThreadPrLinked { thread, .. }
            | Event::ThreadPrUpdated { thread, .. }
            | Event::ThreadPrUnlinked { thread } => Some(thread),
            // Resume at reset (U6)
            Event::ThreadResumeSet { thread, .. } => Some(thread),
            // Issues (N3)
            Event::ThreadIssueSet { thread, .. } => Some(thread),
            // Cleanup (N3)
            Event::ThreadWorktreeParked { thread, .. } => Some(thread),
            Event::ThreadSlotWait { thread, .. }
            | Event::ThreadLoginChanged { thread, .. }
            | Event::ThreadConfigured { thread, .. }
            | Event::ThreadUsage { thread, .. }
            | Event::ItemsRemoved { thread, .. }
            | Event::QueueAdded { thread, .. }
            | Event::QueueUpdated { thread, .. }
            | Event::QueueRemoved { thread, .. }
            | Event::QueueWaiting { thread, .. }
            | Event::QueueMoved { thread, .. }
            | Event::QueueFailed { thread, .. }
            | Event::ThreadSessionStarted { thread, .. }
            // Threads across machines (A2)
            | Event::ThreadSessionBound { thread, .. }
            | Event::ThreadFrozen { thread, .. }
            | Event::ThreadThawed { thread, .. }
            | Event::QueueReturned { thread, .. }
            | Event::ItemWithdrawn { thread, .. }
            | Event::DeliveryFailed { thread, .. }
            | Event::DeliveryCleared { thread, .. }
            | Event::DeliveryRetrying { thread, .. }
            | Event::DeliveryDiscarded { thread, .. } => Some(thread),
            // Thread transfer (H9)
            Event::ThreadImported { thread, .. } => Some(&thread.id),
            Event::Transfer(crate::transfer::Event::Progress { transfer }) => Some(&transfer.thread),
            // Commander
            Event::ThreadLaunched { .. }
            | Event::Machine(_)
            | Event::Placement(_)
            | Event::Config(_)
            | Event::Hub(_)
            | Event::Automation(_)
            | Event::Board(_)
            | Event::Captain(_)
            // Batches (H10)
            | Event::Swarm(_)
            | Event::Tool(_)
            | Event::Executor(_)
            | Event::Catalog(_)
            // Outbox and the decision queue
            | Event::Queue(_) => None,
        }
    }

    /// Whether this event belongs to a subject of the commander's own (machines, hubs and so on)
    /// rather than to a machine's projects and threads.
    pub fn is_commander_event(&self) -> bool {
        matches!(
            self,
            Event::Machine(_)
                | Event::Placement(_)
                | Event::Config(_)
                | Event::Hub(_)
                | Event::Automation(_)
                | Event::Board(_)
                | Event::Captain(_)
                // Batches (H10)
                | Event::Swarm(_)
                | Event::Tool(_)
                | Event::Executor(_)
                | Event::Catalog(_)
                // Outbox and the decision queue
                | Event::Queue(_)
                // Thread transfer (H9)
                | Event::Transfer(_)
        )
    }

    /// Whether the shell (sidebar) stream carries this event. Transcript detail stays out of it.
    pub fn in_shell(&self) -> bool {
        // Commander subjects reach clients on streams of their own (fleet, hub), not the shell. Of
        // the composer's, the sidebar sees model, variant, mode and slot waits.
        !matches!(
            self,
            Event::ItemUpserted { .. }
                | Event::ItemTextAppended { .. }
                | Event::ThreadUsage { .. }
                | Event::ItemsRemoved { .. }
                | Event::QueueAdded { .. }
                | Event::QueueUpdated { .. }
                | Event::QueueRemoved { .. }
                | Event::QueueWaiting { .. }
                | Event::QueueMoved { .. }
                | Event::QueueFailed { .. }
                | Event::ThreadSessionStarted { .. }
                // Threads across machines (A2)
                | Event::ThreadSessionBound { .. }
                | Event::ThreadFrozen { .. }
                | Event::ThreadThawed { .. }
                | Event::QueueReturned { .. }
                | Event::ItemWithdrawn { .. }
                | Event::DeliveryFailed { .. }
                | Event::DeliveryCleared { .. }
                | Event::DeliveryRetrying { .. }
                | Event::DeliveryDiscarded { .. }
        ) && !self.is_commander_event()
    }
}

/// An event as stored in the log.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EventRecord {
    pub seq: Seq,
    pub at: Millis,
    #[serde(flatten)]
    pub event: Event,
}
