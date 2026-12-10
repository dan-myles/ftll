//! FTLL's agent tools, run on the commander. See `docs/COMMANDER.md` §3.7.
//!
//! An agent calls a tool of the `ftll` MCP server its satellite hosts (`ftll-mcp`); the satellite
//! resolves the calling thread from OpenCode's session and forwards the call up its link
//! ([`ftll_protocol::machine::Uplink::ToolCall`]). Here:
//!
//! 1. **The caller comes from the link.** The thread named as the caller must be in the mirror of
//!    the satellite whose link carried the call; a satellite can't act for another machine's
//!    threads, and arguments never name the caller ([`Caller`]).
//! 2. **A request id runs once.** A call resent after an uplink drop joins the attempt still
//!    running, or gets the result kept for it ([`Tools::call`]). Tools that change something make
//!    every command they route under an id derived from the call's, so the satellite's receipts
//!    absorb a rerun after a commander crash too.
//! 3. **The thread's permissions apply** ([`access`]): a thread reads threads of its own project,
//!    and acts only on the threads it launched.
//!
//! - [`thread`]: `ftll_thread` (launch, list, read, wait, send).
//! - [`machines`]: the `ftll_machines` tool.
//! - [`ask`]: `ask_user`, and the `tool.questions` and `tool.answer` commands that answer it.
//!
//! A unit with a tool of its own implements [`Handler`] in its module and adds it to the
//! [`Registry`] (`Registry::add`); nothing here matches on tool names. Its spec goes in `ftll-mcp`,
//! which the satellite lists.

pub mod access;
pub mod ask;
pub mod machines;
pub mod thread;

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use ftll_protocol::tool::{ToolCall, ToolResult};
use ftll_protocol::{MachineId, Millis, ProjectId, RequestId, Thread, ThreadId};
use ftll_store::Subject;
use rusqlite::{OptionalExtension, params};
use tokio::sync::watch;

use crate::Commander;
use crate::core::Core;

/// The tools' tables, migrated after the commander's own. A step on main never changes.
pub const TOOLS: Subject = Subject {
    name: "tools",
    steps: &[
        // 1: what agents' tool calls returned, by request id (calls that changed something, kept
        // for a week); the machine each launch was placed on, chosen once; the threads agents
        // launched, with the run they last started there; and the questions agents asked the
        // user, a projection of the `tool.asked` and `tool.answered` events.
        "
    CREATE TABLE tool_calls (
        request TEXT PRIMARY KEY,
        caller TEXT NOT NULL,
        tool TEXT NOT NULL,
        result TEXT NOT NULL,
        at INTEGER NOT NULL
    );
    CREATE INDEX tool_calls_by_age ON tool_calls (at);
    CREATE TABLE tool_launches (request TEXT PRIMARY KEY, machine TEXT NOT NULL, at INTEGER NOT NULL);
    CREATE INDEX tool_launches_by_age ON tool_launches (at);
    CREATE TABLE tool_children (
        thread TEXT PRIMARY KEY,
        parent TEXT NOT NULL,
        project TEXT NOT NULL,
        machine TEXT NOT NULL,
        request TEXT NOT NULL,
        run TEXT,
        at INTEGER NOT NULL
    );
    CREATE INDEX tool_children_by_parent ON tool_children (parent, at);
    CREATE TABLE questions (
        id TEXT PRIMARY KEY,
        thread TEXT NOT NULL,
        answered INTEGER NOT NULL DEFAULT 0,
        json TEXT NOT NULL
    );
    CREATE INDEX questions_waiting ON questions (answered, id);
    ",
        // 2 (S3): the follow-up an agent queued for a child whose machine was offline, by its
        // outbox request id, so `wait` waits for it rather than for the run before it.
        "
    ALTER TABLE tool_children ADD COLUMN pending TEXT;
    CREATE INDEX tool_children_pending ON tool_children (pending) WHERE pending IS NOT NULL;
    ",
    ],
    legacy: &[],
};

/// How long a caller that isn't in its satellite's mirror yet is waited for.
const MIRROR_WAIT: Duration = Duration::from_secs(5);
/// How long a call's result and its launch's placement are kept for resends: far longer than any
/// satellite resends for.
pub const KEEP: Millis = 7 * 24 * 60 * 60 * 1000;

/// The thread whose agent called, as its satellite's link and the mirror say.
#[derive(Debug, Clone, PartialEq)]
pub struct Caller {
    pub thread: Thread,
    pub machine: MachineId,
}

impl Caller {
    pub fn id(&self) -> &ThreadId {
        &self.thread.id
    }

    pub fn project(&self) -> &ProjectId {
        &self.thread.project
    }
}

/// One call being run.
pub struct Ctx {
    pub commander: Arc<Commander>,
    pub caller: Caller,
    /// The call's request id; commands a tool routes go under ids derived from it ([`Ctx::derived`]).
    pub request: RequestId,
}

impl Ctx {
    /// The id of the `step`th command this call routes: the same on every rerun of the call.
    pub fn derived(&self, step: &str) -> RequestId {
        RequestId(format!("{}/{step}", self.request))
    }
}

/// What a tool did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    pub result: ToolResult,
    /// Keep the result for the request id: the call changed something, so a resend must get this
    /// answer rather than run again. Reads and failures nothing came of are run again instead.
    pub keep: bool,
}

impl Done {
    /// A result to keep.
    pub fn kept(result: ToolResult) -> Self {
        Self { result, keep: true }
    }

    /// A result to run again for on a resend.
    pub fn fresh(result: ToolResult) -> Self {
        Self { result, keep: false }
    }
}

impl From<ToolResult> for Done {
    fn from(result: ToolResult) -> Self {
        Done::fresh(result)
    }
}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// One tool the commander runs.
pub trait Handler: Send + Sync + 'static {
    /// Its name in the `ftll` server, as its `ftll_mcp::ToolSpec` has it.
    fn name(&self) -> &'static str;

    fn run<'a>(&'a self, ctx: &'a Ctx, arguments: serde_json::Value) -> BoxFuture<'a, Done>;
}

/// The tools the commander runs, by name.
#[derive(Clone, Default)]
pub struct Registry {
    handlers: HashMap<&'static str, Arc<dyn Handler>>,
}

impl Registry {
    /// Every tool `ftll-mcp` defines.
    pub fn with_defaults() -> Self {
        let mut registry = Self::default();
        registry
            .add(Arc::new(thread::ThreadTool))
            .add(Arc::new(machines::MachinesTool))
            .add(Arc::new(ask::AskTool))
            // Outbox and the decision queue, and automations: `project_hub`, one tool for
            // `notify_user` and the follow-up timers.
            .add(Arc::new(crate::hub::outbox::HubTool))
            // Memory (H2)
            .add(Arc::new(crate::hub::memory::tool::MemoryTool));
        registry
    }

    /// Adds `handler`. A second tool of the same name is a bug in whoever added it.
    pub fn add(&mut self, handler: Arc<dyn Handler>) -> &mut Self {
        let name = handler.name();
        assert!(
            self.handlers.insert(name, handler).is_none(),
            "two tools are named {name}"
        );
        self
    }

    pub fn get(&self, name: &str) -> Option<&Arc<dyn Handler>> {
        self.handlers.get(name)
    }
}

/// The tools' live state beside the core: the registry, the calls running now, and a signal
/// bumped whenever a question is answered.
pub struct Tools {
    registry: std::sync::RwLock<Registry>,
    running: Mutex<HashMap<RequestId, watch::Receiver<Option<ToolResult>>>>,
    pub(crate) answers: watch::Sender<u64>,
}

impl Default for Tools {
    fn default() -> Self {
        Self::new(Registry::with_defaults())
    }
}

/// Takes a running call's slot until dropped, finished or not, so a call that panics or is
/// dropped never leaves its resends waiting.
struct Running<'a> {
    tools: &'a Tools,
    request: RequestId,
    result: watch::Sender<Option<ToolResult>>,
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.tools
            .running
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.request);
        // A resend still waiting retries from the start: its receipt, or a run of its own.
        if self.result.borrow().is_none() {
            self.result.send_replace(Some(ToolResult::error(
                "FTLL stopped this call before it finished. Call again.",
            )));
        }
    }
}

impl Tools {
    /// Adds a tool to those this commander runs, from now on: how a unit (or a test) brings its
    /// own. A second tool of the same name is a bug in whoever added it.
    pub fn add(&self, handler: Arc<dyn Handler>) {
        self.registry
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .add(handler);
    }

    pub fn new(registry: Registry) -> Self {
        Self {
            registry: std::sync::RwLock::new(registry),
            running: Mutex::default(),
            answers: watch::channel(0).0,
        }
    }

    /// Runs an agent's `call`, which came on `machine`'s link. A request id runs once: a resend
    /// joins the call still running, or gets the result kept for it.
    pub async fn call(commander: &Arc<Commander>, machine: &MachineId, call: ToolCall) -> ToolResult {
        let tools = commander.tools();
        let request = call.request.clone();
        match kept(commander, &request).await {
            Ok(Some(result)) => return result,
            Ok(None) => {}
            Err(result) => return result,
        }
        let taken = {
            let mut running = tools.running.lock().unwrap_or_else(PoisonError::into_inner);
            match running.get(&request) {
                Some(waiting) => Err(waiting.clone()),
                None => {
                    let (sender, receiver) = watch::channel(None);
                    running.insert(request.clone(), receiver);
                    Ok(Running {
                        tools,
                        request: request.clone(),
                        result: sender,
                    })
                }
            }
        };
        let slot = match taken {
            Ok(slot) => slot,
            Err(waiting) => return joined(waiting).await,
        };
        // An attempt that finished between the first look and taking the slot kept its result
        // before it let the slot go, so it is found now.
        let done = match kept(commander, &request).await {
            Ok(Some(result)) => Done::fresh(result),
            Ok(None) => Self::run(commander, machine, call.clone()).await,
            Err(result) => Done::fresh(result),
        };
        if done.keep {
            let (caller, tool, result) = (call.caller.clone(), call.tool.clone(), done.result.clone());
            let stored = commander
                .with(move |inner| keep(&inner.core, &request, &caller, &tool, &result, ftll_store::now()))
                .await;
            if let Err(error) = stored {
                tracing::error!(%error, "could not keep a tool call's result; a resend runs it again");
            }
        }
        slot.result.send_replace(Some(done.result.clone()));
        drop(slot);
        done.result
    }

    async fn run(commander: &Arc<Commander>, machine: &MachineId, call: ToolCall) -> Done {
        let tools = commander.tools();
        let handler = tools
            .registry
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&call.tool)
            .cloned();
        let Some(handler) = handler else {
            return Done::fresh(ToolResult::error(format!(
                "FTLL's commander has no tool {}. It may be older than this machine.",
                call.tool
            )));
        };
        let caller = match caller(commander, machine, &call.caller).await {
            Ok(caller) => caller,
            Err(result) => return Done::fresh(result),
        };
        let ctx = Ctx {
            commander: commander.clone(),
            caller,
            request: call.request,
        };
        handler.run(&ctx, call.arguments).await
    }
}

/// Waits for the attempt running under the same request id.
async fn joined(mut waiting: watch::Receiver<Option<ToolResult>>) -> ToolResult {
    match waiting.wait_for(Option::is_some).await {
        Ok(result) => result.clone().unwrap_or_else(|| internal("no result")),
        Err(_) => ToolResult::error("FTLL stopped this call before it finished. Call again."),
    }
}

fn internal(error: impl std::fmt::Display) -> ToolResult {
    ToolResult::error(format!("FTLL's commander failed: {error}"))
}

/// The result kept for `request`, if any.
fn receipt(core: &Core, request: &RequestId) -> crate::Result<Option<ToolResult>> {
    let stored: Option<String> = core
        .conn()
        .query_row(
            "SELECT result FROM tool_calls WHERE request = ?1",
            [request.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    Ok(stored.map(|json| serde_json::from_str(&json)).transpose()?)
}

/// The result kept for `request`, or an error result when it can't be read.
async fn kept(commander: &Commander, request: &RequestId) -> Result<Option<ToolResult>, ToolResult> {
    let request = request.clone();
    commander
        .read(move |core| receipt(core, &request))
        .await
        .map_err(internal)
}

fn keep(
    core: &Core,
    request: &RequestId,
    caller: &ThreadId,
    tool: &str,
    result: &ToolResult,
    now: Millis,
) -> crate::Result<()> {
    core.conn().execute(
        "INSERT OR IGNORE INTO tool_calls (request, caller, tool, result, at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            request.as_str(),
            caller.as_str(),
            tool,
            serde_json::to_string(result)?,
            now
        ],
    )?;
    core.conn()
        .execute("DELETE FROM tool_calls WHERE at < ?1", [now - KEEP])?;
    core.conn()
        .execute("DELETE FROM tool_launches WHERE at < ?1", [now - KEEP])?;
    Ok(())
}

/// `thread` as a caller, if the mirror of `machine`'s log holds it. A thread only just made may
/// not be mirrored yet, so it is waited for, briefly.
pub(crate) async fn caller(
    commander: &Arc<Commander>,
    machine: &MachineId,
    thread: &ThreadId,
) -> Result<Caller, ToolResult> {
    let deadline = Instant::now() + MIRROR_WAIT;
    let mut ingests = commander.ingests();
    loop {
        let (id, on) = (thread.clone(), machine.clone());
        let found = commander
            .read(move |core| {
                let log = core.thread_log(&id)?.clone();
                let owner = core.machine_of(&log)?.clone();
                let thread = core.mirror_store(&log)?.thread(&id).ok().flatten()?;
                Some((owner, thread, on))
            })
            .await;
        match found {
            Some((owner, thread, on)) if owner == on => {
                return Ok(Caller {
                    thread,
                    machine: owner,
                });
            }
            Some((owner, ..)) => {
                tracing::warn!(%machine, %owner, caller = %thread, "a satellite called a tool for another machine's thread");
                return Err(ToolResult::error(
                    "FTLL refused this call: the calling thread runs on another machine.",
                ));
            }
            None if Instant::now() >= deadline => {
                return Err(ToolResult::error(
                    "FTLL's commander doesn't know the calling thread yet. Retry in a moment.",
                ));
            }
            None => {
                let _ = tokio::time::timeout_at(deadline.into(), ingests.changed()).await;
            }
        }
    }
}
