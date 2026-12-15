//! `ftll_chief`, run here for the thread the link named, which must be one of the chief's own.

use ftll_mcp::tools::chief::{Args, NAME, USAGE};
use ftll_mcp::tools::parse;
use ftll_protocol::tool::ToolResult;
use rusqlite::params;
use serde_json::json;

use crate::tools::{BoxFuture, Ctx, Done, Handler};

pub struct ChiefTool;

impl Handler for ChiefTool {
    fn name(&self) -> &'static str {
        NAME
    }

    fn run<'a>(&'a self, ctx: &'a Ctx, arguments: serde_json::Value) -> BoxFuture<'a, Done> {
        Box::pin(async move {
            match parse::<Args>(&arguments, USAGE) {
                Ok(args) => run(ctx, args).await,
                Err(result) => result.into(),
            }
        })
    }
}

fn failed(error: impl std::fmt::Display) -> Done {
    Done::fresh(ToolResult::error(format!("FTLL's commander failed: {error}")))
}

async fn run(ctx: &Ctx, args: Args) -> Done {
    let thread = ctx.caller.id().clone();
    let chief = ctx
        .commander
        .read(move |core| super::is_chief(core.conn(), &thread))
        .await;
    match chief {
        Ok(true) => {}
        Ok(false) => return Done::fresh(ToolResult::error("ftll_chief is Commander's own tool.")),
        Err(error) => return failed(error),
    }
    match args {
        Args::Today => match ctx.commander.read(|core| super::today(core, core.now())).await {
            Ok(today) => Done::fresh(ToolResult::json(&today)),
            Err(error) => failed(error),
        },
        Args::Activity { limit } => {
            let limit = i64::from(limit.unwrap_or(20).clamp(1, 100));
            let rows = ctx
                .commander
                .read(move |core| {
                    let mut statement = core.conn().prepare(
                        "SELECT action, target, summary, reason, outcome, at FROM chief_audit ORDER BY id DESC LIMIT ?1",
                    )?;
                    let rows = statement.query_map(params![limit], |r| {
                        Ok(json!({
                            "action": r.get::<_, String>(0)?,
                            "target": r.get::<_, Option<String>>(1)?,
                            "summary": r.get::<_, String>(2)?,
                            "reason": r.get::<_, String>(3)?,
                            "outcome": r.get::<_, String>(4)?,
                            "at": r.get::<_, i64>(5)?,
                        }))
                    })?;
                    rows.collect::<rusqlite::Result<Vec<_>>>()
                })
                .await;
            match rows {
                Ok(rows) => Done::fresh(ToolResult::json(&json!({ "activity": rows }))),
                Err(error) => failed(error),
            }
        }
    }
}
