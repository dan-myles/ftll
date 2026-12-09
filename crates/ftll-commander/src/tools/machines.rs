//! `ftll_machines`: the machines in the registry, with status and load.

use ftll_mcp::tools::machines::{Args, Listed, NAME, USAGE};
use ftll_mcp::tools::parse;
use ftll_protocol::machine::MachineStatus;
use ftll_protocol::tool::ToolResult;
use serde_json::json;

use super::{BoxFuture, Ctx, Done, Handler};

pub struct MachinesTool;

impl Handler for MachinesTool {
    fn name(&self) -> &'static str {
        NAME
    }

    fn run<'a>(&'a self, ctx: &'a Ctx, arguments: serde_json::Value) -> BoxFuture<'a, Done> {
        Box::pin(async move {
            if let Err(result) = parse::<Args>(&arguments, USAGE) {
                return result.into();
            }
            let mut machines = ctx.commander.read(|core| core.machines()).await;
            machines.sort_by(|a, b| a.id.cmp(&b.id));
            let listed: Vec<Listed> = machines
                .into_iter()
                .map(|machine| Listed {
                    yours: machine.id == ctx.caller.machine,
                    online: machine.status == MachineStatus::Online,
                    running_runs: machine.load.map(|load| load.running_runs).unwrap_or_default(),
                    id: machine.id.0,
                    name: machine.name,
                    os: machine.os,
                })
                .collect();
            ToolResult::json(&json!({ "machines": listed })).into()
        })
    }
}
