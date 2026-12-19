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
//! - [`thread`]: `ftll_thread` (launch, delegate, list, search, read, wait, send, organize, and
//!   the app's other thread actions).
//! - [`machines`]: the `ftll_machine` tool.
//! - [`ask`]: `ask_user`, and the `tool.questions` and `tool.answer` commands that answer it.
//! - MCP for everything (M1): [`agent`] (who calls, and the one check for every command an
//!   action sends), [`talk`] (agents messaging each other: attribution, hops, rate, mailboxes),
//!   [`output`] (structured results), [`fleet`] and [`terminal`] (the rest of FTLL as tools).
//!   Agents outside FTLL call the same tools through [`Tools::call_outside`]: `tool.call` from a
//!   paired device, or the commander's `/mcp` ([`outside`]).
//!
//! A unit with a tool of its own implements [`Handler`] (thread agents only) or
//! [`agent::AgentTool`] (any agent) in its module and adds it to the [`Registry`]
//! (`Registry::add`, `Registry::add_agent`); nothing here matches on tool names. Its spec goes in
//! `ftll-mcp`, which the satellite lists.

pub mod access;
// Build hosts and device mirrors (F1)
pub mod devices;
// MCP for everything
pub mod agent;
pub mod ask;
pub mod fleet;
pub mod machines;
pub mod output;
pub mod outside;
pub mod talk;
pub mod terminal;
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
        // 3 (M1): agents talking to each other. A launched thread's hop; what each waiter's last
        // launch or send started, with the output schema its result must match; who messaged
        // whom, for per-pair limits and replies; outside agents' mailboxes and how far each read.
        "
    ALTER TABLE tool_children ADD COLUMN hop INTEGER NOT NULL DEFAULT 1;
    CREATE TABLE agent_waits (
        waiter TEXT NOT NULL,
        thread TEXT NOT NULL,
        run TEXT,
        pending TEXT,
        schema TEXT,
        at INTEGER NOT NULL,
        PRIMARY KEY (waiter, thread)
    );
    CREATE INDEX agent_waits_pending ON agent_waits (pending) WHERE pending IS NOT NULL;
    CREATE INDEX agent_waits_by_age ON agent_waits (at);
    CREATE TABLE agent_messages (sender TEXT NOT NULL, target TEXT NOT NULL, at INTEGER NOT NULL);
    CREATE INDEX agent_messages_by_pair ON agent_messages (sender, target, at);
    CREATE INDEX agent_messages_by_age ON agent_messages (at);
    CREATE TABLE agent_mail (
        seq INTEGER PRIMARY KEY AUTOINCREMENT,
        agent TEXT NOT NULL,
        request TEXT NOT NULL UNIQUE,
        sender TEXT NOT NULL,
        title TEXT,
        text TEXT NOT NULL,
        hop INTEGER NOT NULL,
        at INTEGER NOT NULL
    );
    CREATE INDEX agent_mail_by_agent ON agent_mail (agent, seq);
    CREATE TABLE agent_read (agent TEXT PRIMARY KEY, seq INTEGER NOT NULL);
    ",
        // 4: which turn is waiting on the user. Unanswered questions can outlive their turn.
        "
    ALTER TABLE questions ADD COLUMN run TEXT;
    CREATE INDEX questions_by_run ON questions (thread, run) WHERE answered = 0;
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
    /// The run the satellite resolved along with the session, when the caller has one.
    pub run: Option<ftll_protocol::RunId>,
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
    // Artifacts (H5)
    /// The file the caller's satellite uploaded for this call, if it did.
    pub upload: Option<ftll_protocol::tool::Upload>,
    // Issues agents file (I1)
    /// The caller's checkout, as its satellite read it for this call.
    pub checkout: Option<ftll_protocol::feedback::Checkout>,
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

    /// A failure on FTLL's side, run again on a resend.
    pub fn failed(error: impl std::fmt::Display) -> Self {
        Self::fresh(failure(error))
    }

    /// A call refused as it stands, with the reason the agent reads.
    pub fn refused(text: impl Into<String>) -> Self {
        Self::fresh(ToolResult::error(text.into()))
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
    // MCP for everything
    agents: HashMap<&'static str, Arc<dyn agent::AgentTool>>,
}

impl Registry {
    /// Every tool `ftll-mcp` defines.
    pub fn with_defaults() -> Self {
        let mut registry = Self::default();
        // MCP for everything: the tools any agent may call, in a thread or outside FTLL.
        registry
            .add_agent(Arc::new(thread::ThreadTool))
            .add_agent(Arc::new(machines::MachinesTool::NEW))
            .add_agent(Arc::new(machines::MachinesTool::OLD))
            .add_agent(Arc::new(terminal::TerminalTool))
            .add_agent(Arc::new(talk::InboxTool));
        for tool in fleet::FleetTool::ALL {
            registry.add_agent(Arc::new(tool));
        }
        registry
            .add(Arc::new(ask::AskTool))
            .add(Arc::new(ask::private::RequestSecret))
            // Outbox and the decision queue, and automations: `project_hub`, one tool for
            // `notify_user` and the follow-up timers.
            .add(Arc::new(crate::hub::outbox::HubTool))
            // Memory (H2)
            .add(Arc::new(crate::hub::memory::tool::MemoryTool))
            // Board: `project_board`.
            .add(Arc::new(crate::hub::board::tool::BoardTool))
            // Agents' visuals (V1)
            .add(Arc::new(crate::visual::VisualTool))
            // Artifacts (H5)
            .add(Arc::new(crate::hub::artifact::tool::ArtifactTool))
            // Named swarms (H7): `captain_drive`.
            .add(Arc::new(crate::captain::drive::tool::DriveTool))
            // Builds (F2): `ftll_build`.
            .add(Arc::new(crate::build::tool::BuildTool))
            .add(Arc::new(crate::secrets::tool::SecretTool))
            // Build hosts and device mirrors (F1)
            .add(Arc::new(devices::DeviceTool))
            // Issues agents file (I1): `ftll_issue`.
            .add(Arc::new(crate::feedback::tool::IssueTool))
            // The Chief of Staff (C1): `ftll_chief`.
            .add(Arc::new(crate::chief::tool::ChiefTool))
            // The generative canvas (G1)
            .add(Arc::new(crate::canvas::tool::CanvasTool))
            .add_agent(Arc::new(crate::chief::idea::Tool));
        registry
    }

    /// Adds `handler`. A second tool of the same name is a bug in whoever added it.
    pub fn add(&mut self, handler: Arc<dyn Handler>) -> &mut Self {
        let name = handler.name();
        assert!(
            !self.agents.contains_key(name) && self.handlers.insert(name, handler).is_none(),
            "two tools are named {name}"
        );
        self
    }

    /// Adds a tool any agent may call, in a thread or outside FTLL.
    pub fn add_agent(&mut self, tool: Arc<dyn agent::AgentTool>) -> &mut Self {
        let name = tool.name();
        assert!(
            !self.handlers.contains_key(name) && self.agents.insert(name, tool).is_none(),
            "two tools are named {name}"
        );
        self
    }

    pub fn get(&self, name: &str) -> Option<&Arc<dyn Handler>> {
        self.handlers.get(name)
    }

    pub fn get_agent(&self, name: &str) -> Option<&Arc<dyn agent::AgentTool>> {
        self.agents.get(name)
    }
}

/// The tools' live state beside the core: the registry, the calls running now, and a signal
/// bumped whenever a question is answered.
pub struct Tools {
    registry: std::sync::RwLock<Registry>,
    running: Mutex<HashMap<RequestId, watch::Receiver<Option<ToolResult>>>>,
    pub(crate) answers: watch::Sender<u64>,
    // MCP for everything
    /// Bumped whenever an outside agent's mailbox gets a message.
    pub(crate) mail: watch::Sender<u64>,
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
            mail: watch::channel(0).0,
        }
    }

    /// Runs an agent's `call`, which came on `machine`'s link. A request id runs once: a resend
    /// joins the call still running, or gets the result kept for it.
    pub async fn call(commander: &Arc<Commander>, machine: &MachineId, call: ToolCall) -> ToolResult {
        // Join retries only within the same authenticated caller. Receipts are checked before
        // the handler runs, including on an uplink trying to replay another thread's call.
        let mut call = call;
        if matches!(call.tool.as_str(), "secret" | "build") {
            use sha2::{Digest, Sha256};
            let identity = (machine, &call.caller, &call.tool, &call.request);
            let digest = Sha256::digest(serde_json::to_vec(&identity).expect("string tuple"));
            call.request = RequestId(format!("dispatch:{digest:x}"));
        } else if call.request.as_str().starts_with("dispatch:") {
            return ToolResult::error("Reserved request id.");
        }
        let (request, caller, tool) = (call.request.clone(), call.caller.0.clone(), call.tool.clone());
        Self::once(
            commander,
            request,
            caller,
            tool,
            Self::run(commander, machine, call),
        )
        .await
    }

    // MCP for everything
    /// Runs a call from an agent outside FTLL, `outside`, under the device's own request id: the
    /// same tools, with the device's scopes ([`agent`]). A request id runs once, as for
    /// [`Tools::call`]; ids are kept apart per device.
    pub async fn call_outside(
        commander: &Arc<Commander>,
        outside: agent::Outside,
        request: RequestId,
        tool: String,
        arguments: serde_json::Value,
    ) -> ToolResult {
        let owner = outside
            .device
            .as_ref()
            .map(|device| device.to_string())
            .unwrap_or_else(|| "owner".into());
        let request = RequestId(format!("outside:{owner}:{request}"));
        let caller = outside.address();
        let run = {
            let (commander, request, tool) = (commander.clone(), request.clone(), tool.clone());
            async move {
                let found = commander
                    .tools()
                    .registry
                    .read()
                    .unwrap_or_else(PoisonError::into_inner)
                    .get_agent(&tool)
                    .cloned();
                let Some(found) = found else {
                    let thread_only = commander
                        .tools()
                        .registry
                        .read()
                        .unwrap_or_else(PoisonError::into_inner)
                        .get(&tool)
                        .is_some();
                    return Done::fresh(ToolResult::error(if thread_only {
                        format!("{tool} acts for a thread in FTLL, so agents outside FTLL can't use it.")
                    } else {
                        format!("FTLL has no tool {tool}. `ftll tools` lists them.")
                    }));
                };
                let act = agent::Act {
                    commander,
                    agent: agent::Agent::Outside(outside),
                    decision_card: None,
                    request,
                };
                found.run(&act, arguments).await
            }
        };
        Self::once(commander, request, caller, tool, run).await
    }

    /// Runs `run` once for `request`: a resend joins the attempt still running, or gets the
    /// result kept for it.
    async fn once(
        commander: &Arc<Commander>,
        request: RequestId,
        caller: String,
        tool: String,
        run: impl Future<Output = Done>,
    ) -> ToolResult {
        let tools = commander.tools();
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
            Ok(None) => run.await,
            Err(result) => Done::fresh(result),
        };
        if done.keep {
            let result = done.result.clone();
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
        let mut caller = match caller(commander, machine, &call.caller).await {
            Ok(caller) => caller,
            Err(result) => return Done::fresh(result),
        };
        caller.run = call.run.clone();
        // The Chief of Staff (C1): the reason it gives for a call, kept for the audit.
        let mut call = call;
        let thread = caller.id().clone();
        let chief = commander
            .read(move |core| crate::chief::is_chief(core.conn(), &thread))
            .await
            .unwrap_or(false);
        if chief {
            crate::chief::guard::take_reason(&call.request, &mut call.arguments);
        }
        // MCP for everything: a tool any agent may call runs with the thread as its agent.
        let any = tools
            .registry
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get_agent(&call.tool)
            .cloned();
        if let Some(any) = any {
            // Metadata goes to the approval card, never into the executable command.
            let decision_card = if chief
                && let Some(value) = call
                    .arguments
                    .as_object_mut()
                    .and_then(|args| args.remove("decision_card"))
            {
                match ftll_mcp::tools::parse(&value, ftll_mcp::tools::decision::USAGE) {
                    Ok(card) => Some(card),
                    Err(error) => return Done::fresh(error),
                }
            } else {
                None
            };
            let act = agent::Act {
                decision_card,
                commander: commander.clone(),
                agent: agent::Agent::Thread(caller),
                request: call.request,
            };
            return any.run(&act, call.arguments).await;
        }
        let handler = tools
            .registry
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&call.tool)
            .cloned();
        let Some(handler) = handler else {
            return Done::fresh(ToolResult::error(format!(
                "FTLL's construct has no tool {}. It may be older than this machine.",
                call.tool
            )));
        };
        let ctx = Ctx {
            commander: commander.clone(),
            caller,
            request: call.request,
            // Artifacts (H5)
            upload: call.upload,
            checkout: call.checkout,
        };
        handler.run(&ctx, call.arguments).await
    }
}

/// Waits for the attempt running under the same request id.
async fn joined(mut waiting: watch::Receiver<Option<ToolResult>>) -> ToolResult {
    match waiting.wait_for(Option::is_some).await {
        Ok(result) => result.clone().unwrap_or_else(|| failure("no result")),
        Err(_) => ToolResult::error("FTLL stopped this call before it finished. Call again."),
    }
}

/// A failure on FTLL's side, for the agent.
pub(crate) fn failure(error: impl std::fmt::Display) -> ToolResult {
    ToolResult::error(format!("FTLL's construct failed: {error}"))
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
        .map_err(failure)
}

fn keep(
    core: &Core,
    request: &RequestId,
    caller: &str,
    tool: &str,
    result: &ToolResult,
    now: Millis,
) -> crate::Result<()> {
    core.conn().execute(
        "INSERT OR IGNORE INTO tool_calls (request, caller, tool, result, at) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            request.as_str(),
            caller,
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
                    run: None,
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
                    "FTLL's construct doesn't know the calling thread yet. Retry in a moment.",
                ));
            }
            None => {
                let _ = tokio::time::timeout_at(deadline.into(), ingests.changed()).await;
            }
        }
    }
}
