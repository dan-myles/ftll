//! Thread transfer (H9): moving a thread to another machine (`docs/COMMANDER.md` §2.4).
//!
//! A client asks its commander `thread.move { thread, to }`. The commander runs the move as steps,
//! each a command to one satellite under a request id derived from the move's id, so a step sent
//! again (after a dropped link or a commander restart) is answered from the satellite's receipt
//! and runs once:
//!
//! 1. `transfer.freeze` on the source: the thread takes no more work there.
//! 2. `transfer.export` on the source: a manifest (the transcript, the agent's session as the
//!    harness exports it, message ids, attachments) and a git bundle of the thread's branch with
//!    its uncommitted edits as a commit on a hidden ref, both as blobs.
//! 3. The commander carries both blobs source → commander → destination on blob lanes.
//! 4. `transfer.import` on the destination: a worktree from the bundle with the edits restored, the
//!    transcript under the same [`ThreadId`] ([`crate::Event::ThreadImported`]), and the session
//!    imported, or a fresh one primed with a handoff brief when it can't be.
//! 5. The commander switches the thread's machine, and only then `transfer.release` on the
//!    source deletes its copy and removes its worktree.
//!
//! A move that fails before the switch rolls back: `transfer.abandon` deletes an imported copy on
//! the destination and `transfer.thaw` gives the source its thread back. The thread runs on one
//! machine at every point. The commander records each step as [`Event::Progress`], and clients
//! see each thread's latest move in [`crate::machine::Fleet::moves`].
//!
//! Wire names: `thread.move` for the client's command, `transfer.*` for the rest.

use serde::{Deserialize, Serialize};

use crate::Millis;
use crate::ids::{MachineId, ThreadId};
use crate::lane::BlobId;

/// The longest handoff brief given to an agent that starts fresh, in bytes.
pub const MAX_BRIEF: usize = 48 * 1024;
/// How long a move that ended stays in the fleet, so the thread can say how it went: a day.
pub const SHOWN_FOR: Millis = 24 * 60 * 60 * 1000;

/// Where a move stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// The source stops taking work for the thread.
    Freezing,
    /// The source writes the manifest and the bundle.
    Exporting,
    /// The blobs travel to the destination.
    Carrying,
    /// The destination makes the worktree, the transcript and the session.
    Importing,
    /// The commander points the thread at the destination.
    Switching,
    /// The source deletes its copy. The thread already runs on the destination.
    CleaningUp,
    Done,
    /// It stopped and was rolled back: the thread is where it was.
    Failed,
}

impl Step {
    /// The steps a move goes through, in order, before it is done.
    pub const ALL: [Step; 6] = [
        Step::Freezing,
        Step::Exporting,
        Step::Carrying,
        Step::Importing,
        Step::Switching,
        Step::CleaningUp,
    ];

    pub fn is_over(self) -> bool {
        matches!(self, Step::Done | Step::Failed)
    }

    /// Whether the thread runs on the destination from this step on.
    pub fn switched(self) -> bool {
        matches!(self, Step::CleaningUp | Step::Done)
    }

    /// 1-based position among [`Step::ALL`]; [`Step::ALL`]'s length once done.
    pub fn number(self) -> usize {
        Step::ALL
            .iter()
            .position(|s| *s == self)
            .map_or(Step::ALL.len(), |at| at + 1)
    }
}

/// How the agent on the destination knows the conversation so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Carried {
    /// The harness's own session, exported and imported whole.
    Session,
    /// A fresh session given a brief of the conversation, because the session couldn't be
    /// imported (another harness, or the import failed).
    Brief,
}

/// One move of one thread, as the commander keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Move {
    /// The move's id, the root of its steps' request ids.
    pub id: String,
    pub thread: ThreadId,
    pub from: MachineId,
    pub to: MachineId,
    pub step: Step,
    pub started_at: Millis,
    pub updated_at: Millis,
    /// Why it failed, for [`Step::Failed`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// How the session came across, once imported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carried: Option<Carried>,
    /// Why the session came as a brief, when it did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Transfer commands. Only `thread.move` comes from clients; the rest are the commander's own, to
/// its satellites, and a commander refuses them from a client.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "command")]
pub enum Command {
    /// Moves `thread` to machine `to`, which must hold a checkout of its project. Replies
    /// [`Reply::Moving`] once the move is recorded; it goes on in the background. Refused while
    /// a run goes unless `interrupt`, which stops it first, and while messages wait in the
    /// thread's queue.
    #[serde(rename = "thread.move")]
    Move {
        thread: ThreadId,
        to: MachineId,
        #[serde(default)]
        interrupt: bool,
    },
    /// Source: the thread takes no new work. Refused while a run goes (unless `interrupt`) or
    /// messages wait.
    #[serde(rename = "transfer.freeze")]
    Freeze {
        thread: ThreadId,
        transfer: String,
        to: MachineId,
        #[serde(default)]
        interrupt: bool,
    },
    /// Source: the manifest and bundle, as blobs. Replies [`Reply::Exported`].
    #[serde(rename = "transfer.export")]
    Export { thread: ThreadId, transfer: String },
    /// Destination: the thread from these blobs, which it already holds. Replies
    /// [`Reply::Imported`].
    #[serde(rename = "transfer.import")]
    Import {
        transfer: String,
        from: MachineId,
        manifest: BlobId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bundle: Option<BlobId>,
    },
    /// Source, after the switch: deletes its copy and removes its worktree.
    #[serde(rename = "transfer.release")]
    Release { thread: ThreadId, transfer: String },
    /// Source, rolling back: the thread takes work again.
    #[serde(rename = "transfer.thaw")]
    Thaw { thread: ThreadId, transfer: String },
    /// Destination, rolling back: deletes an imported copy the thread never switched to.
    #[serde(rename = "transfer.abandon")]
    Abandon { thread: ThreadId, transfer: String },
}

impl Command {
    /// Whether a client may send this, rather than only a commander to its satellites.
    pub fn from_clients(&self) -> bool {
        matches!(self, Command::Move { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "reply")]
pub enum Reply {
    #[serde(rename = "transfer.moving")]
    Moving { transfer: Move },
    #[serde(rename = "transfer.exported")]
    Exported {
        manifest: BlobId,
        manifest_size: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bundle: Option<BlobId>,
        #[serde(default)]
        bundle_size: u64,
    },
    #[serde(rename = "transfer.imported")]
    Imported {
        carried: Carried,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        note: Option<String>,
    },
}

/// What the commander's log records about moves.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event")]
pub enum Event {
    /// A move started, took a step, finished or failed: `transfer` is its whole new state.
    #[serde(rename = "transfer.progress")]
    Progress { transfer: Move },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moves_ride_the_top_level_command_reply_and_event() {
        let command = crate::Command::Transfer(Command::Move {
            thread: "t1".into(),
            to: "studio".into(),
            interrupt: false,
        });
        let wire = serde_json::to_value(&command).unwrap();
        assert_eq!(wire["command"], "thread.move");
        assert_eq!(serde_json::from_value::<crate::Command>(wire).unwrap(), command);
        assert_eq!(command.target(), crate::placement::Target::Commander);
        assert!(!command.is_machine_command());

        let transfer = Move {
            id: "mv_1".into(),
            thread: "t1".into(),
            from: "laptop".into(),
            to: "studio".into(),
            step: Step::Carrying,
            started_at: 1,
            updated_at: 2,
            error: None,
            carried: None,
            note: None,
        };
        let reply = crate::Reply::Transfer(Reply::Moving {
            transfer: transfer.clone(),
        });
        let wire = serde_json::to_value(&reply).unwrap();
        assert_eq!(wire["reply"], "transfer.moving");
        assert_eq!(serde_json::from_value::<crate::Reply>(wire).unwrap(), reply);

        let event = crate::Event::Transfer(Event::Progress { transfer });
        let wire = serde_json::to_value(&event).unwrap();
        assert_eq!(wire["event"], "transfer.progress");
        assert_eq!(serde_json::from_value::<crate::Event>(wire).unwrap(), event);
        assert!(event.is_commander_event() && !event.in_shell());
        assert_eq!(event.thread().map(ThreadId::as_str), Some("t1"));
        assert_eq!(Step::Carrying.number(), 3);
        assert_eq!(Step::Done.number(), 6);
    }
}
