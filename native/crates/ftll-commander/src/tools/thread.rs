//! `ftll_thread`: launch threads on any machine, follow them, talk to them, and everything else
//! the app does to a thread.
//!
//! - `launch` places the thread once per call (the machine is written down before anything is
//!   sent, so a rerun goes to the same machine), creates it there under `<request>/create` and
//!   sends the brief under `<request>/brief`, so a rerun after a crash makes nothing twice. The
//!   create needs the machine online now: with nothing created there is nothing to send the brief
//!   to later. The brief and follow-ups go `when_online`, as every agent's routed command does.
//! - `read` and `wait` read the mirror, so they work while the thread's machine is offline.
//! - What `wait` waits for is kept per waiter and thread (`agent_waits`): the run the waiter's
//!   last launch or `send` started, the outbox request or composer queue entry that will start
//!   it, and the `output_schema` its result must match. So a wait right after a send never takes
//!   the turn before it as the answer.
//! - `send` is how agents talk ([`super::talk`]): attributed, counted in hops, rate limited per
//!   pair. To `agent:<name>` it goes to that outside agent's mailbox.
//! - The one-command actions ([`ftll_mcp::tools::commands`]) go through [`agent::passthrough`].

use std::sync::Arc;
use std::time::{Duration, Instant};

use ftll_mcp::tools::commands;
use ftll_mcp::tools::thread::{
    AGENT_PREFIX, Action, Delegate, LIST_MAX, Launch, Launched, ListScope, MAX_SCHEMA, Move, NAME, Organize,
    READ_DEFAULT, READ_MAX, Read, Search, Send, SendMode, ShelfName, USAGE, WAIT_DEFAULT, WAIT_MAX, Wait,
};
use ftll_mcp::tools::{parse, text};
use ftll_protocol::machine::Scope;
use ftll_protocol::placement::{self, Delivery, Place};
use ftll_protocol::sidebar::Shelf;
use ftll_protocol::tool::ToolResult;
use ftll_protocol::{
    Command, ErrorCode, ItemStatus, MachineId, ProjectId, Reply, RequestId, RpcError, RunId, RuntimeMode,
    Thread, ThreadId, ThreadStatus, TurnItem, TurnItemBody, TurnItemId, WorkspaceChoice,
};
use rusqlite::{OptionalExtension, params};
use serde::Serialize;
use serde_json::{Value, json};

use super::access::{self, Need};
use super::agent::{self, Act, Agent, AgentTool};
use super::{BoxFuture, Done, output, talk};
use crate::Commander;
use crate::core::Core;
use crate::outbox::State;
use crate::server::router;

/// How long an agent's routed command may wait for its machine: a day.
pub const AGENT_TTL: u64 = 24 * 60 * 60 * 1000;
/// The most characters of one transcript entry `read` shows.
const ENTRY_MAX: usize = 2_000;

fn agent_delivery() -> Delivery {
    Delivery::WhenOnline { ttl: AGENT_TTL }
}

pub struct ThreadTool;

impl AgentTool for ThreadTool {
    fn name(&self) -> &'static str {
        NAME
    }

    fn run<'a>(&'a self, act: &'a Act, arguments: Value) -> BoxFuture<'a, Done> {
        Box::pin(async move {
            if let Some(row) = arguments
                .get("action")
                .and_then(Value::as_str)
                .and_then(|action| commands::find(NAME, action))
            {
                return agent::passthrough(act, row, &arguments).await;
            }
            let action = match parse::<Action>(&arguments, USAGE) {
                Ok(action) => action,
                Err(result) => return result.into(),
            };
            match action {
                Action::Launch(launch) => match self::launch(act, launch).await {
                    Ok(launched) => Done::kept(ToolResult::json(&json!({
                        "launched": launched,
                        "next": "Call this tool with action `wait` and this thread to get its answer.",
                    }))),
                    Err(done) => done,
                },
                Action::Delegate(delegate) => self::delegate(act, delegate).await,
                Action::List(list) => self::list(act, list.scope, list.limit).await,
                Action::Search(search) => self::search(act, search).await,
                Action::Read(read) => self::read(act, read).await,
                Action::Wait(wait) => self::wait(act, wait).await,
                Action::Send(send) => self::send(act, send).await,
                Action::Steer(steer) => {
                    let send = Send {
                        thread: steer.thread,
                        text: steer.text,
                        mode: SendMode::Steer,
                        fresh_context: false,
                        output_schema: None,
                    };
                    self::send(act, send).await
                }
                Action::Interrupt(target) => interrupt(act, &target.thread).await,
                Action::Organize(organize) => self::organize(act, organize).await,
                Action::Settle(target) => {
                    let organize = Organize {
                        thread: target.thread,
                        shelf: ShelfName::Settled,
                        until: None,
                    };
                    self::organize(act, organize).await
                }
                // Thread transfer (H9)
                Action::Move(movement) => self::relocate(act, movement).await,
            }
        })
    }
}

fn failed(error: impl std::fmt::Display) -> Done {
    Done::fresh(ToolResult::error(format!("FTLL's construct failed: {error}")))
}

fn failure(error: impl std::fmt::Display) -> ToolResult {
    ToolResult::error(format!("FTLL's construct failed: {error}"))
}

/// A routed command's error, for the agent.
fn refused(error: RpcError) -> Done {
    let text = match error.code {
        ErrorCode::Unreachable => format!(
            "{} Nothing new was started; call again in a moment.",
            error.message
        ),
        _ => error.message,
    };
    Done::fresh(ToolResult::error(text))
}

/// How permissive a runtime mode is.
fn rank(mode: RuntimeMode) -> usize {
    RuntimeMode::ALL
        .iter()
        .position(|m| *m == mode)
        .unwrap_or_default()
}

fn schema_ok(schema: Option<&Value>) -> Result<(), ToolResult> {
    let Some(schema) = schema else { return Ok(()) };
    if !schema.is_object() {
        return Err(ToolResult::error("`output_schema` is a JSON Schema object."));
    }
    let size = schema.to_string().len();
    if size > MAX_SCHEMA {
        return Err(ToolResult::error(format!(
            "`output_schema` is {size} bytes; the most is {MAX_SCHEMA}."
        )));
    }
    Ok(())
}

/// The thread `thread` and its machine if the calling agent may use it for `need`.
pub(super) async fn reach(act: &Act, thread: &ThreadId, need: Need) -> Result<access::Target, ToolResult> {
    let thread = thread.clone();
    match &act.agent {
        Agent::Thread(caller) => {
            let caller = caller.clone();
            act.commander
                .read(move |core| access::target(core, &caller, &thread, need))
                .await
        }
        Agent::Outside(outside) => {
            if need == Need::Operate && !outside.has(Scope::Operate) {
                return Err(ToolResult::error(format!(
                    "This device ({}) may only read; changing a thread needs the operate scope.",
                    outside.name
                )));
            }
            let key = act.agent.key();
            act.commander
                .read(move |core| {
                    let found = core.thread_log(&thread).and_then(|log| {
                        let machine = core.machine_of(log)?.clone();
                        let found = core.mirror_store(log)?.thread(&thread).ok().flatten()?;
                        Some((found, machine))
                    });
                    let Some((found, machine)) = found else {
                        return Err(ToolResult::error(format!("There is no thread {thread}.")));
                    };
                    let child = access::parent(core, &thread)
                        .map_err(failure)?
                        .is_some_and(|parent| parent.0 == key);
                    Ok(access::Target {
                        thread: found,
                        machine,
                        child,
                    })
                })
                .await
        }
    }
}

async fn delegate(act: &Act, delegate: Delegate) -> Done {
    let schema = delegate.launch.output_schema.clone();
    let launched = match launch(act, delegate.launch).await {
        Ok(launched) => launched,
        Err(done) => return done,
    };
    let wait = Wait {
        thread: launched.thread.clone(),
        timeout_secs: delegate.timeout_secs,
        output_schema: schema,
    };
    // Whatever the wait says, the launch happened: keep the result, so a resend doesn't launch
    // again.
    let waited = self::wait(act, wait).await;
    let mut result = waited.result;
    if !result.error
        && let Ok(Value::Object(mut map)) = serde_json::from_str::<Value>(&result.text)
    {
        map.insert("launched".into(), json!(launched));
        result = ToolResult::json(&Value::Object(map));
    }
    Done::kept(result)
}

async fn launch(act: &Act, launch: Launch) -> Result<Launched, Done> {
    if let Err(result) = text("brief", &launch.brief) {
        return Err(result.into());
    }
    schema_ok(launch.output_schema.as_ref()).map_err(Done::from)?;
    let parent = act.agent.thread().filter(|c| c.thread.login.pin.is_some());
    if let Some(parent) = parent
        && launch.model.is_some()
        && launch.model != parent.thread.model
    {
        return Err(
            ToolResult::error("A child of a pinned thread must use its parent's model and login.").into(),
        );
    }
    let project = match &act.agent {
        Agent::Thread(caller) => {
            // The Chief of Staff (C1) names any project; it is checked below.
            let chief = {
                let thread = caller.id().clone();
                act.commander
                    .read(move |core| crate::chief::is_chief(core.conn(), &thread))
                    .await
                    .unwrap_or(false)
            };
            match (&launch.project, chief) {
                (Some(asked), true) => asked.clone(),
                _ => access::launch_project(caller, launch.project.as_ref()).map_err(Done::from)?,
            }
        }
        Agent::Outside(outside) => {
            if !outside.has(Scope::Operate) {
                return Err(ToolResult::error(format!(
                    "This device ({}) may only read; launching a thread needs the operate scope.",
                    outside.name
                ))
                .into());
            }
            launch.project.clone().ok_or_else(|| {
                Done::from(ToolResult::error(
                    "Name the `project` to launch in (the project tool's `list` has them).",
                ))
            })?
        }
    };
    if let (Agent::Thread(caller), Some(mode)) = (&act.agent, launch.runtime_mode)
        && rank(mode) > rank(caller.thread.runtime_mode)
    {
        return Err(ToolResult::error(
            "A thread you launch may not do more without asking than you may: pick your own runtime mode or a \
             stricter one.",
        )
        .into());
    }
    // The Chief of Staff (C1): it launches in any project it names, inside its budgets, each
    // launch holding tokens until its first run reports.
    let chief = match act.agent.thread() {
        Some(caller) => {
            let thread = caller.id().clone();
            act.commander
                .read(move |core| crate::chief::is_chief(core.conn(), &thread))
                .await
                .unwrap_or(false)
        }
        None => false,
    };
    let project = match (chief, &launch.project) {
        (true, Some(asked)) => asked.clone(),
        _ => project,
    };
    if chief {
        let request = act.derived("create");
        let checked = act
            .commander
            .with(move |inner| {
                let now = inner.core.now();
                let launch = crate::chief::guard::Launch::Threads(1);
                crate::chief::guard::check(&inner.core, launch, now)?;
                inner
                    .core
                    .write(Vec::new(), |tx| {
                        crate::chief::guard::reserve(tx, &request, launch, now)
                    })
                    .map_err(|e| e.to_string())
            })
            .await;
        if let Err(why) = checked {
            return Err(Done::fresh(ToolResult::error(why)));
        }
    }
    let hop = talk::next_hop(act).await.map_err(Done::from)?;
    // Named swarms (H7): a captain's threads go where its crew runs, unless it names a machine.
    let caller = act.agent.thread().map(|caller| caller.id().clone());
    let machine = placed(act, &project, launch.machine.clone(), caller)
        .await
        .map_err(refused)?;
    let title = launch
        .title
        .as_deref()
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .map(|title| title.chars().take(120).collect());
    let workspace = if launch.worktree {
        WorkspaceChoice::NewWorktree {
            base: launch.base.clone(),
        }
    } else {
        WorkspaceChoice::Local
    };
    // Hub finish (H11): a swarm's orchestrator's workers run on the swarm's preferred model for
    // their purpose when the launch names none.
    let preferred = match act.agent.thread() {
        Some(caller) if launch.model.is_none() => {
            let (thread, purpose) = (caller.id().clone(), launch.purpose.unwrap_or_default());
            act.commander
                .read(move |core| -> crate::Result<Option<String>> {
                    let conn = core.conn();
                    let Some(project) = crate::hub::pm_project(conn, &thread)? else {
                        return Ok(None);
                    };
                    Ok(crate::hub::load(conn, &project)?
                        .filter(|row| row.enabled)
                        .and_then(|row| row.settings.worker_model(purpose).map(str::to_owned)))
                })
                .await
                .unwrap_or_default()
        }
        _ => None,
    };
    let model = parent
        .and_then(|c| c.thread.model.clone())
        .or_else(|| launch.model.clone())
        .or(preferred)
        .or_else(|| act.agent.thread().and_then(|caller| caller.thread.model.clone()));
    let create = Command::Placement(placement::Command::ThreadCreate {
        project: project.clone(),
        title,
        // A thread an agent launches runs on the agent's own model unless it names another.
        model,
        workspace,
        on: Place::Machine {
            machine: machine.clone(),
        },
    });
    let commander = &act.commander;
    let thread = match router::command(commander, act.derived("create"), create, Delivery::Now).await {
        Ok(Reply::Thread { thread }) => thread,
        Ok(other) => return Err(failed(format!("thread.create answered {other:?}"))),
        Err(error) if error.code == ErrorCode::Unreachable => {
            return Err(Done::fresh(ToolResult::error(format!(
                "{machine} is offline, so no thread was started. Launch again without `machine` to let FTLL \
                 place it on a machine that is online, or later."
            ))));
        }
        Err(error) => return Err(refused(error)),
    };
    if let Some(pin) = parent.and_then(|c| c.thread.login.pin.clone()) {
        // The destination reauthorizes the parent's exact Vault copy before
        // recording a launch or sending its brief. Never queue a fallback.
        let set = Command::ThreadLoginSet {
            thread: thread.id.clone(),
            revision: thread.login.revision,
            selection: ftll_protocol::credential::Selection::Pin(pin),
        };
        match router::command(commander, act.derived("login"), set, Delivery::Now).await {
            Ok(Reply::Accepted) => {}
            Ok(_) => return Err(failed("the machine did not confirm the child's login")),
            Err(error) => return Err(refused(error)),
        }
    }
    if chief {
        let (request, launched) = (act.derived("create"), thread.id.clone());
        let _ = act
            .commander
            .with(move |inner| {
                let now = inner.core.now();
                inner.core.write(Vec::new(), |tx| {
                    crate::chief::guard::reserved_for(tx, &request, &launched)?;
                    crate::chief::guard::audit(
                        tx,
                        &request,
                        "thread.launch",
                        Some(launched.as_str()),
                        "launched",
                        now,
                    )
                })
            })
            .await;
    }
    let child = (
        thread.id.clone(),
        act.agent.key(),
        project,
        machine.clone(),
        launch.output_schema.clone(),
    );
    let request = act.request.clone();
    let recorded = commander
        .with(move |inner| {
            let core = &mut inner.core;
            record_child(core, &child.0, &child.1, &child.2, &child.3, &request, hop)?;
            note(core, &child.1, &child.0, Noted::Schema(child.4.as_ref()))
        })
        .await;
    if let Err(error) = recorded {
        return Err(failed(error));
    }
    if let Some(mode) = launch.runtime_mode {
        let set = Command::ThreadRuntimeModeSet {
            thread: thread.id.clone(),
            mode,
        };
        if let Err(error) = router::command(commander, act.derived("mode"), set, agent_delivery()).await {
            return Err(refused(error));
        }
    }
    let mut brief = launch.brief;
    if let Some(schema) = &launch.output_schema {
        brief.push_str(&output::instruction(schema));
    }
    let brief = Command::MessageSend {
        thread: thread.id.clone(),
        text: brief,
        attachments: Vec::new(),
        delivery: ftll_protocol::composer::Delivery::Queue,
    };
    let (run, status) = match router::command(commander, act.derived("brief"), brief, agent_delivery()).await
    {
        Ok(reply) => match started(act, &thread.id, &reply, &act.derived("brief")).await {
            Ok(started) => started,
            Err(done) => return Err(done),
        },
        Err(error) => return Err(refused(error)),
    };
    tracing::info!(caller = %act.agent.key(), thread = %thread.id, %machine, "an agent launched a thread");
    Ok(Launched {
        thread: thread.id,
        machine,
        run,
        status: status.into(),
    })
}

/// Notes what a `message.send` for `thread` answered as what `wait` waits for; says how it went.
async fn started(
    act: &Act,
    thread: &ThreadId,
    reply: &Reply,
    request: &RequestId,
) -> Result<(Option<RunId>, &'static str), Done> {
    let waiter = act.agent.key();
    let (noted, said): (Noted<'static>, _) = match reply {
        Reply::MessageSent { run, .. } => (Noted::Run(run.clone()), (Some(run.clone()), "running")),
        Reply::Queued { .. } => (
            Noted::Pending(request.0.clone()),
            (None, "queued until its machine is back"),
        ),
        Reply::MessageQueued { id } => (
            // With the run going now: the message's own run is a newer one.
            Noted::Queued(id.to_string()),
            (None, "queued behind its current turn"),
        ),
        other => return Err(failed(format!("message.send answered {other:?}"))),
    };
    let thread = thread.clone();
    act.commander
        .with(move |inner| {
            let noted = match noted {
                Noted::Queued(id) => {
                    let before = newest_run(&inner.core, &thread)?;
                    Noted::Pending(format!(
                        "{QUEUED}{id}{BEHIND}{}",
                        before.map(|run| run.0).unwrap_or_default()
                    ))
                }
                noted => noted,
            };
            note(&inner.core, &waiter, &thread, noted)
        })
        .await
        .map_err(failed)?;
    Ok(said)
}

/// A pending entry for a message waiting in the thread's own composer queue:
/// `queued:<id>|<the thread's newest run when it was queued>`.
const QUEUED: &str = "queued:";
const BEHIND: char = '|';

/// The thread's newest run, as the mirror has it.
fn newest_run(core: &Core, thread: &ThreadId) -> crate::Result<Option<RunId>> {
    let Some(store) = core.thread_store(thread)? else {
        return Ok(None);
    };
    Ok(store
        .conn()
        .query_row(
            "SELECT id FROM runs WHERE thread = ?1 ORDER BY rowid DESC LIMIT 1",
            [thread.as_str()],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .map(RunId))
}

/// What `wait` waits for, for one waiter and thread.
enum Noted<'a> {
    Run(RunId),
    /// An outbox request, or `queued:…` for the thread's composer queue.
    Pending(String),
    /// A composer queue entry, before the run it waits behind is looked up.
    Queued(String),
    Schema(Option<&'a Value>),
}

fn note(core: &Core, waiter: &str, thread: &ThreadId, noted: Noted<'_>) -> crate::Result<()> {
    let now = ftll_store::now();
    core.conn().execute(
        "INSERT INTO agent_waits (waiter, thread, at) VALUES (?1, ?2, ?3)
         ON CONFLICT (waiter, thread) DO UPDATE SET at = excluded.at",
        params![waiter, thread.as_str(), now],
    )?;
    match noted {
        Noted::Run(run) => core.conn().execute(
            "UPDATE agent_waits SET run = ?3, pending = NULL WHERE waiter = ?1 AND thread = ?2",
            params![waiter, thread.as_str(), run.as_str()],
        )?,
        Noted::Pending(pending) => core.conn().execute(
            "UPDATE agent_waits SET pending = ?3 WHERE waiter = ?1 AND thread = ?2",
            params![waiter, thread.as_str(), pending],
        )?,
        Noted::Queued(_) => 0,
        Noted::Schema(schema) => core.conn().execute(
            "UPDATE agent_waits SET schema = ?3 WHERE waiter = ?1 AND thread = ?2",
            params![waiter, thread.as_str(), schema.map(|schema| schema.to_string())],
        )?,
    };
    core.conn()
        .execute("DELETE FROM agent_waits WHERE at < ?1", [now - super::KEEP])?;
    Ok(())
}

/// The machine this call's launch goes to: chosen on its first run and kept, so a rerun after a
/// crash creates the thread where the first run may already have.
async fn placed(
    act: &Act,
    project: &ProjectId,
    asked: Option<MachineId>,
    caller: Option<ThreadId>,
) -> Result<MachineId, RpcError> {
    let (request, project) = (act.request.clone(), project.clone());
    act.commander
        .with(move |inner| {
            let core = &inner.core;
            let internal = |e: rusqlite::Error| RpcError::new(ErrorCode::Internal, e.to_string());
            let chosen: Option<String> = core
                .conn()
                .query_row(
                    "SELECT machine FROM tool_launches WHERE request = ?1",
                    [request.as_str()],
                    |row| row.get(0),
                )
                .optional()
                .map_err(internal)?;
            if let Some(machine) = chosen {
                return Ok(MachineId(machine));
            }
            let crew = match (&asked, &caller) {
                (None, Some(caller)) => crate::captain::place_crew(core, caller, &project)?,
                _ => None,
            };
            let on = match asked.or(crew) {
                Some(machine) => Place::Machine { machine },
                None => Place::Auto,
            };
            let machine = core.place(&project, &on)?;
            core.conn()
                .execute(
                    "INSERT INTO tool_launches (request, machine, at) VALUES (?1, ?2, ?3)",
                    params![request.as_str(), machine.as_str(), ftll_store::now()],
                )
                .map_err(internal)?;
            Ok(machine)
        })
        .await
}

/// Notes that an agent started `thread`. The first time, with `thread.launched` in the same
/// transaction, so every client learns it is an agent's thread however the thread's own creation
/// and this interleave (S5).
pub(crate) fn record_child(
    core: &mut Core,
    thread: &ThreadId,
    parent: &str,
    project: &ProjectId,
    machine: &MachineId,
    request: &RequestId,
    hop: u32,
) -> crate::Result<()> {
    let known: bool = core
        .conn()
        .prepare_cached("SELECT 1 FROM tool_children WHERE thread = ?1")?
        .exists([thread.as_str()])?;
    if known {
        return Ok(());
    }
    let launched = ftll_protocol::Event::ThreadLaunched {
        thread: thread.clone(),
    };
    core.write(vec![launched], |tx| {
        tx.execute(
            "INSERT OR IGNORE INTO tool_children (thread, parent, project, machine, request, at, hop)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                thread.as_str(),
                parent,
                project.as_str(),
                machine.as_str(),
                request.as_str(),
                ftll_store::now(),
                hop
            ],
        )?;
        Ok(())
    })?;
    Ok(())
}

/// The outbox delivered queued `request`: if it is a message an agent's tool queued and it
/// started a run, that run is the one `wait` waits for now. [`summary`] reads the outbox too, so a
/// crash before this runs loses nothing.
pub(crate) fn follow_up_delivered(
    core: &Core,
    request: &RequestId,
    outcome: &Result<Reply, RpcError>,
) -> crate::Result<()> {
    if let Ok(Reply::MessageSent { run, .. }) = outcome {
        core.conn().execute(
            "UPDATE tool_children SET run = ?2, pending = NULL WHERE pending = ?1",
            params![request.as_str(), run.as_str()],
        )?;
        core.conn().execute(
            "UPDATE agent_waits SET run = ?2, pending = NULL WHERE pending = ?1",
            params![request.as_str(), run.as_str()],
        )?;
    }
    Ok(())
}

/// One thread as `list`, `wait` and `send` describe it.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct Summary {
    thread: ThreadId,
    title: String,
    machine: MachineId,
    project: ProjectId,
    status: ThreadStatus,
    /// The run `wait` waits for, when one was started through these tools.
    #[serde(skip_serializing_if = "Option::is_none")]
    run: Option<RunId>,
    /// Whether that run finished.
    #[serde(skip_serializing_if = "Option::is_none")]
    finished: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    last_message: Option<String>,
    /// Why a message queued for the thread never started a run.
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    /// The `output_schema` the waiter gave, as kept.
    #[serde(skip)]
    schema: Option<Value>,
}

impl Summary {
    /// Whether the thread's agent is done with its turn: the run `wait` waits for has finished,
    /// or, with none, nothing runs.
    fn settled(&self) -> bool {
        match self.finished {
            Some(finished) => finished,
            None => !matches!(
                self.status,
                ThreadStatus::Running | ThreadStatus::NeedsApproval | ThreadStatus::NeedsInput
            ),
        }
    }
}

/// `thread` as the mirror has it now, for `waiter`.
fn summary(core: &Core, waiter: &str, thread: &Thread, machine: &MachineId) -> crate::Result<Summary> {
    // What the waiter's last launch or send started, else (launched before M1) what the launch
    // noted in `tool_children`.
    let noted: Option<(Option<String>, Option<String>, Option<String>)> = core
        .conn()
        .query_row(
            "SELECT run, pending, schema FROM agent_waits WHERE waiter = ?1 AND thread = ?2",
            params![waiter, thread.id.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?;
    let launched: Option<(Option<String>, Option<String>)> = core
        .conn()
        .query_row(
            "SELECT run, pending FROM tool_children WHERE thread = ?1 AND parent = ?2",
            params![thread.id.as_str(), waiter],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let tracked = noted.is_some() || launched.is_some();
    let (mut run, pending, schema) = match (&noted, &launched) {
        (Some((run, pending, schema)), _) => (run.clone(), pending.clone(), schema.clone()),
        (None, Some((run, pending))) => (run.clone(), pending.clone(), None),
        (None, None) => (None, None, None),
    };
    let schema = schema.and_then(|schema| serde_json::from_str(&schema).ok());
    let store = core.thread_store(&thread.id)?;
    // The message that will start the run waited for, as the outbox or the thread's own queue has
    // it now: still waiting, or delivered (its run is the one to wait for), or never to start one.
    let mut queued = false;
    let mut note = None;
    match pending.as_deref() {
        Some(entry) if entry.starts_with(QUEUED) => {
            let (id, behind) = entry[QUEUED.len()..]
                .split_once(BEHIND)
                .unwrap_or((&entry[QUEUED.len()..], ""));
            let waiting = store
                .map(|store| {
                    store
                        .conn()
                        .query_row(
                            "SELECT json FROM thread_composer WHERE thread = ?1",
                            [thread.id.as_str()],
                            |row| row.get::<_, String>(0),
                        )
                        .optional()
                })
                .transpose()?
                .flatten()
                .and_then(|json| serde_json::from_str::<Value>(&json).ok())
                .is_some_and(|composer| {
                    composer["queue"]
                        .as_array()
                        .is_some_and(|queue| queue.iter().any(|m| m["id"] == id))
                });
            // Out of the queue: its run is the newest one, once that is newer than the run it
            // waited behind.
            let newest = newest_run(core, &thread.id)?;
            if waiting || newest.as_ref().map(|r| r.as_str()) == Some(behind) || newest.is_none() {
                queued = true;
            } else {
                run = newest.map(|run| run.0);
            }
        }
        Some(request) => match core.outbox_state(&RequestId(request.to_owned()))? {
            Some(State::Queued { .. }) => queued = true,
            Some(State::Delivered(outcome)) => match *outcome {
                Ok(Reply::MessageSent { run: started, .. }) => run = Some(started.0),
                Ok(Reply::MessageQueued { .. }) => run = None,
                Ok(other) => note = Some(format!("The queued message was answered {other:?}.")),
                Err(error) => note = Some(format!("The queued message was refused: {}", error.message)),
            },
            Some(expired @ State::Expired { .. }) => {
                note = expired
                    .answer()
                    .err()
                    .map(|error| format!("The queued message: {}.", error.message));
            }
            // Forgotten by the outbox long after it finished; the run noted before stands.
            None => {}
        },
        None => {}
    }
    let run = run.map(RunId);
    let (finished, last_message) = match store {
        Some(store) => {
            let finished = match &run {
                _ if queued => Some(false),
                Some(run) => Some(
                    store
                        .conn()
                        .query_row("SELECT status FROM runs WHERE id = ?1", [run.as_str()], |row| {
                            row.get::<_, String>(0)
                        })
                        .optional()?
                        .is_some_and(|status| status != "running"),
                ),
                // Tracked, but its run isn't known (a crash before the brief's answer): unsettled
                // until a run shows up there.
                None if tracked && pending.is_none() && note.is_none() => {
                    let any: Option<i64> = store
                        .conn()
                        .query_row(
                            "SELECT 1 FROM runs WHERE thread = ?1 LIMIT 1",
                            [thread.id.as_str()],
                            |row| row.get(0),
                        )
                        .optional()?;
                    any.is_none().then_some(false)
                }
                None => None,
            };
            let said = match &run {
                Some(run) => run_message(store, &thread.id, run)?,
                None => None,
            };
            let said = match said {
                Some(said) => Some(said),
                None => last_message(store, &thread.id)?,
            };
            (finished, said)
        }
        None => (queued.then_some(false), None),
    };
    Ok(Summary {
        thread: thread.id.clone(),
        title: thread.title.clone(),
        machine: machine.clone(),
        project: thread.project.clone(),
        status: thread.status,
        run,
        finished,
        last_message,
        note,
        schema,
    })
}

/// The text of the last assistant message `run` wrote.
pub(crate) fn run_message(
    store: &ftll_store::Store,
    thread: &ThreadId,
    run: &RunId,
) -> crate::Result<Option<String>> {
    let id: Option<String> = store
        .conn()
        .query_row(
            "SELECT id FROM items WHERE thread = ?1 AND run = ?2
               AND json_extract(json, '$.body.type') = 'assistant_message'
             ORDER BY ordinal DESC LIMIT 1",
            params![thread.as_str(), run.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    let Some(id) = id else {
        return Ok(None);
    };
    Ok(store.item(&TurnItemId(id))?.and_then(|item| match item.body {
        TurnItemBody::AssistantMessage { text, .. } => Some(text),
        _ => None,
    }))
}

/// The text of the thread's last finished assistant message.
pub(crate) fn last_message(store: &ftll_store::Store, thread: &ThreadId) -> crate::Result<Option<String>> {
    let id: Option<String> = store
        .conn()
        .query_row(
            "SELECT id FROM items WHERE thread = ?1
               AND json_extract(json, '$.body.type') = 'assistant_message'
             ORDER BY ordinal DESC LIMIT 1",
            [thread.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    let Some(id) = id else {
        return Ok(None);
    };
    Ok(store.item(&TurnItemId(id))?.and_then(|item| match item.body {
        TurnItemBody::AssistantMessage { text, .. } => Some(text),
        _ => None,
    }))
}

async fn list(act: &Act, scope: ListScope, limit: Option<u32>) -> Done {
    let limit = limit.unwrap_or(50).clamp(1, LIST_MAX) as usize;
    let waiter = act.agent.key();
    let project = act.agent.thread().map(|caller| caller.project().clone());
    let listed = act
        .commander
        .read(move |core| {
            let threads: Vec<(ThreadId, MachineId)> = match scope {
                ListScope::Children => {
                    let mut statement = core.conn().prepare(
                        "SELECT thread, machine FROM tool_children WHERE parent = ?1 ORDER BY at DESC LIMIT ?2",
                    )?;
                    let rows = statement.query_map(params![waiter, limit as i64], |row| {
                        Ok((ThreadId(row.get(0)?), MachineId(row.get(1)?)))
                    })?;
                    rows.collect::<rusqlite::Result<_>>()?
                }
                ListScope::Project | ListScope::All => core
                    .shell_snapshot()?
                    .threads
                    .into_iter()
                    .filter(|thread| match (&project, scope) {
                        // A thread's agent sees its own project's threads either way.
                        (Some(project), _) => thread.project == *project,
                        (None, _) => true,
                    })
                    .filter(|thread| thread.sidebar.shelf != Shelf::Archived)
                    .filter_map(|thread| {
                        let machine = core.thread_machine(&thread.id).ok()?;
                        Some((thread.id, machine))
                    })
                    .take(limit)
                    .collect(),
            };
            let mut listed = Vec::new();
            for (thread, machine) in threads {
                let found = core
                    .thread_log(&thread)
                    .and_then(|log| core.mirror_store(log))
                    .and_then(|store| store.thread(&thread).ok().flatten());
                if let Some(found) = found {
                    let mut summary = summary(core, &waiter, &found, &machine)?;
                    summary.last_message = None;
                    listed.push(summary);
                }
            }
            Ok::<_, crate::Error>(listed)
        })
        .await;
    match listed {
        Ok(listed) => ToolResult::json(&json!({ "threads": listed })).into(),
        Err(error) => failed(error),
    }
}

async fn search(act: &Act, search: Search) -> Done {
    if let Err(result) = text("query", &search.query) {
        return result.into();
    }
    let limit = search.limit.unwrap_or(20).clamp(1, LIST_MAX);
    let command = Command::ThreadSearch {
        query: search.query,
        limit,
        channel: None,
    };
    let hits = match router::command(&act.commander, act.derived("search"), command, Delivery::Now).await {
        Ok(Reply::SearchResults { hits, .. }) => hits,
        Ok(other) => return failed(format!("thread.search answered {other:?}")),
        Err(error) => return refused(error),
    };
    // A thread's agent finds only its own project's threads.
    let hits = match act.agent.thread() {
        Some(caller) => {
            let project = caller.project().clone();
            let ids: Vec<ThreadId> = hits.iter().map(|hit| hit.thread.clone()).collect();
            let projects: Vec<Option<ProjectId>> = act
                .commander
                .read(move |core| {
                    ids.iter()
                        .map(|id| {
                            core.thread_log(id)
                                .and_then(|log| core.mirror_store(log))
                                .and_then(|store| store.thread(id).ok().flatten())
                                .map(|thread| thread.project)
                        })
                        .collect()
                })
                .await;
            hits.into_iter()
                .zip(projects)
                .filter(|(_, of)| of.as_ref() == Some(&project))
                .map(|(hit, _)| hit)
                .collect()
        }
        None => hits,
    };
    ToolResult::json(&json!({ "hits": hits })).into()
}

async fn read(act: &Act, read: Read) -> Done {
    let last = read.last.unwrap_or(READ_DEFAULT).clamp(1, READ_MAX);
    let target = match reach(act, &read.thread, Need::Read).await {
        Ok(target) => target,
        Err(result) => return result.into(),
    };
    let waiter = act.agent.key();
    let shown = act
        .commander
        .read(move |core| {
            let store = core
                .thread_log(&read.thread)
                .and_then(|log| core.mirror_store(log))
                .ok_or_else(|| ToolResult::error("FTLL lost track of that thread's machine."))?;
            let (items, more) =
                last_items(store, &read.thread, last, read.before, read.activity).map_err(failure)?;
            let summary = summary(core, &waiter, &target.thread, &target.machine).map_err(failure)?;
            Ok::<_, ToolResult>(render(&summary, &items, more))
        })
        .await;
    match shown {
        Ok(text) => ToolResult::ok(text).into(),
        Err(result) => result.into(),
    }
}

fn is_message(item: &TurnItem) -> bool {
    matches!(
        item.body,
        TurnItemBody::UserMessage { .. }
            | TurnItemBody::AssistantMessage { .. }
            | TurnItemBody::Error { .. }
            | TurnItemBody::ApprovalRequest { .. }
            | TurnItemBody::UserInputRequest { .. }
    )
}

/// Up to `count` entries before ordinal `before` (the newest when `None`), oldest first, and the
/// `before` that pages further back, when there is more.
fn last_items(
    store: &ftll_store::Store,
    thread: &ThreadId,
    count: u32,
    before: Option<u64>,
    activity: bool,
) -> crate::Result<(Vec<TurnItem>, Option<u64>)> {
    let before = before.map(|b| b as i64).unwrap_or(i64::MAX);
    let mut items = Vec::with_capacity(count as usize);
    let mut cursor = before;
    // Page through the transcript newest first; reasoning and usage are never shown, and without
    // `activity` only messages are.
    'pages: loop {
        let page: Vec<(String, i64)> = {
            let mut statement = store.conn().prepare(
                "SELECT id, ordinal FROM items WHERE thread = ?1 AND ordinal < ?2 ORDER BY ordinal DESC LIMIT 200",
            )?;
            let rows = statement.query_map(params![thread.as_str(), cursor], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        if page.is_empty() {
            break;
        }
        for (id, ordinal) in page {
            cursor = ordinal;
            let Some(item) = store.item(&TurnItemId(id))? else {
                continue;
            };
            let shown = !matches!(
                item.body,
                TurnItemBody::Reasoning { .. } | TurnItemBody::Usage { .. }
            ) && (activity || is_message(&item));
            if shown {
                items.push(item);
                if items.len() as u32 >= count {
                    break 'pages;
                }
            }
        }
    }
    let more: Option<i64> = store
        .conn()
        .query_row(
            "SELECT 1 FROM items WHERE thread = ?1 AND ordinal < ?2 LIMIT 1",
            params![thread.as_str(), cursor],
            |row| row.get(0),
        )
        .optional()?;
    items.reverse();
    Ok((items, more.map(|_| cursor as u64)))
}

fn clip(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= ENTRY_MAX {
        return text.to_owned();
    }
    let mut clipped: String = text.chars().take(ENTRY_MAX).collect();
    clipped.push_str(" …");
    clipped
}

/// A transcript as an agent reads it: one entry per item, the way a person would summarise it.
fn render(summary: &Summary, items: &[TurnItem], more: Option<u64>) -> String {
    let mut out = format!(
        "Thread {} \"{}\" on {} ({}).\n",
        summary.thread,
        summary.title,
        summary.machine,
        serde_json::to_value(summary.status)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default()
    );
    if let Some(before) = more {
        out.push_str(&format!("(Earlier entries: read with `before` {before}.)\n"));
    }
    for item in items {
        let running = if item.status == ItemStatus::Running {
            " (running)"
        } else {
            ""
        };
        let entry = match &item.body {
            TurnItemBody::UserMessage { text, attachments } => {
                let mut entry = format!("User: {}", clip(text));
                for attachment in attachments.iter() {
                    entry.push_str(&format!(" [attached {}]", attachment.name));
                }
                entry
            }
            TurnItemBody::AssistantMessage { text, .. } => format!("Assistant{running}: {}", clip(text)),
            TurnItemBody::Reasoning { .. } => continue,
            TurnItemBody::CommandExecution {
                command, exit_code, ..
            } => match exit_code {
                Some(code) => format!("Ran `{}` (exit {code})", clip(command)),
                None => format!("Ran `{}`{running}", clip(command)),
            },
            TurnItemBody::FileChange { path, .. } => format!("Changed {path}"),
            TurnItemBody::Tool { name, output, .. } => match output {
                Some(output) => format!("Tool {name}: {}", clip(output)),
                None => format!("Tool {name}{running}"),
            },
            TurnItemBody::ApprovalRequest { action, decision, .. } => match decision {
                Some(decision) => format!("Asked to {action}: {decision:?}"),
                None => format!("Waiting for the user to approve: {action}"),
            },
            // Approvals
            TurnItemBody::UserInputRequest { title, answers, .. } => match answers {
                Some(_) => format!("Asked the user: {}", clip(title)),
                None if item.status == ItemStatus::Running => {
                    format!("Waiting for the user to answer: {}", clip(title))
                }
                None => format!("Asked the user, no answer: {}", clip(title)),
            },
            TurnItemBody::Error { message } => format!("Error: {}", clip(message)),
            TurnItemBody::SystemNotice { message } => format!("Notice: {}", clip(message)),
            TurnItemBody::TodoList { todos } => format!("Plan: {} steps", todos.len()),
            TurnItemBody::Subagent { description, .. } => format!("Subagent: {}", clip(description)),
            TurnItemBody::Compaction { .. } => "The conversation was summarised.".into(),
            TurnItemBody::Usage { .. } => continue,
        };
        out.push_str("- ");
        out.push_str(&entry);
        out.push('\n');
    }
    if items.is_empty() {
        out.push_str("No transcript yet.\n");
    }
    out
}

async fn wait(act: &Act, wait: Wait) -> Done {
    if let Err(result) = schema_ok(wait.output_schema.as_ref()) {
        return result.into();
    }
    let seconds = wait.timeout_secs.unwrap_or(WAIT_DEFAULT).clamp(1, WAIT_MAX);
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let mut ingests = act.commander.ingests();
    loop {
        ingests.borrow_and_update();
        let target = match reach(act, &wait.thread, Need::Read).await {
            Ok(target) => target,
            Err(result) => return result.into(),
        };
        let waiter = act.agent.key();
        let now = act
            .commander
            .read(move |core| summary(core, &waiter, &target.thread, &target.machine).map_err(failure))
            .await;
        let summary = match now {
            Ok(summary) => summary,
            Err(result) => return result.into(),
        };
        if summary.settled() {
            let schema = wait.output_schema.clone().or_else(|| summary.schema.clone());
            return structured(summary, schema.as_ref()).into();
        }
        let changed = tokio::time::timeout_at(deadline.into(), ingests.changed()).await;
        if !matches!(changed, Ok(Ok(()))) {
            return ToolResult::json(&json!({
                "thread": summary.thread,
                "status": summary.status,
                "finished": false,
                "note": format!("Still going after {seconds} s. Call wait again to keep waiting."),
            }))
            .into();
        }
    }
}

/// A settled thread's result: its summary, and with `schema`, the JSON its last message ends
/// with, checked.
fn structured(summary: Summary, schema: Option<&Value>) -> ToolResult {
    let Some(schema) = schema else {
        return ToolResult::json(&summary);
    };
    let text = summary.last_message.clone().unwrap_or_default();
    let Some(value) = output::extract(&text) else {
        return ToolResult::error(format!(
            "Thread {} finished, but its last message has no JSON result to check against the schema. Send it a \
             message asking for one, then wait again. Its last message: {}",
            summary.thread,
            clip(&text)
        ));
    };
    let problems = output::check(schema, &value);
    if !problems.is_empty() {
        return ToolResult::error(format!(
            "Thread {} finished, but its result doesn't match the schema: {}. Its result: {value}",
            summary.thread,
            problems.join("; ")
        ));
    }
    let mut shown = serde_json::to_value(&summary).unwrap_or_default();
    if let Value::Object(map) = &mut shown {
        map.insert("output".into(), value);
    }
    ToolResult::json(&shown)
}

async fn send(act: &Act, send: Send) -> Done {
    if let Err(result) = text("text", &send.text) {
        return result.into();
    }
    if let Err(result) = schema_ok(send.output_schema.as_ref()) {
        return result.into();
    }
    if send.thread.as_str().starts_with(AGENT_PREFIX) {
        return talk::mail(act, &send.thread, send.text).await;
    }
    if let Agent::Thread(caller) = &act.agent
        && caller.id() == &send.thread
    {
        return ToolResult::error("That is your own thread. Send to another thread, or just carry on.")
            .into();
    }
    // Messaging is reading's reach; changing what the thread is doing is acting on it.
    let invasive = send.fresh_context || matches!(send.mode, SendMode::Steer | SendMode::Restart);
    let need = if invasive { Need::Operate } else { Need::Read };
    if let Agent::Outside(outside) = &act.agent
        && !outside.has(Scope::Operate)
    {
        return ToolResult::error(format!(
            "This device ({}) may only read; sending needs the operate scope.",
            outside.name
        ))
        .into();
    }
    let target = match reach(act, &send.thread, need).await {
        Ok(target) => target,
        Err(result) => return result.into(),
    };
    let hop = match talk::next_hop(act).await {
        Ok(hop) => hop,
        Err(result) => return result.into(),
    };
    let (sender, to) = (act.agent.key(), send.thread.clone());
    let counted = act
        .commander
        .with(move |inner| talk::count(&inner.core, &sender, to.as_str(), ftll_store::now()))
        .await;
    if let Err(result) = counted {
        return result.into();
    }
    let commander = &act.commander;
    if send.fresh_context {
        let clear = Command::ThreadClear {
            thread: send.thread.clone(),
        };
        if let Err(error) = router::command(commander, act.derived("clear"), clear, Delivery::Now).await {
            return refused(error);
        }
    }
    if send.mode == SendMode::Restart {
        let thread = send.thread.clone();
        let running = commander.read(move |core| running_run(core, &thread)).await;
        match running {
            Ok(Some(run)) => {
                let stop = Command::RunInterrupt {
                    thread: send.thread.clone(),
                    run,
                };
                match router::command(commander, act.derived("interrupt"), stop, Delivery::Now).await {
                    // Finished meanwhile: nothing to stop.
                    Ok(_) => {}
                    Err(error) if error.code == ErrorCode::Conflict => {}
                    Err(error) => return refused(error),
                }
                // Its queue holds after a stopped turn, so the message goes once the turn is
                // over, starting the next one itself.
                stopped(commander, &send.thread).await;
            }
            Ok(None) => {}
            Err(error) => return failed(error),
        }
    }
    let mut text = format!("{}{}", talk::attribution(&act.agent, hop), send.text);
    if let Some(schema) = &send.output_schema {
        text.push_str(&output::instruction(schema));
    }
    let (waiter, thread, schema) = (act.agent.key(), send.thread.clone(), send.output_schema.clone());
    if let Err(error) = commander
        .with(move |inner| note(&inner.core, &waiter, &thread, Noted::Schema(schema.as_ref())))
        .await
    {
        return failed(error);
    }
    let delivery = match send.mode {
        SendMode::Steer | SendMode::Restart => ftll_protocol::composer::Delivery::Steer,
        SendMode::Auto | SendMode::Queue => ftll_protocol::composer::Delivery::Queue,
    };
    let command = Command::MessageSend {
        thread: send.thread.clone(),
        text,
        attachments: Vec::new(),
        delivery,
    };
    let request = act.derived("send");
    match router::command(commander, request.clone(), command, agent_delivery()).await {
        Ok(reply) => {
            let (run, status) = match started(act, &send.thread, &reply, &request).await {
                Ok(started) => started,
                Err(done) => return done,
            };
            let status = match &reply {
                Reply::Queued { machine, .. } => {
                    format!("queued: {machine} is offline, and gets the message when it is back")
                }
                _ => status.to_owned(),
            };
            let queued = match &reply {
                Reply::MessageQueued { id } => Some(id.clone()),
                _ => None,
            };
            Done::kept(ToolResult::json(&json!({
                "thread": send.thread,
                "machine": target.machine,
                "run": run,
                "queued": queued,
                "hop": hop,
                "status": status,
            })))
        }
        Err(error) if error.code == ErrorCode::Conflict => Done::fresh(ToolResult::error(format!(
            "Thread {} on {} can't take a message now: {}. Wait for it, then send.",
            send.thread, target.machine, error.message
        ))),
        Err(error) => refused(error),
    }
}

/// How long `restart` waits for the turn it stopped to end.
const STOPPING: Duration = Duration::from_secs(15);

/// Waits, up to [`STOPPING`], until `thread` has no running run in the mirror.
async fn stopped(commander: &Arc<Commander>, thread: &ThreadId) {
    let deadline = Instant::now() + STOPPING;
    let mut ingests = commander.ingests();
    loop {
        ingests.borrow_and_update();
        let wanted = thread.clone();
        if !matches!(
            commander.read(move |core| running_run(core, &wanted)).await,
            Ok(Some(_))
        ) {
            return;
        }
        if !matches!(
            tokio::time::timeout_at(deadline.into(), ingests.changed()).await,
            Ok(Ok(()))
        ) {
            return;
        }
    }
}

/// The thread's running run, as the mirror has it.
pub(crate) fn running_run(core: &Core, thread: &ThreadId) -> crate::Result<Option<RunId>> {
    let Some(store) = core.thread_store(thread)? else {
        return Ok(None);
    };
    Ok(store
        .conn()
        .query_row(
            "SELECT id FROM runs WHERE thread = ?1 AND status = 'running' LIMIT 1",
            [thread.as_str()],
            |row| row.get::<_, String>(0),
        )
        .optional()?
        .map(RunId))
}

async fn interrupt(act: &Act, thread: &ThreadId) -> Done {
    if let Err(result) = reach(act, thread, Need::Operate).await {
        return result.into();
    }
    let wanted = thread.clone();
    let run = match act.commander.read(move |core| running_run(core, &wanted)).await {
        Ok(Some(run)) => run,
        Ok(None) => {
            return ToolResult::json(&json!({ "thread": thread, "status": "nothing was running" })).into();
        }
        Err(error) => return failed(error),
    };
    let command = Command::RunInterrupt {
        thread: thread.clone(),
        run: run.clone(),
    };
    match router::command(&act.commander, act.derived("interrupt"), command, Delivery::Now).await {
        Ok(_) => Done::kept(ToolResult::json(
            &json!({ "thread": thread, "run": run, "status": "stopped" }),
        )),
        Err(error) if error.code == ErrorCode::Conflict => {
            ToolResult::json(&json!({ "thread": thread, "status": "it had already finished" })).into()
        }
        Err(error) => refused(error),
    }
}

// Thread transfer (H9)
/// How long `move` waits for the move to finish before saying it goes on.
const MOVE_WAIT: std::time::Duration = std::time::Duration::from_secs(300);

/// `move`: the thread to another machine, waiting for the move to end.
async fn relocate(act: &Act, movement: Move) -> Done {
    if let Err(result) = reach(act, &movement.thread, Need::Operate).await {
        return result.into();
    }
    let Some(to) = movement.machine else {
        return ToolResult::error("Name the `machine` to move it to (see the machine tool).").into();
    };
    let command = Command::Transfer(ftll_protocol::transfer::Command::Move {
        thread: movement.thread.clone(),
        to,
        interrupt: movement.interrupt,
    });
    let started = match router::command(&act.commander, act.derived("move"), command, Delivery::Now).await {
        Ok(Reply::Transfer(ftll_protocol::transfer::Reply::Moving { transfer })) => transfer,
        Ok(other) => return failed(format!("the move was answered with {other:?}")),
        Err(error) => return refused(error),
    };
    let ended = crate::transfer::wait(&act.commander, &started, MOVE_WAIT).await;
    let current = ended.unwrap_or(started);
    let status = match current.step {
        ftll_protocol::transfer::Step::Done => "moved",
        ftll_protocol::transfer::Step::Failed => "failed; it stays where it was",
        _ => "still moving; `read` it or call `list` to see where it is",
    };
    let carried = match current.carried {
        Some(ftll_protocol::transfer::Carried::Session) => Some("its agent's session came along whole"),
        Some(ftll_protocol::transfer::Carried::Brief) => {
            Some("its agent there starts fresh with a brief of the conversation")
        }
        None => None,
    };
    let result = json!({
        "thread": current.thread,
        "from": current.from,
        "to": current.to,
        "status": status,
        "session": carried,
        "note": current.note,
        "error": current.error,
    });
    if current.step == ftll_protocol::transfer::Step::Failed {
        Done::fresh(ToolResult::error(result.to_string()))
    } else {
        Done::kept(ToolResult::json(&result))
    }
}

async fn organize(act: &Act, organize: Organize) -> Done {
    if let Err(result) = reach(act, &organize.thread, Need::Operate).await {
        return result.into();
    }
    let shelf = match organize.shelf {
        ShelfName::Active => Shelf::Active,
        ShelfName::Pinned => Shelf::Pinned,
        ShelfName::Settled => Shelf::Settled,
        ShelfName::Snoozed => Shelf::Snoozed {
            until: organize.until,
        },
        ShelfName::Archived => Shelf::Archived,
    };
    let command = Command::ThreadShelve {
        thread: organize.thread,
        shelf,
    };
    match router::command(&act.commander, act.derived("shelve"), command, Delivery::Now).await {
        Ok(reply) => Done::kept(agent::rendered(&reply)),
        Err(error) => refused(error),
    }
}

/// Reads a thread the way `wait` does, for a test.
#[doc(hidden)]
pub async fn settled(commander: &Arc<Commander>, waiter: &str, thread: &ThreadId) -> Option<bool> {
    let (waiter, thread) = (waiter.to_owned(), thread.clone());
    commander
        .read(move |core| {
            let log = core.thread_log(&thread)?.clone();
            let machine = core.machine_of(&log)?.clone();
            let found = core.mirror_store(&log)?.thread(&thread).ok().flatten()?;
            summary(core, &waiter, &found, &machine).ok().map(|s| s.settled())
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn summary(status: ThreadStatus, finished: Option<bool>) -> Summary {
        Summary {
            thread: "t1".into(),
            title: "Ping".into(),
            machine: "studio".into(),
            project: "p1".into(),
            status,
            run: finished.map(|_| "r1".into()),
            finished,
            last_message: Some("Done.\n```json\n{\"ok\": true}\n```".into()),
            note: None,
            schema: None,
        }
    }

    #[test]
    fn a_thread_settles_when_the_run_waited_for_finishes() {
        assert!(
            !summary(ThreadStatus::Idle, Some(false)).settled(),
            "its run isn't mirrored yet"
        );
        assert!(summary(ThreadStatus::Idle, Some(true)).settled());
        assert!(!summary(ThreadStatus::Running, None).settled());
        assert!(!summary(ThreadStatus::NeedsInput, None).settled());
        assert!(summary(ThreadStatus::Failed, None).settled());
    }

    #[test]
    fn a_structured_result_is_checked_against_its_schema() {
        let schema =
            json!({ "type": "object", "properties": { "ok": { "type": "boolean" } }, "required": ["ok"] });
        let shown = structured(summary(ThreadStatus::Idle, Some(true)), Some(&schema));
        assert!(!shown.error, "{}", shown.text);
        let shown: Value = serde_json::from_str(&shown.text).unwrap();
        assert_eq!(shown["output"], json!({ "ok": true }));
        let strict = json!({ "type": "object", "required": ["count"] });
        let refused = structured(summary(ThreadStatus::Idle, Some(true)), Some(&strict));
        assert!(
            refused.error && refused.text.contains("`count` is missing"),
            "{}",
            refused.text
        );
    }

    #[test]
    fn a_transcript_reads_as_entries() {
        let item = |ordinal, body| TurnItem {
            id: TurnItemId(format!("i{ordinal}")),
            thread: "t1".into(),
            run: None,
            ordinal,
            status: ItemStatus::Completed,
            body,
            parent: None,
            started_at: None,
            ended_at: None,
        };
        let items = [
            item(
                0,
                TurnItemBody::UserMessage {
                    text: "Reply with exactly: pong".into(),
                    attachments: Default::default(),
                },
            ),
            item(
                2,
                TurnItemBody::AssistantMessage {
                    text: "pong".into(),
                    streaming: false,
                },
            ),
        ];
        let text = render(&summary(ThreadStatus::Idle, None), &items, Some(0));
        assert_eq!(
            text,
            "Thread t1 \"Ping\" on studio (idle).\n(Earlier entries: read with `before` 0.)\n- User: Reply with exactly: pong\n- Assistant: pong\n"
        );
        assert!(clip(&"x".repeat(ENTRY_MAX + 5)).ends_with(" …"));
    }
}
