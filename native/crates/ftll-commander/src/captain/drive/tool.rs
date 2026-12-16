//! `captain_drive`, run here for the thread the link named: its captain's Drive in full, or, for
//! a crew thread, `CREW.md` and `skills/` to read. Any other thread is told it is in no named
//! swarm. Writes go through [`super::write`] under the call's request id.

use ftll_mcp::tools::captain::{Action, NAME, USAGE};
use ftll_mcp::tools::parse;
use ftll_protocol::captain::{CaptainId, crew_reads};
use ftll_protocol::hub::memory::Actor;
use ftll_protocol::tool::ToolResult;
use serde_json::json;

use super::{Change, Signed};
use crate::captain::{Part, part};
use crate::tools::{BoxFuture, Ctx, Done, Handler};

pub struct DriveTool;

impl Handler for DriveTool {
    fn name(&self) -> &'static str {
        NAME
    }

    fn run<'a>(&'a self, ctx: &'a Ctx, arguments: serde_json::Value) -> BoxFuture<'a, Done> {
        Box::pin(async move {
            match parse::<Action>(&arguments, USAGE) {
                Ok(action) => run(ctx, action).await,
                Err(result) => result.into(),
            }
        })
    }
}

fn refused(text: impl Into<String>) -> Done {
    Done::fresh(ToolResult::error(text.into()))
}

const CREW_ONLY: &str = "As one of the swarm's threads you may read CREW.md and skills/ only; the \
orchestrator keeps the rest.";

async fn run(ctx: &Ctx, action: Action) -> Done {
    let thread = ctx.caller.id().clone();
    let request = ctx.request.clone();
    ctx.commander
        .with(move |inner| {
            let core = &mut inner.core;
            let (captain, crew): (CaptainId, bool) = match part(core.conn(), &thread) {
                Ok(Some(Part::Captain(id))) => (id, false),
                Ok(Some(Part::Crew(id))) => (id, true),
                Ok(None) => {
                    return refused(
                        "You are in no named swarm, so you have no Drive. Use project_memory for your project's \
                         memory.",
                    );
                }
                Err(error) => return refused(format!("FTLL's construct failed: {error}")),
            };
            let conn = core.conn();
            let answer = |result: Result<serde_json::Value, ftll_protocol::RpcError>| match result {
                Ok(value) => Done::fresh(ToolResult::json(&value)),
                Err(error) => Done::fresh(ToolResult::error(error.message)),
            };
            match action {
                Action::List => answer(
                    super::files(conn, &captain)
                        .map(|files| {
                            let files: Vec<_> = files
                                .into_iter()
                                .filter(|f| !crew || crew_reads(&f.path))
                                .map(|f| json!({ "path": f.path, "revision": f.revision, "bytes": f.bytes }))
                                .collect();
                            json!({ "files": files })
                        })
                        .map_err(|e| ftll_protocol::RpcError::new(ftll_protocol::ErrorCode::Internal, e.to_string())),
                ),
                Action::Read { path, revision } => {
                    if crew && !crew_reads(&path) {
                        return refused(CREW_ONLY);
                    }
                    answer(
                        super::read(conn, &captain, &path, revision)
                            .map(|(revision, text)| json!({ "path": path, "revision": revision, "text": text })),
                    )
                }
                Action::History { path } => {
                    if crew && !crew_reads(&path) {
                        return refused(CREW_ONLY);
                    }
                    if let Err(error) = ftll_protocol::captain::check_path(&path) {
                        return refused(error);
                    }
                    answer(
                        super::history(conn, &captain, &path)
                            .map(|revisions| json!({ "path": path, "revisions": revisions }))
                            .map_err(|e| {
                                ftll_protocol::RpcError::new(ftll_protocol::ErrorCode::Internal, e.to_string())
                            }),
                    )
                }
                Action::Write {
                    path,
                    text,
                    expected_revision,
                } => change(core, crew, captain, thread, request, path, Change::Write(text), Some(expected_revision)),
                Action::Append {
                    path,
                    text,
                    expected_revision,
                } => change(core, crew, captain, thread, request, path, Change::Append(text), expected_revision),
            }
        })
        .await
}

#[expect(
    clippy::too_many_arguments,
    reason = "the tool call's caller, thread, request and the change it asks for, checked together"
)]
fn change(
    core: &mut crate::core::Core,
    crew: bool,
    captain: CaptainId,
    thread: ftll_protocol::ThreadId,
    request: ftll_protocol::RequestId,
    path: String,
    change: Change,
    expected: Option<u64>,
) -> Done {
    if crew {
        return refused(CREW_ONLY);
    }
    let signed = Signed {
        captain,
        actor: Actor::Captain,
        thread: Some(thread),
        request,
    };
    match super::write(core, &signed, &path, change, expected) {
        Ok(revision) => Done::kept(ToolResult::json(&json!({ "path": path, "revision": revision }))),
        Err(error) => Done::kept(ToolResult::error(error.message)),
    }
}
