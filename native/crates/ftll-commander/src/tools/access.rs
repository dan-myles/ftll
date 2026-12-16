//! What an agent's tool call may touch: the calling thread's permissions, never more.
//!
//! | Need | Allowed on |
//! | --- | --- |
//! | [`Need::Read`] (`read`, `wait`, and messaging with `send`) | the caller itself, and any thread of the caller's project |
//! | [`Need::Operate`] (`steer`, `interrupt`, `organize`, git, files, terminals) | the caller itself and the threads it launched |
//! | launching | the caller's own project |
//!
//! Cross-project calls need a project manager's role, which arrives with the hub (H1); until then
//! there is none. The thread an agent names is checked against the caller the link gave, so a
//! forged `thread` argument reaches nothing the caller couldn't reach anyway.

use ftll_protocol::tool::ToolResult;
use ftll_protocol::{MachineId, ProjectId, Thread, ThreadId};
use rusqlite::OptionalExtension;

use super::Caller;
use crate::core::Core;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    Read,
    Operate,
}

/// A thread a call may use, as the mirror holding it has it.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub thread: Thread,
    pub machine: MachineId,
    /// The caller launched it.
    pub child: bool,
}

/// The same refusal for a thread that doesn't exist and one the caller may not see, so a call
/// can't probe for other projects' threads.
fn unknown(thread: &ThreadId) -> ToolResult {
    ToolResult::error(format!(
        "There is no thread {thread} you can use. Threads you launched are in the thread tool's `list`."
    ))
}

/// `thread` if `caller` may use it for `need`.
pub fn target(core: &Core, caller: &Caller, thread: &ThreadId, need: Need) -> Result<Target, ToolResult> {
    let found = core.thread_log(thread).and_then(|log| {
        let machine = core.machine_of(log)?.clone();
        let thread = core.mirror_store(log)?.thread(thread).ok().flatten()?;
        Some((thread, machine))
    });
    let Some((found, machine)) = found else {
        return Err(unknown(thread));
    };
    let child = parent(core, thread)
        .map_err(|error| ToolResult::error(format!("FTLL's construct failed: {error}")))?
        .as_ref()
        == Some(caller.id());
    let allowed = match need {
        // The Chief of Staff (C1): its own sessions read every thread.
        Need::Read => {
            child
                || found.id == *caller.id()
                || found.project == *caller.project()
                || crate::chief::is_chief(core.conn(), caller.id()).unwrap_or(false)
        }
        Need::Operate => child || found.id == *caller.id(),
    };
    if !allowed {
        tracing::info!(caller = %caller.id(), %thread, ?need, "a tool call was refused a thread");
        return Err(match need {
            Need::Operate if found.project == *caller.project() => ToolResult::error(format!(
                "You can only change threads you launched (and your own), and you didn't launch {thread}. You can \
                 still message it with `send`."
            )),
            _ => unknown(thread),
        });
    }
    Ok(Target {
        thread: found,
        machine,
        child,
    })
}

/// Where a caller may launch: its own project. `asked` is the project the agent named, if any.
pub fn launch_project(caller: &Caller, asked: Option<&ProjectId>) -> Result<ProjectId, ToolResult> {
    match asked {
        None => Ok(caller.project().clone()),
        Some(asked) if asked == caller.project() => Ok(asked.clone()),
        Some(asked) => Err(ToolResult::error(format!(
            "You can only launch threads in your own project ({}), not {asked}.",
            caller.project()
        ))),
    }
}

/// The thread that launched `thread`, if an agent did.
pub fn parent(core: &Core, thread: &ThreadId) -> crate::Result<Option<ThreadId>> {
    Ok(core
        .conn()
        .query_row(
            "SELECT parent FROM tool_children WHERE thread = ?1",
            [thread.as_str()],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .map(ThreadId))
}
