//! `ftll_machine`: the machines in the registry, with status and load; one machine's status; and
//! its one-command actions. Also answers `machines`, its name before M1.

use ftll_mcp::tools::commands;
use ftll_mcp::tools::machines::{Action, Listed, NAME, OLD_NAME, action};
use ftll_protocol::machine::MachineStatus;
use ftll_protocol::tool::ToolResult;
use serde_json::{Value, json};

use super::agent::{self, Act, Agent, AgentTool};
use super::{BoxFuture, Done};

/// The most of a machine's threads `status` lists.
const THREADS_MAX: usize = 50;

pub struct MachinesTool {
    pub name: &'static str,
}

impl MachinesTool {
    pub const NEW: Self = Self { name: NAME };
    pub const OLD: Self = Self { name: OLD_NAME };
}

impl AgentTool for MachinesTool {
    fn name(&self) -> &'static str {
        self.name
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
            match action(&arguments) {
                Ok(Action::List) => list(act).await,
                Ok(Action::Status { machine }) => status(act, machine).await,
                Err(result) => result.into(),
            }
        })
    }
}

async fn list(act: &Act) -> Done {
    let (mut machines, values) = act
        .commander
        .read(|core| (core.machines(), crate::settings::store::load(core.conn())))
        .await;
    // Build hosts and device mirrors (F1): roles and labels beside each machine.
    let values = values.unwrap_or_default();
    machines.sort_by(|a, b| a.id.cmp(&b.id));
    let mine = match &act.agent {
        Agent::Thread(caller) => Some(caller.machine.clone()),
        Agent::Outside(_) => None,
    };
    let listed: Vec<Listed> = machines
        .into_iter()
        .map(|machine| {
            let host = act.commander.fleet().host(&machine.id, &values);
            Listed {
                runs_threads: host.roles.threads,
                thread_slots: host.roles.thread_slots,
                running_threads: machine.load.map_or(0, |load| load.running_threads),
                draining: host.roles.cordon,
                build_host: host.roles.build,
                device_host: host.roles.devices,
                labels: host.labels.iter().map(ToString::to_string).collect(),
                unavailable: host
                    .capabilities
                    .iter()
                    .filter(|c| c.state == ftll_protocol::fleet::CapState::Unavailable)
                    .map(|c| match &c.reason {
                        Some(why) => format!("{}: {why}", c.key),
                        None => c.key.clone(),
                    })
                    .collect(),
                yours: Some(&machine.id) == mine.as_ref(),
                online: machine.status == MachineStatus::Online,
                running_runs: machine.load.map(|load| load.running_runs).unwrap_or_default(),
                id: machine.id.0,
                name: machine.name,
                os: machine.os,
            }
        })
        .collect();
    ToolResult::json(&json!({ "machines": listed })).into()
}

async fn status(act: &Act, wanted: ftll_protocol::MachineId) -> Done {
    let id = wanted.clone();
    let found = act
        .commander
        .read(move |core| {
            let machine = core.machines().into_iter().find(|m| m.id == id)?;
            let threads: Vec<Value> = core
                .shell_snapshot()
                .ok()?
                .threads
                .into_iter()
                .filter(|thread| core.thread_machine(&thread.id).ok().as_ref() == Some(&id))
                .take(THREADS_MAX)
                .map(|thread| {
                    json!({
                        "thread": thread.id,
                        "title": thread.title,
                        "project": thread.project,
                        "status": thread.status,
                    })
                })
                .collect();
            Some((machine, threads))
        })
        .await;
    let Some((mut machine, threads)) = found else {
        return ToolResult::error(format!(
            "There is no machine {wanted}. The machine tool's `list` has them."
        ))
        .into();
    };
    machine.route = act.commander.route_of(&machine.id);
    let machine = agent::redacted(serde_json::to_value(&machine).unwrap_or_default());
    ToolResult::json(&json!({ "machine": machine, "threads": threads })).into()
}
