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
    Done::fresh(ToolResult::error(format!("FTLL's construct failed: {error}")))
}

async fn run(ctx: &Ctx, args: Args) -> Done {
    let thread = ctx.caller.id().clone();
    let chief = ctx
        .commander
        .read(move |core| super::is_chief(core.conn(), &thread))
        .await;
    match chief {
        Ok(true) => {}
        Ok(false) => return Done::fresh(ToolResult::error("ftll_chief is Construct's own tool.")),
        Err(error) => return failed(error),
    }
    match args {
        Args::Today => match ctx.commander.read(|core| super::today(core, core.now())).await {
            Ok(today) => Done::fresh(ToolResult::json(&today)),
            Err(error) => failed(error),
        },
        Args::Errand(spec) => match super::errand::start(&ctx.commander, ctx.request.clone(), spec).await {
            Ok(id) => Done::kept(ToolResult::json(
                &json!({ "id": id, "result": format!("errands/{id}.md") }),
            )),
            Err(error) => Done::kept(ToolResult::error(error.message)),
        },
        Args::Activity { limit } => {
            let limit = i64::from(limit.unwrap_or(20).clamp(1, 100));
            let rows = ctx
                .commander
                .read(move |core| super::activity(core.conn(), limit))
                .await;
            match rows {
                Ok(rows) => Done::fresh(ToolResult::json(&json!({ "activity": rows }))),
                Err(error) => failed(error),
            }
        }
        Args::FollowUp {
            what,
            owner,
            check_in_minutes,
        } => {
            if what.trim().is_empty() {
                return Done::fresh(ToolResult::error("`what` is empty."));
            }
            let every = i64::from(check_in_minutes.unwrap_or(60).clamp(5, 10_080)) * 60_000;
            let request = ctx.request.clone();
            let added = ctx
                .commander
                .with(move |inner| {
                    let now = inner.core.now();
                    let mut id = 0;
                    inner.core.write(Vec::new(), |tx| {
                        tx.execute(
                            "INSERT INTO chief_followups (what, owner, check_at, state, at, every) VALUES (?1, ?2, ?3, 'open', ?4, ?5)",
                            params![what.trim(), owner, now + every, now, every],
                        )?;
                        id = tx.last_insert_rowid();
                        super::guard::audit(tx, &request, "follow_up", None, &format!("follow-up {id} added"), now)
                    })?;
                    Ok::<_, crate::Error>(id)
                })
                .await;
            match added {
                Ok(id) => Done::kept(ToolResult::json(&json!({ "follow_up": id }))),
                Err(error) => failed(error),
            }
        }
        Args::FollowUps => {
            let rows = ctx
                .commander
                .read(|core| {
                    let mut statement = core.conn().prepare(
                        "SELECT id, what, owner, check_at, checks FROM chief_followups WHERE state = 'open' ORDER BY check_at LIMIT 100",
                    )?;
                    let rows = statement.query_map([], |r| {
                        Ok(json!({
                            "id": r.get::<_, i64>(0)?,
                            "what": r.get::<_, String>(1)?,
                            "owner": r.get::<_, Option<String>>(2)?,
                            "check_at": r.get::<_, i64>(3)?,
                            "checks": r.get::<_, i64>(4)?,
                        }))
                    })?;
                    rows.collect::<rusqlite::Result<Vec<_>>>()
                })
                .await;
            match rows {
                Ok(rows) => Done::fresh(ToolResult::json(&json!({ "follow_ups": rows }))),
                Err(error) => failed(error),
            }
        }
        Args::CloseFollowUp { id } => {
            let request = ctx.request.clone();
            let closed = ctx
                .commander
                .with(move |inner| {
                    let now = inner.core.now();
                    inner.core.write(Vec::new(), |tx| {
                        tx.execute("UPDATE chief_followups SET state = 'closed' WHERE id = ?1", [id])?;
                        super::guard::audit(
                            tx,
                            &request,
                            "close_follow_up",
                            None,
                            &format!("follow-up {id} closed"),
                            now,
                        )
                    })
                })
                .await;
            match closed {
                Ok(_) => Done::kept(ToolResult::json(&json!({ "closed": id }))),
                Err(error) => failed(error),
            }
        }
        Args::Decide {
            question,
            options,
            recommended,
            reason: _,
        } => {
            let (request, thread) = (ctx.request.clone(), ctx.caller.id().clone());
            let options: Vec<super::choice::Choice> = options
                .into_iter()
                .map(|o| super::choice::Choice {
                    title: o.title,
                    changes: o.changes,
                })
                .collect();
            let filed = ctx
                .commander
                .with(move |inner| {
                    super::choice::file(
                        &mut inner.core,
                        &request,
                        &thread,
                        &question,
                        &options,
                        recommended,
                    )
                })
                .await;
            ctx.commander.queue_signal().bump();
            match filed {
                Ok(entry) => Done::kept(ToolResult::json(&json!({
                    "entry": entry,
                    "wire": "Draw each option with entry=<this key> pick=<its index>, or patch it with ->.",
                }))),
                Err(why) => Done::fresh(ToolResult::error(why)),
            }
        }
    }
}
