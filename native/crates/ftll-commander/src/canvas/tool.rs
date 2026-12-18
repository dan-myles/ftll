//! `ftll_canvas`, run for the thread the link named, which must be the chief's.

use ftll_mcp::tools::canvas::{Args, NAME, USAGE};
use ftll_mcp::tools::parse;
use ftll_protocol::canvas::{CHIEF, Op, Origin};
use ftll_protocol::tool::ToolResult;
use serde_json::json;

use crate::tools::{BoxFuture, Ctx, Done, Handler};

pub struct CanvasTool;

impl Handler for CanvasTool {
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
        .read(move |core| crate::chief::is_chief(core.conn(), &thread))
        .await;
    match chief {
        Ok(true) => {}
        Ok(false) => return Done::fresh(ToolResult::error("ftll_canvas is Construct's own tool.")),
        Err(error) => return failed(error),
    }
    match args {
        Args::Describe => match ctx
            .commander
            .with(|inner| super::describe(&mut inner.core, CHIEF))
            .await
        {
            Ok((_, text)) => Done::fresh(ToolResult::ok(text)),
            Err(error) => failed(error),
        },
        Args::Apply { source } => match ctx
            .commander
            .with(move |inner| super::apply(&mut inner.core, &source))
            .await
        {
            Ok((revision, refused)) => Done::kept(ToolResult::json(&json!({
                "revision": revision,
                "refused": refused,
                "note": "Drawn. In a reply, write the ```canvas block in your message instead: it paints line by line while Dan reads.",
            }))),
            Err(error) => failed(error),
        },
        Args::Clear => match ctx
            .commander
            .with(|inner| {
                super::commit(
                    &mut inner.core,
                    CHIEF,
                    vec![Op::Clear { keep: Vec::new() }],
                    Origin::Tool,
                    None,
                )
            })
            .await
        {
            Ok(Ok(patch)) => Done::kept(ToolResult::json(&json!({ "revision": patch.revision }))),
            Ok(Err(why)) => Done::kept(ToolResult::error(why)),
            Err(error) => failed(error),
        },
    }
}
