//! `ftll_device` (F1): simulators and emulators leased to the calling thread through its device
//! hosts' Simlock ([`crate::devices`]). The caller is the thread the call comes from.

use ftll_mcp::tools::devices::{Action, NAME, action};
use ftll_protocol::fleet::{self, DeviceAsk};
use ftll_protocol::tool::ToolResult;
use ftll_protocol::{ErrorCode, MachineId, RpcError};
use serde_json::json;

use super::{BoxFuture, Ctx, Done, Handler};
use crate::devices;

pub struct DeviceTool;

fn failed(error: RpcError) -> Done {
    Done::fresh(ToolResult::error(error.message))
}

impl Handler for DeviceTool {
    fn name(&self) -> &'static str {
        NAME
    }

    fn run<'a>(&'a self, ctx: &'a Ctx, arguments: serde_json::Value) -> BoxFuture<'a, Done> {
        Box::pin(async move {
            let action = match action(&arguments) {
                Ok(action) => action,
                Err(result) => return result.into(),
            };
            let commander = &ctx.commander;
            let thread = ctx.caller.id();
            match action {
                Action::Hosts => {
                    let hosts: Vec<_> = devices::hosts(commander)
                        .await
                        .into_iter()
                        .map(|(id, host)| {
                            json!({
                                "host": id,
                                "labels": host.labels.iter().map(ToString::to_string).collect::<Vec<_>>(),
                                "problems": host.problems,
                            })
                        })
                        .collect();
                    if hosts.is_empty() {
                        return ToolResult::json(&json!({
                            "hosts": [],
                            "note": "No device host is online. The user turns on Devices for a Mac with Xcode or a machine with the Android SDK on the Machines screen.",
                        }))
                        .into();
                    }
                    ToolResult::json(&json!({ "hosts": hosts })).into()
                }
                Action::Status => match devices::of(commander, thread).await {
                    Some(lease) => ToolResult::json(&json!({ "lease": lease })).into(),
                    None => ToolResult::json(&json!({ "lease": null })).into(),
                },
                Action::Lease {
                    platform,
                    model,
                    os,
                    host,
                    physical,
                    labels,
                } => {
                    let wants = match labels
                        .iter()
                        .map(|l| fleet::Want::parse(l))
                        .collect::<Result<Vec<_>, _>>()
                    {
                        Ok(wants) => wants,
                        Err(error) => return failed(RpcError::new(ErrorCode::BadRequest, error)),
                    };
                    let ask = DeviceAsk {
                        platform,
                        model,
                        os,
                        physical,
                    };
                    match devices::lease(
                        commander,
                        thread,
                        &ctx.caller.machine,
                        ask,
                        host.map(MachineId),
                        &wants,
                    )
                    .await
                    {
                        Ok(lease) => {
                            let ran_on = devices::ran_on(commander, &lease, &ctx.caller.machine).await;
                            Done::kept(ToolResult::json(&json!({
                                "lease": lease,
                                "ran_on": ran_on,
                                "note": "Held while this thread works; the user can watch it live in FTLL.",
                            })))
                        }
                        Err(error) => failed(error),
                    }
                }
                Action::Release => match devices::of(commander, thread).await {
                    Some(lease) => match devices::release(commander, &lease.id).await {
                        Ok(()) => Done::kept(ToolResult::json(&json!({ "released": lease.id }))),
                        Err(error) => failed(error),
                    },
                    None => ToolResult::json(&json!({ "released": null })).into(),
                },
                Action::Run { tool, args } => {
                    if !fleet::RUN_TOOLS.contains(&tool.as_str()) {
                        return failed(RpcError::new(
                            ErrorCode::BadRequest,
                            "`tool` is simctl, adb or devicectl",
                        ));
                    }
                    match devices::run_on(commander, thread, tool, args).await {
                        Ok(ran) => Done::kept(ToolResult::json(&json!(ran))),
                        Err(error) => failed(error),
                    }
                }
            }
        })
    }
}
