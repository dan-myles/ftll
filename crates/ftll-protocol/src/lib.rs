//! The contract between FTLL clients (desktop, web, mobile) and the machines they drive.
//!
//! Messages are JSON payloads in the frames of a link ([`link`]): in memory, over TCP, or over an
//! SSH session's stdio. Nothing here may assume the client and the machine share a filesystem.
//!
//! - [`link`]: the link framing, its handshake and roles.
//! - [`lane`]: bulk byte streams beside a link's control traffic, and blob ids.
//! - [`rpc`]: what a client asks for and what comes back: requests, errors, stream items.
//! - [`model`]: what the daemon owns: projects, threads, runs and turn items.
//! - [`command`]: what a client asks the daemon to do, and the replies.
//! - [`event`]: what happened, as appended to the daemon's event log.
//! - [`shell`]: the sidebar stream: every project and thread, as a snapshot then events.
//! - [`thread`]: one thread's stream: its runs and turn items, as a snapshot then events.
//! - [`sidebar`]: where threads and projects sit in the sidebar, and thread search.
//! - [`git`]: where a thread works, its git status, branches, worktrees and diffs.
//! - [`terminal`]: integrated terminals: their ids, sizes and the frames on their lanes.
//! - The commander's subjects, one module each: [`machine`] (the registry and the satellite
//!   uplink), [`placement`], [`config`] (loadouts), [`executor`], [`catalog`] (MCP servers into Executor), [`hub`],
//!   [`automation`], [`captain`], [`settings`] (the schema and the commander's values),
//!   [`provider`] (providers and accounts on one machine). Each has its own
//!   `Command` and `Event`, wrapped by [`Command`] and [`Event`].
//! - [`setup`]: onboarding: its progress, the agent check, and importing agent setups.
//! - [`tool`]: FTLL's agent tools: a call on its way from a satellite to the commander, and the
//!   questions agents ask the user.
//!
//! Events carry a [`Seq`] from the daemon's log, so a client that reconnects asks for everything
//! after the last one it saw instead of starting over.

pub mod automation;
pub mod captain;
pub mod catalog;
pub mod command;
pub mod config;
pub mod event;
pub mod executor;
pub mod git;
pub mod hub;
pub mod ids;
pub mod lane;
pub mod link;
pub mod machine;
pub mod model;
pub mod placement;
// Settings and providers
pub mod provider;
pub mod rpc;
pub mod settings;
pub mod setup;
pub mod shell;
pub mod sidebar;
pub mod terminal;
pub mod thread;
pub mod tool;

pub use command::{Command, Reply};
pub use event::{Event, EventRecord};
pub use git::{Diff, DiffFile, DiffKind, GitStatus, ThreadPr, Workspace, WorkspaceChoice};
pub use ids::{ApprovalId, LogId, MachineId, ProjectId, RequestId, RunId, Seq, ThreadId, TurnItemId};
pub use model::{
    Answers, ApprovalDecision, ApprovalKind, FilePatch, ImagePart, ItemStatus, PermissionGrant, Project,
    ProjectTrust, Question, QuestionOption, Run, RunOutcome, RunStatus, RuntimeMode, Thread, ThreadStatus,
    Todo, TodoStatus, TokenUsage, TurnItem, TurnItemBody,
};
pub use placement::{Checkout, Delivery};
pub use rpc::{ClientRequest, ErrorCode, Notification, Request, RpcError, StreamItem};
pub use shell::ShellSnapshot;
pub use sidebar::{Abilities, Placement, ProjectSidebar, SearchHit, Shelf, ThreadSidebar, TitleSource};
pub use thread::ThreadSnapshot;

use serde::{Deserialize, Serialize};

/// Bumped on any change old clients or daemons would misread. 2: commands, the event log, and the
/// shell and thread streams. 3: `run.interrupt` names the run it stops.
/// 4: thread statuses, shelves, search and thread management. 6: todo, subagent, compaction and
/// usage items; item times and parents (5 is taken by another branch). 7: clients and satellites
/// talk over `ftll-link` (framing `FTLL-LINK/1`) instead of JSON lines; blobs travel on lanes.
/// 8: git: thread workspaces, `git.*` commands and git status on thread streams.
/// 9: the commander: satellites register and stream their log to it (`subscribe_log`), thread
/// snapshots name their log, and commands and events gain a variant per commander subject.
/// 10: trust: credentials in `Hello.auth`, `device.*` commands and replies, and
/// `ErrorCode::Forbidden` for a request outside a device's scopes.
/// 11: routing through the commander: request delivery, `Unreachable`, `Queued`, logical projects
/// with checkouts, threads naming their machine, `subscribe_live`.
/// 14: agent tools: `hub.tool_call` on the uplink, `Reply::ToolResult`, and the `tool.*` questions
/// agents ask the user (12 and 13 are taken by other branches).
/// 15: terminals: `terminal_*` requests, their replies, and terminal lanes.
/// 16: runtime modes and grants, questions, project trust, and threads waiting on the user.
/// 17: loadouts: `config.*` commands, replies and events, `config.apply` to satellites, and the
/// `config.blob` uplink.
/// 18: unused (once held for the executor, E1, which landed after 19).
/// 19: git actions and pull requests: `git.message`, `git.action`, `git.forge`, `git.pr_*`,
/// `Thread::pr` with the `thread.pr_*` events, and `WorkspaceChoice::PullRequest`.
/// 20: Executor and the MCP catalog: `executor.*` and `catalog.*` commands, replies and events,
/// the `executor.mcp` uplink and its reply, and the `executor` MCP transport.
/// 22: the Fleet UI: `subscribe_fleet` and `StreamItem::Fleet`, `machine.rename` with
/// `machine.renamed`, and backend health on the uplink (21 is the composer's).
/// 23: a mirror whose machine's history went backwards: `SubscribeLog.at`, `Machine::diverged`,
/// the `machine.diverged` and `machine.remirrored` events, and `machine.remirror`.
/// 25: the project hub: `hub.*` commands and events, `subscribe_hub` and `StreamItem::Hub`, and
/// the `hub.context` uplink with its reply (24 is onboarding's).
/// 26: onboarding: `setup.*` commands and replies (24 was held for it; it landed after 25).
/// 27: settings and providers: `settings.*` and `provider.*` commands and replies, and
/// `Bundle::settings`.
pub const PROTOCOL_VERSION: u32 = 27;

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
