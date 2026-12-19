//! Who calls a tool, and the one check every action that sends a protocol command passes (unit
//! M1, "MCP for everything").
//!
//! - **An agent in a thread** ([`Agent::Thread`]): its satellite resolved the thread from the
//!   session OpenCode named, and the commander checked the thread is that satellite's
//!   ([`super::Caller`]). It reads its own project's threads, acts on itself and the threads it
//!   launched, and messages any thread it may read. Decisions that are the user's (approvals,
//!   runtime modes, trust, the Inbox) and admin changes are never a thread's.
//! - **An agent outside FTLL** ([`Agent::Outside`]): Claude Code, Codex or a script, on a paired
//!   device (`ftll mcp`, `ftll call`, the commander's `/mcp`). The device's token names it and its
//!   scopes decide, exactly as for the app: [`crate::auth::required`] of the same command.
//!
//! Arguments never name the caller. A tool action that is one command builds it from the agent's
//! arguments ([`ftll_mcp::tools::commands`]), passes [`allow`], and goes through the router under
//! an id derived from the call's, so a resend runs it once.

use std::sync::Arc;

use ftll_mcp::tools::commands::{self, Row};
use ftll_protocol::machine::{DeviceId, Scope};
use ftll_protocol::placement::{Delivery, Target};
use ftll_protocol::tool::ToolResult;
use ftll_protocol::{Command, ErrorCode, Reply, Request, RequestId, RpcError, ThreadId};
use serde_json::Value;

use super::access::{self, Need};
use super::{BoxFuture, Caller, Done};
use crate::Commander;
use crate::server::router;

/// An agent outside FTLL, as its device's token names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outside {
    /// The device's name: the agent's name in attributions and its mailbox, `agent:<name>`.
    pub name: String,
    /// The paired device; `None` for this machine's owner (the local token).
    pub device: Option<DeviceId>,
    pub scopes: Vec<Scope>,
}

impl Outside {
    pub fn has(&self, scope: Scope) -> bool {
        self.device.is_none() || self.scopes.contains(&scope)
    }

    /// Where messages to it go, and how threads name it: `agent:<name>`.
    pub fn address(&self) -> String {
        format!("{}{}", ftll_mcp::tools::thread::AGENT_PREFIX, self.name)
    }
}

/// Whoever is calling. A thread's caller is large, but there is one per call.
#[derive(Debug, Clone, PartialEq)]
#[expect(
    clippy::large_enum_variant,
    reason = "one caller per tool call, never held in bulk: boxing would only cost a hop"
)]
pub enum Agent {
    Thread(Caller),
    Outside(Outside),
}

impl Agent {
    /// The caller as tables and attributions name it: the thread's id, or `agent:<name>`.
    pub fn key(&self) -> String {
        match self {
            Agent::Thread(caller) => caller.id().0.clone(),
            Agent::Outside(outside) => outside.address(),
        }
    }

    pub fn thread(&self) -> Option<&Caller> {
        match self {
            Agent::Thread(caller) => Some(caller),
            Agent::Outside(_) => None,
        }
    }
}

/// One call being run, by whoever.
pub struct Act {
    pub commander: Arc<Commander>,
    pub agent: Agent,
    pub request: RequestId,
    pub decision_card: Option<Box<ftll_protocol::queue::Decision>>,
}

impl Act {
    /// The id of the `step`th command this call routes: the same on every rerun of the call.
    pub fn derived(&self, step: &str) -> RequestId {
        RequestId(format!("{}/{step}", self.request))
    }
}

/// A tool that runs for any agent, in a thread or outside FTLL.
pub trait AgentTool: Send + Sync + 'static {
    /// Its name in the `ftll` server.
    fn name(&self) -> &'static str;

    fn run<'a>(&'a self, act: &'a Act, arguments: Value) -> BoxFuture<'a, Done>;
}

/// Commands a thread's agent never sends, even to itself: they are the user's to decide.
const USER_ONLY: &[&str] = &[
    // A project change shares a private transcript across the caller's project boundary.
    "thread.move_project",
    "thread.login_set",
    "approval.respond",
    "question.respond",
    "thread.runtime_mode.set",
    "thread.grant.revoke",
    "project.trust.set",
    "files.open",
];

/// Commands a thread's agent may send to the threads it launched, but not to its own.
const NOT_ON_ITSELF: &[&str] = &[
    "thread.delete",
    "thread.clear",
    "thread.rewind",
    "thread.compact",
    "git.worktree_remove",
];

/// A command's wire name.
pub fn name_of(command: &Command) -> String {
    serde_json::to_value(command)
        .ok()
        .and_then(|value| value.get("command")?.as_str().map(str::to_owned))
        .unwrap_or_else(|| "that command".into())
}

fn scope_name(scope: Scope) -> &'static str {
    scope.name()
}

/// Whether `act`'s agent may send `command`: the same scope the app's device would need, and for
/// a thread's agent, a target within its reach.
pub async fn allow(act: &Act, command: &Command) -> Result<(), ToolResult> {
    if matches!(
        command,
        Command::Memory(
            ftll_protocol::hub::memory::Command::HabitAdd { .. }
                | ftll_protocol::hub::memory::Command::HabitEdit { .. }
        ) | Command::Dream(ftll_protocol::hub::dream::Command::Stop { .. })
    ) {
        return Err(ToolResult::error(
            "Only a person can edit habits or stop a dream. Agents can propose habits through project_memory.",
        ));
    }
    if matches!(
        command,
        Command::Board(
            ftll_protocol::hub::board::Command::ReviewChanges { .. }
                | ftll_protocol::hub::board::Command::ReviewGrant { .. }
        )
    ) || matches!(command, Command::Queue(ftll_protocol::queue::Command::Answer { entry, .. })
        if entry.starts_with("board:grant:"))
    {
        return Err(ToolResult::error(
            "Only a person can request changes or grant another review round.",
        ));
    }
    if matches!(command, Command::Hub(ftll_protocol::hub::Command::Pause { .. })) {
        return Err(ToolResult::error(
            "Only a person can pause or resume a project swarm.",
        ));
    }
    // The decision belongs to a person, including on devices that can operate the fleet.
    if matches!(command, Command::Queue(ftll_protocol::queue::Command::Answer { entry, .. })
        if entry.starts_with("autopilot:"))
        || matches!(
            command,
            Command::Autopilot(
                ftll_protocol::autopilot::Command::Candidate { .. }
                    | ftll_protocol::autopilot::Command::Configure { .. }
                    | ftll_protocol::autopilot::Command::PauseAll { .. }
            )
        )
    {
        return Err(ToolResult::error(
            "Only a person can answer an Autopilot decision or change its policy.",
        ));
    }
    if matches!(command, Command::Captain(c) if c.changes_repositories()) {
        return Err(ToolResult::error(
            "Only a person can change a swarm’s repositories.",
        ));
    }
    if matches!(command, Command::Queue(ftll_protocol::queue::Command::Answer { entry, .. }) if entry.starts_with("cleanup:"))
        || matches!(
            command,
            Command::Feedback(ftll_protocol::feedback::Command::Cleanup { .. })
        )
    {
        return Err(ToolResult::error(
            "Only a person can authorize automatic issue cleanup.",
        ));
    }
    // An agent may request a command, never grant its own or another thread's shell access.
    let approval = match command {
        Command::Tool(ftll_protocol::tool::Command::Answer { question, .. }) => Some(question.as_str()),
        Command::Queue(ftll_protocol::queue::Command::Answer { entry, .. }) => entry.strip_prefix("ask:"),
        _ => None,
    };
    if approval.is_some_and(|id| id.starts_with("vault:") || id.starts_with("build:")) {
        return Err(ToolResult::error("Only the user can approve a shell command."));
    }
    // A tool may ask for a push, but only a client or the Inbox can approve its hooks.
    let answers_push = match command {
        Command::Tool(ftll_protocol::tool::Command::Answer { question, .. }) => {
            question.as_str().starts_with("push:")
        }
        Command::Queue(ftll_protocol::queue::Command::Answer { entry, .. }) => entry.starts_with("ask:push:"),
        _ => false,
    };
    if answers_push
        || matches!(
            command,
            Command::GitAction {
                approved_hooks: Some(_),
                ..
            } | Command::Repo(ftll_protocol::repo::Command::GitPublish {
                approved_hooks: Some(_),
                ..
            })
        )
    {
        return Err(ToolResult::error("Only the user can approve Git push hooks."));
    }
    // The Chief of Staff (C1): what only the commander itself may send.
    if matches!(command, Command::Queue(ftll_protocol::queue::Command::Answer {entry, ..}) if entry.starts_with("chief:") || entry.starts_with("choice:"))
    {
        return Err(ToolResult::error(
            "Only a person can answer a Construct approval.",
        ));
    }
    if let Some(refusal) = crate::chief::outside_refusal(command) {
        return Err(ToolResult::error(refusal.message));
    }
    if matches!(command, Command::Queue(ftll_protocol::queue::Command::Answer {entry, ..}) if entry.starts_with("idea:"))
    {
        return Err(ToolResult::error(
            "Only a person can pick the swarm for an ambiguous idea.",
        ));
    }
    if matches!(
        command,
        Command::Chief(
            ftll_protocol::chief::Command::Review { .. } | ftll_protocol::chief::Command::UndoIdea { .. }
        )
    ) {
        return Err(ToolResult::error(
            "Only you can review Construct’s memory proposals or withdraw an idea.",
        ));
    }
    // The app signs Drive commands as the user. An MCP command must never borrow
    // that signature for Commander's human-edited files.
    if let Command::Captain(ftll_protocol::captain::Command::DriveWrite { captain, path, .. }) = command
        && captain.as_str() == crate::chief::ID
        && matches!(
            path.as_str(),
            ftll_protocol::captain::AGENTS | ftll_protocol::chief::PROFILE
        )
    {
        return Err(ToolResult::error(
            "Only you can edit Construct’s profile and standing orders.",
        ));
    }
    let need = crate::auth::required(&Request::Command(command.clone()));
    let caller = match &act.agent {
        Agent::Outside(outside) => {
            return if outside.has(need) {
                Ok(())
            } else {
                Err(ToolResult::error(format!(
                    "This device ({}) may not {}: that needs the {} scope. Pair it again with `ftll pair --agent {} \
                     --scopes read,operate` (or admin) on the construct to allow it.",
                    outside.name,
                    crate::auth::scopes::describe(&Request::Command(command.clone()))
                        .trim_start_matches("send "),
                    scope_name(need),
                    outside.name
                )))
            };
        }
        Agent::Thread(caller) => caller.clone(),
    };
    let name = name_of(command);
    // The Chief of Staff (C1): what Commander may not do alone becomes a decision for the user,
    // showing the exact command; what only the user may answer stays refused.
    if need != Scope::Read
        && !USER_ONLY.contains(&name.as_str())
        && crate::chief::decide::needs_asking(&name, need == Scope::Admin)
    {
        let thread = caller.id().clone();
        let (request, command) = (act.request.clone(), command.clone());
        let card = act.decision_card.clone();
        let asked = act
            .commander
            .with(move |inner| {
                if !crate::chief::is_chief(inner.core.conn(), &thread)? {
                    return Ok::<_, crate::Error>(None);
                }
                if let Some(why) = crate::chief::guard::paused(inner.core.conn())? {
                    return Ok(Some(Err(format!(
                        "Construct is paused ({why}); it asks for nothing until a person resumes it."
                    ))));
                }
                let now = inner.core.now();
                let Some(mut card) = card else {
                    return Ok(Some(Err(format!(
                        "Before asking for approval, supply a question and explain Approve and Decline. {}",
                        ftll_mcp::tools::decision::USAGE
                    ))));
                };
                if let Err(error) = ftll_mcp::tools::decision::check(
                    &mut card,
                    None,
                    &[
                        crate::chief::decide::APPROVE.into(),
                        crate::chief::decide::DECLINE.into(),
                    ],
                ) {
                    return Ok(Some(Err(error.text)));
                }
                let mut id = 0;
                inner.core.write(Vec::new(), |tx| {
                    id = crate::chief::decide::ask(tx, &request, &command, &thread, &card, now)?;
                    crate::chief::guard::audit(
                        tx,
                        &request,
                        &name_of(&command),
                        None,
                        &format!("asked the user (decision {id})"),
                        now,
                    )
                })?;
                inner.core.queue_signal().bump();
                Ok(Some(Ok(id)))
            })
            .await;
        match asked {
            Ok(Some(Ok(id))) => {
                return Err(ToolResult::error(format!(
                    "Asked the user: `{name}` is theirs to approve (decision chief:{id}). It shows them the exact \
command and your reason. You'll hear their answer as an inbox event; don't ask again."
                )));
            }
            Ok(Some(Err(why))) => return Err(ToolResult::error(why)),
            Ok(None) => {}
            Err(error) => return Err(ToolResult::error(format!("FTLL's construct failed: {error}"))),
        }
    }
    if need == Scope::Admin {
        return Err(ToolResult::error(format!(
            "`{name}` changes FTLL for the whole fleet, which only the user (or an agent on a device they gave the \
             admin scope) can do. Ask the user with ask_user if it is needed."
        )));
    }
    if USER_ONLY.contains(&name.as_str()) {
        return Err(ToolResult::error(format!(
            "`{name}` is the user's to decide, not an agent's. Ask the user with ask_user if it is needed."
        )));
    }
    if let Target::Thread(thread) = command.target()
        && thread == caller.id()
        && NOT_ON_ITSELF.contains(&name.as_str())
    {
        return Err(ToolResult::error(format!(
            "`{name}` can't be done to your own thread while you run in it."
        )));
    }
    let reach = match command.target() {
        Target::Thread(thread) => Reach::Thread(thread.clone()),
        Target::Project(project) => Reach::Project(project.clone()),
        Target::Fleet if need == Scope::Read => return Ok(()),
        Target::Commander if need == Scope::Read => return Ok(()),
        _ => Reach::Elsewhere,
    };
    let refusal = |what: &str| {
        ToolResult::error(format!(
            "`{name}` would act on {what}, outside what this thread may change: itself, the threads it launched and \
             its own project."
        ))
    };
    // The Chief of Staff (C1): the chief's own sessions read across every project, and act in any
    // project or on any thread, unless paused; each act is an audit row with its reason. Its crew
    // has an ordinary thread's reach.
    let thread = caller.id().clone();
    let chief = act
        .commander
        .read(move |core| crate::chief::is_chief(core.conn(), &thread))
        .await
        .unwrap_or(false);
    if chief && need == Scope::Read {
        return Ok(());
    }
    if chief {
        let target = match command.target() {
            Target::Thread(thread) => Some(thread.to_string()),
            Target::Project(project) => Some(project.to_string()),
            _ => None,
        };
        let (request, action) = (act.request.clone(), name.clone());
        let outcome: Result<(), String> = act
            .commander
            .with(move |inner| {
                let now = inner.core.now();
                let verdict = match crate::chief::guard::paused(inner.core.conn()) {
                    Ok(Some(why)) => Err(format!(
                        "Construct is paused ({why}); it starts and changes nothing until a person resumes it."
                    )),
                    Ok(None) if target.is_none() => Err(format!(
                        "`{action}` acts on the whole fleet; Construct asks the user for that instead."
                    )),
                    Ok(None) => Ok(()),
                    Err(error) => Err(format!("FTLL's construct failed: {error}")),
                };
                let outcome = match &verdict {
                    Ok(()) => "allowed".to_owned(),
                    Err(why) => format!("refused: {why}"),
                };
                let _ = inner.core.write(Vec::new(), |tx| {
                    crate::chief::guard::audit(tx, &request, &action, target.as_deref(), &outcome, now)
                });
                verdict
            })
            .await;
        return outcome.map_err(ToolResult::error);
    }
    match reach {
        Reach::Thread(thread) => {
            let wanted = match need {
                Scope::Read => Need::Read,
                _ => Need::Operate,
            };
            let caller = caller.clone();
            act.commander
                .read(move |core| access::target(core, &caller, &thread, wanted).map(|_| ()))
                .await
        }
        Reach::Project(project) if project == *caller.project() => Ok(()),
        Reach::Project(project) => Err(refusal(&format!("project {project}"))),
        Reach::Elsewhere => Err(refusal("the fleet as a whole")),
    }
}

enum Reach {
    Thread(ThreadId),
    Project(ftll_protocol::ProjectId),
    Elsewhere,
}

/// Runs a one-command action: builds the command from `arguments`, checks it, sends it.
pub async fn passthrough(act: &Act, row: &Row, arguments: &Value) -> Done {
    let json = commands::command_json(row, arguments);
    let command: Command = match serde_json::from_value(json) {
        Ok(command) => command,
        Err(error) => {
            return Done::fresh(ToolResult::error(format!(
                "Those arguments don't make `{}`: {error}. See the tool's description for what `{}` takes.",
                row.command, row.action
            )));
        }
    };
    run(act, command, row.action).await
}

/// Checks `command` and sends it as the app would, under an id derived from the call's.
pub async fn run(act: &Act, command: Command, step: &str) -> Done {
    if let Err(result) = allow(act, &command).await {
        return Done::fresh(result);
    }
    let changes = crate::auth::required(&Request::Command(command.clone())) != Scope::Read;
    let retry = matches!(
        &command,
        Command::GitAction { .. } | Command::Repo(ftll_protocol::repo::Command::GitPublish { .. })
    )
    .then(|| command.clone());
    let mut reply = match command {
        Command::Autopilot(cmd @ ftll_protocol::autopilot::Command::On { .. }) => {
            crate::autopilot::apply(&act.commander, act.derived(step), cmd, true).await
        }
        _ => router::command(&act.commander, act.derived(step), command, Delivery::Now).await,
    };
    if let Ok(Reply::PushHooks { hooks }) = &reply
        && let Some(mut command) = retry
    {
        let Some(caller) = act.agent.thread() else {
            return Done::fresh(ToolResult::error(
                "This push would run Git hooks. Review and push in FTLL.",
            ));
        };
        let choice = if caller.thread.runtime_mode == ftll_protocol::RuntimeMode::FullAccess {
            ftll_protocol::git::HookChoice::Once
        } else {
            match super::ask::approve_push(act, caller, hooks).await {
                Ok(choice) => choice,
                Err(error) => return Done::kept(error),
            }
        };
        if let Command::GitAction { reviewed, .. } = &mut command
            && let Some(preview) = &hooks.preview
        {
            *reviewed = Some(preview.digest.clone());
        }
        match &mut command {
            Command::GitAction { approved_hooks, .. }
            | Command::Repo(ftll_protocol::repo::Command::GitPublish { approved_hooks, .. }) => {
                *approved_hooks = Some(ftll_protocol::git::HookApproval {
                    digest: hooks.digest.clone(),
                    choice,
                })
            }
            _ => unreachable!(),
        }
        reply = router::command(
            &act.commander,
            act.derived("approved-push"),
            command,
            Delivery::Now,
        )
        .await;
    }
    match reply {
        Ok(reply) => {
            let result = rendered(&reply);
            if changes {
                Done::kept(result)
            } else {
                Done::fresh(result)
            }
        }
        Err(error) => Done::fresh(refused(error)),
    }
}

/// A routed command's error, for the agent.
pub fn refused(error: RpcError) -> ToolResult {
    let text = match error.code {
        ErrorCode::Unreachable => format!("{} Nothing ran; call again in a moment.", error.message),
        ErrorCode::Forbidden => format!("FTLL refused it: {}", error.message),
        _ => error.message,
    };
    ToolResult::error(text)
}

/// Fields whose values are secrets, left out of everything a tool returns.
const SECRET_FIELDS: &[&str] = &[
    "secret",
    "token",
    "password",
    "api_key",
    "apiKey",
    "access_token",
    "refresh_token",
];

/// `value` with every secret field's value replaced, at any depth.
pub fn redacted(mut value: Value) -> Value {
    fn walk(value: &mut Value) {
        match value {
            Value::Object(map) => {
                for (key, inner) in map.iter_mut() {
                    if SECRET_FIELDS.contains(&key.as_str()) && !inner.is_null() {
                        *inner = Value::String("(kept out of tool results)".into());
                    } else {
                        walk(inner);
                    }
                }
            }
            Value::Array(items) => items.iter_mut().for_each(walk),
            _ => {}
        }
    }
    walk(&mut value);
    value
}

/// A reply as an agent reads it: its JSON, secrets left out.
pub fn rendered(reply: &Reply) -> ToolResult {
    match serde_json::to_value(reply) {
        Ok(Value::Object(mut map)) if map.len() == 1 && map.contains_key("reply") => {
            // `Accepted`: say so plainly.
            map.insert("ok".into(), Value::Bool(true));
            ToolResult::json(&Value::Object(map))
        }
        Ok(value) => ToolResult::json(&redacted(value)),
        Err(error) => ToolResult::error(format!("FTLL could not encode the reply: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn secrets_never_reach_an_agent() {
        let value = redacted(json!({
            "automation": { "id": "a1", "secret": "s3cr3t", "hooks": [{ "token": "t" }] },
            "key": "agents.default_model"
        }));
        let text = value.to_string();
        assert!(!text.contains("s3cr3t") && !text.contains("\"t\""), "{text}");
        assert_eq!(value["key"], "agents.default_model");
    }
}
