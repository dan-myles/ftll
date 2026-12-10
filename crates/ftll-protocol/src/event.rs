//! What happened on the daemon, as appended to its event log. Every client view is a fold over
//! these, starting from a [`crate::ShellSnapshot`] or [`crate::ThreadSnapshot`].

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::ids::{ProjectId, RunId, Seq, ThreadId, TurnItemId};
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
    #[serde(rename = "thread.deleted")]
    ThreadDeleted { thread: ThreadId },
    // Approvals
    /// A thread started or stopped waiting on the user while running.
    #[serde(rename = "thread.status_changed")]
    ThreadStatusChanged { thread: ThreadId, status: ThreadStatus },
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
    #[serde(untagged)]
    Captain(crate::captain::Event),
    // Agent tools
    #[serde(untagged)]
    Tool(crate::tool::Event),
    // Executor
    #[serde(untagged)]
    Executor(crate::executor::Event),
    #[serde(untagged)]
    Catalog(crate::catalog::Event),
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
            // Commander
            Event::Machine(_)
            | Event::Placement(_)
            | Event::Config(_)
            | Event::Hub(_)
            | Event::Automation(_)
            | Event::Captain(_)
            | Event::Tool(_)
            | Event::Executor(_)
            | Event::Catalog(_) => None,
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
                | Event::Captain(_)
                | Event::Tool(_)
                | Event::Executor(_)
                | Event::Catalog(_)
        )
    }

    /// Whether the shell (sidebar) stream carries this event. Transcript detail stays out of it.
    pub fn in_shell(&self) -> bool {
        // Commander subjects reach clients on streams of their own (fleet, hub), not the shell.
        !matches!(self, Event::ItemUpserted { .. } | Event::ItemTextAppended { .. })
            && !self.is_commander_event()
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
