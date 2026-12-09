//! What happened on the daemon, as appended to its event log. Every client view is a fold over
//! these, starting from a [`crate::ShellSnapshot`] or [`crate::ThreadSnapshot`].

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::ids::{RunId, Seq, ThreadId, TurnItemId};
use crate::model::{Project, Run, RunOutcome, Thread, TurnItem};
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
        }
    }

    /// Whether the shell (sidebar) stream carries this event. Transcript detail stays out of it.
    pub fn in_shell(&self) -> bool {
        !matches!(self, Event::ItemUpserted { .. } | Event::ItemTextAppended { .. })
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
