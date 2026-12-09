//! The contract between FTLL clients (desktop, web, mobile) and `ftlld`, the daemon that runs on
//! every machine.
//!
//! Every message is one JSON object per line. The same messages travel over a local socket, an SSH
//! tunnel or a peer-to-peer link, so nothing here may assume the client and daemon share a
//! filesystem.
//!
//! - [`rpc`]: connection framing: handshake, requests, responses, errors, stream items.
//! - [`model`]: what the daemon owns: projects, threads, runs and turn items.
//! - [`command`]: what a client asks the daemon to do, and the replies.
//! - [`event`]: what happened, as appended to the daemon's event log.
//! - [`shell`]: the sidebar stream: every project and thread, as a snapshot then events.
//! - [`thread`]: one thread's stream: its runs and turn items, as a snapshot then events.
//! - [`sidebar`]: where threads and projects sit in the sidebar, and thread search.
//!
//! Events carry a [`Seq`] from the daemon's log, so a client that reconnects asks for everything
//! after the last one it saw instead of starting over.

pub mod command;
pub mod event;
pub mod ids;
pub mod lane;
pub mod link;
pub mod model;
pub mod rpc;
pub mod shell;
pub mod sidebar;
pub mod thread;

pub use command::{Command, Reply};
pub use event::{Event, EventRecord};
pub use ids::{ApprovalId, LogId, MachineId, ProjectId, RequestId, RunId, Seq, ThreadId, TurnItemId};
pub use model::{
    ApprovalDecision, FilePatch, ImagePart, ItemStatus, Project, Run, RunOutcome, RunStatus, Thread,
    ThreadStatus, Todo, TodoStatus, TokenUsage, TurnItem, TurnItemBody,
};
pub use rpc::{ClientMessage, DaemonMessage, ErrorCode, Request, RpcError, StreamItem};
pub use shell::ShellSnapshot;
pub use sidebar::{Abilities, Placement, ProjectSidebar, SearchHit, Shelf, ThreadSidebar, TitleSource};
pub use thread::ThreadSnapshot;

use serde::{Deserialize, Serialize};

/// Bumped on any change old clients or daemons would misread. 2: commands, the event log, and the
/// shell and thread streams. 3: `run.interrupt` names the run it stops.
/// 4: thread statuses, shelves, search and thread management. 6: todo, subagent, compaction and
/// usage items; item times and parents (5 is taken by another branch).
pub const PROTOCOL_VERSION: u32 = 6;

/// Encodes one message as a single line, newline included.
pub fn encode<T: Serialize>(message: &T) -> serde_json::Result<String> {
    let mut line = serde_json::to_string(message)?;
    line.push('\n');
    Ok(line)
}

/// Decodes one line produced by [`encode`].
pub fn decode<'a, T: Deserialize<'a>>(line: &'a str) -> serde_json::Result<T> {
    serde_json::from_str(line.trim_end())
}

/// Milliseconds since the Unix epoch, the only clock on the wire.
pub type Millis = i64;
