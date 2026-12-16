//! `ftll_issue`, run here for the thread the link named. A report is scrubbed of secrets, given
//! its context by FTLL (never by the agent), and filed through [`super::apply`] under the call's
//! request id, so a resent call replays its first outcome.

use ftll_mcp::tools::issue::{Args, MAX_SEARCH, NAME, USAGE};
use ftll_mcp::tools::parse;
use ftll_protocol::feedback::{
    self as wire, MAX_COMMENT, MAX_DETAILS, MAX_INTENT, MAX_TITLE, MAX_WORKAROUND,
};
use ftll_protocol::tool::ToolResult;
use serde_json::json;

use super::scrub::{self, Known};
use super::{Filed, Op, Outcome, Who, apply};
use crate::tools::{BoxFuture, Ctx, Done, Handler};

pub struct IssueTool;

impl Handler for IssueTool {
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

fn refused(text: impl Into<String>) -> Done {
    Done::fresh(ToolResult::error(text.into()))
}

fn checked(what: &str, text: &str, max: usize) -> Result<(), Done> {
    wire::check_text(what, text, max).map_err(|why| refused(format!("{why}. {USAGE}")))
}

/// What the agent reads back of a change.
fn answered(outcome: Result<Outcome, ftll_protocol::RpcError>) -> Done {
    match outcome {
        Ok(Outcome::Filed { seq }) => Done::kept(ToolResult::json(&json!({
            "filed": format!("#{seq}"),
            "note": "Filed. Carry on with your task.",
        }))),
        Ok(Outcome::Joined { seq, title, reports }) => Done::kept(ToolResult::json(&json!({
            "joined": format!("#{seq}"),
            "title": title,
            "reports": reports,
            "note": format!("Issue #{seq} is open for this already; your report was added to it. Carry on with your task."),
        }))),
        Ok(Outcome::Fixed { seq, pr }) => Done::kept(ToolResult::json(&json!({
            "fixed": format!("#{seq}"), "pr": pr,
            "note": "This fix merged. If you reproduced the problem after the merge, report it with regression set to true.",
        }))),
        Ok(Outcome::Configured) => refused("Only a person can change cleanup."),
        Ok(Outcome::Changed { seq }) => Done::kept(ToolResult::json(&json!({ "issue": format!("#{seq}") }))),
        Ok(Outcome::Refused { message }) => Done::kept(ToolResult::error(message)),
        Err(error) => Done::fresh(ToolResult::error(error.message)),
    }
}

/// The secrets to take out, or the reason a report can't be stored now.
async fn known(ctx: &Ctx) -> Result<Known, Done> {
    scrub::known(&ctx.commander)
        .await
        .map_err(|error| refused(error.message))
}

pub async fn run(ctx: &Ctx, args: Args) -> Done {
    match args {
        Args::Search { query } => {
            if let Err(done) = checked("query", &query, MAX_TITLE) {
                return done;
            }
            let project = ctx.caller.project().clone();
            let read = ctx
                .commander
                .read(move |core| {
                    let repo = super::cleanup::repo(core, &project)?;
                    Ok::<_, crate::Error>(super::search(
                        core.conn(),
                        &repo,
                        &project,
                        &query,
                        MAX_SEARCH as usize,
                    )?)
                })
                .await;
            match read {
                Ok(found) => Done::fresh(ToolResult::json(&json!({
                    "fixed": found.iter().filter_map(|(issue, _)| match &issue.cleanup {
                        Some(wire::Cleanup::Fixed { pr, .. }) => Some(json!({
                            "issue": format!("#{}", issue.seq), "title": issue.title, "pr": pr,
                        })),
                        _ => None,
                    }).collect::<Vec<_>>(),
                    "open": found.iter().filter(|(issue, _)| issue.status.is_open()).map(|(issue, score)| json!({
                        "issue": format!("#{}", issue.seq),
                        "title": issue.title,
                        "status": issue.status.name(),
                        "reports": issue.reports,
                        "workaround": issue.has_workaround,
                        "match": (score * 100.0).round() / 100.0,
                    })).collect::<Vec<_>>(),
                }))),
                Err(error) => refused(format!("FTLL's commander failed: {error}")),
            }
        }
        Args::Report {
            title,
            intent,
            details,
            cause,
            decision,
            regression,
            workaround,
            priority,
            tags,
        } => {
            if let Some(text) = &cause
                && let Err(done) = checked("cause", text, MAX_TITLE)
            {
                return done;
            }
            if let Err(done) = checked("title", &title, MAX_TITLE)
                .and_then(|()| checked("intent", &intent, MAX_INTENT))
                .and_then(|()| checked("details", &details, MAX_DETAILS))
                .and_then(|()| match &workaround {
                    Some(text) if !text.trim().is_empty() => checked("workaround", text, MAX_WORKAROUND),
                    _ => Ok(()),
                })
            {
                return done;
            }
            if priority.is_some_and(|p| p > wire::LOWEST) {
                return refused("`priority` is 0 (urgent) to 3 (low).");
            }
            let known = match known(ctx).await {
                Ok(known) => known,
                Err(done) => return done,
            };
            let clean = |text: &str| scrub::scrub(&known, text.trim());
            // Normalizing first could change a case-sensitive secret before the scrubber sees it.
            let tags = match wire::tags(&tags.iter().map(|tag| clean(tag)).collect::<Vec<_>>()) {
                Ok(tags) => tags,
                Err(why) => return refused(why),
            };
            let workaround = workaround
                .filter(|text| !text.trim().is_empty())
                .map(|text| clean(&text));
            let filed = Filed {
                title: clean(&title).lines().next().unwrap_or_default().to_owned(),
                intent: clean(&intent),
                details: clean(&details),
                cause: cause.map(|text| clean(&text)),
                regression,
                decision: decision.map(|choice| {
                    use ftll_mcp::tools::issue::Decision;
                    match choice {
                        Decision::Architecture => "architecture",
                        Decision::Cost => "cost",
                        Decision::Other => "other",
                    }
                    .to_owned()
                }),
                workaround: workaround.clone(),
                priority,
                tags,
            };
            drop(known);
            let (thread, machine, checkout) = (
                ctx.caller.thread.clone(),
                ctx.caller.machine.clone(),
                ctx.checkout.clone(),
            );
            let fleet = ctx.commander.clone();
            let mut report = ctx
                .commander
                .read(move |core| super::context(core, fleet.fleet(), &thread, &machine, checkout))
                .await;
            report.workaround = workaround.is_some();
            answered(
                apply(
                    &ctx.commander,
                    ctx.request.clone(),
                    Op::Report {
                        filed: Box::new(filed),
                        report: Box::new(report),
                    },
                )
                .await,
            )
        }
        Args::Comment { issue, body } | Args::Workaround { issue, body } if body.trim().is_empty() => {
            let _ = issue;
            refused("`body` is empty.")
        }
        Args::Comment { issue, body } => comment(ctx, issue.0, &body, false).await,
        Args::Workaround { issue, body } => comment(ctx, issue.0, &body, true).await,
        Args::Triage {
            issue,
            status,
            priority,
            tags,
        } => {
            let status = match status.as_deref().map(|text| wire::Status::parse(text.trim())) {
                Some(None) => return refused("`status` is triage, todo, in_progress, blocked or closed."),
                Some(Some(status)) => Some(status),
                None => None,
            };
            let triage = wire::Triage {
                status,
                priority,
                tags,
            };
            if let Err(why) = (wire::Command::Triage {
                seq: issue.0,
                triage: triage.clone(),
            })
            .validate()
            {
                return refused(why);
            }
            triaged(ctx, Op::Triage { seq: issue.0, triage }).await
        }
        Args::Merge { issue, into } if issue == into => refused("An issue can't be merged into itself."),
        Args::Merge { issue, into } => {
            triaged(
                ctx,
                Op::Merge {
                    seq: issue.0,
                    into: into.0,
                },
            )
            .await
        }
    }
}

/// Recheck the link's repository and triage grant in the same lock as the write.
async fn triaged(ctx: &Ctx, op: Op) -> Done {
    let caller = ctx.caller.id().clone();
    let project = ctx.caller.project().clone();
    let request = ctx.request.clone();
    let result = ctx
        .commander
        .with(move |inner| {
            let core = &mut inner.core;
            if !matches!(op, Op::Comment { .. })
                && !super::may_triage(core.conn(), &caller).map_err(super::db)?
            {
                return Err(ftll_protocol::RpcError::new(
                    ftll_protocol::ErrorCode::BadRequest,
                    "Only a swarm's orchestrator given triage can triage issues. Report or comment instead.",
                ));
            }
            let repo = super::cleanup::repo(core, &project).map_err(super::db)?;
            let seq = match &op {
                Op::Triage { seq, .. } | Op::Merge { seq, .. } | Op::Comment { seq, .. } => *seq,
                Op::Report { .. } => unreachable!("filing has its own path"),
            };
            let local: bool = core
                .conn()
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM issues
            WHERE seq = ?1 AND (repo = ?2 OR (repo IS NULL AND owner = ?3)))",
                    rusqlite::params![seq, repo, project.as_str()],
                    |r| r.get(0),
                )
                .map_err(super::db)?;
            if !local {
                return Err(ftll_protocol::RpcError::new(
                    ftll_protocol::ErrorCode::NotFound,
                    "No such issue in this repository.",
                ));
            }
            super::apply_in(core, request, op)
        })
        .await;
    answered(result)
}

async fn comment(ctx: &Ctx, seq: u64, body: &str, workaround: bool) -> Done {
    if let Err(done) = checked("body", body, MAX_COMMENT) {
        return done;
    }
    let known = match known(ctx).await {
        Ok(known) => known,
        Err(done) => return done,
    };
    let body = scrub::scrub(&known, body.trim());
    drop(known);
    let thread = &ctx.caller.thread;
    let model = thread
        .model
        .as_deref()
        .map(|model| model.rsplit('/').next().unwrap_or(model))
        .unwrap_or(&thread.backend);
    let who = Who::Agent {
        who: format!("{model} on {}", ctx.caller.machine),
        thread: thread.id.clone(),
    };
    triaged(
        ctx,
        Op::Comment {
            seq,
            who,
            body,
            workaround,
        },
    )
    .await
}
