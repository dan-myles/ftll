//! `ftll_build`: an agent's builds on the user's build hosts. The caller is the thread its
//! satellite's link names; a build carries that thread's code and only that thread sees it.
//!
//! **Approval.** A build runs a command on another machine, outside the thread's sandbox, so it
//! follows the thread's permission mode: under full access it runs; otherwise the thread's first
//! build asks the user in the Inbox ("Allow once", "Always for this thread", "Decline"), and
//! "always" is kept for the thread. It is asked per thread rather than per host because the host
//! is chosen when the build is placed, after the asking.

use std::sync::Arc;
use std::time::Duration;

use ftll_mcp::tools::build::{Action, MAX_WAIT_SECS, NAME, action};
use ftll_protocol::build::{self as wire, Command, DEFAULT_TIMEOUT_SECS, LOG_PAGE, Spec};
use ftll_protocol::fleet::Build;
use ftll_protocol::placement::Delivery;
use ftll_protocol::tool::{Question, QuestionId, ToolResult};
use ftll_protocol::{Command as MachineCommand, MachineId, Reply as MachineReply, RequestId, RuntimeMode};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

use super::queue::{self, Cancelled, Submit};
use crate::server::Commander;
use crate::server::router::forward;
use crate::tools::{BoxFuture, Ctx, Done, Handler};

const ALLOW_ONCE: &str = "Allow once";
const ALWAYS: &str = "Always for this thread";
const DECLINE: &str = "Decline";
/// How long a run waits for the user's approval.
const APPROVAL_WAIT: Duration = Duration::from_secs(600);

pub struct BuildTool;

impl Handler for BuildTool {
    fn name(&self) -> &'static str {
        NAME
    }

    fn run<'a>(&'a self, ctx: &'a Ctx, arguments: Value) -> BoxFuture<'a, Done> {
        Box::pin(async move {
            match action(&arguments) {
                Ok(Action::Hosts {}) => hosts(&ctx.commander).await,
                Ok(Action::Run {
                    command,
                    target,
                    labels,
                    host,
                    dir,
                    env,
                    artifacts,
                    timeout,
                    key,
                    wait,
                }) => {
                    let spec = Spec {
                        command,
                        target,
                        labels,
                        host: host.map(MachineId),
                        dir,
                        env: env.into_iter().collect(),
                        artifacts,
                        timeout_secs: timeout.unwrap_or(DEFAULT_TIMEOUT_SECS),
                    };
                    run(ctx, spec, key, wait.unwrap_or(0)).await
                }
                Ok(Action::Status { build, wait }) => status(ctx, &build, wait.unwrap_or(0)).await,
                Ok(Action::Logs { build, after }) => logs(ctx, &build, after.unwrap_or(0)).await,
                Ok(Action::Cancel { build }) => cancel(ctx, &build).await,
                Ok(Action::Artifacts { build, into }) => artifacts(ctx, &build, &into).await,
                Ok(Action::List {}) => list(ctx).await,
                Err(result) => result.into(),
            }
        })
    }
}

fn failed(error: impl std::fmt::Display) -> Done {
    ToolResult::error(error.to_string()).into()
}

/// What an agent reads about a build.
fn shown(build: &Build) -> Value {
    json!({
        "build": build.id,
        "state": build.state,
        "host": build.host,
        "command": build.command,
        "target": build.target,
        "progress": build.progress,
        "labels": build.labels,
        "commit": build.commit,
        "dirty": build.dirty,
        "exit_code": build.exit_code,
        "error": build.error,
        "cancelling": build.cancelling,
        "queued_at": build.queued_at,
        "started_at": build.started_at,
        "ended_at": build.ended_at,
        "log_bytes": build.log_len,
        "artifacts": build.artifacts.iter().map(|a| json!({"path": a.path, "size": a.size, "folder": a.dir})).collect::<Vec<_>>(),
    })
}

async fn hosts(commander: &Arc<Commander>) -> Done {
    let (machines, values, busy, queued) = commander
        .read(|core| {
            let queued: usize = core
                .conn()
                .query_row("SELECT COUNT(*) FROM builds WHERE state = 'queued'", [], |row| {
                    row.get(0)
                })
                .unwrap_or_default();
            (
                core.machines(),
                crate::settings::store::load(core.conn()),
                queue::busy(core.conn()),
                queued,
            )
        })
        .await;
    let (values, busy) = match (values, busy) {
        (Ok(values), Ok(busy)) => (values, busy),
        (Err(error), _) => return failed(error),
        (_, Err(error)) => return failed(error),
    };
    let listed: Vec<Value> = machines
        .into_iter()
        .filter_map(|machine| {
            let host = commander.fleet().host(&machine.id, &values);
            host.roles.build.then(|| {
                json!({
                    "host": machine.id,
                    "name": machine.name,
                    "online": commander.is_online(&machine.id),
                    "labels": host.labels.iter().map(ToString::to_string).collect::<Vec<_>>(),
                    "slots": host.roles.build_slots,
                    "running": busy.iter().find(|(m, _)| m == &machine.id).map_or(0, |(_, n)| *n),
                })
            })
        })
        .collect();
    if listed.is_empty() {
        return ToolResult::ok(
            "No machine is a build host yet. The user turns Builds on for a machine on FTLL's Machines \
             screen (or `ftll machines role <machine> --build on`).",
        )
        .into();
    }
    ToolResult::json(&json!({ "hosts": listed, "queued": queued })).into()
}

/// Whether the user lets `ctx`'s thread run builds, asking once when its mode doesn't.
async fn approved(ctx: &Ctx, spec: &Spec) -> Result<(), ToolResult> {
    if ctx.caller.thread.runtime_mode == RuntimeMode::FullAccess {
        return Ok(());
    }
    let thread = ctx.caller.id().clone();
    let granted = {
        let thread = thread.clone();
        ctx.commander
            .read(move |core| {
                core.conn()
                    .query_row(
                        "SELECT 1 FROM build_grants WHERE thread = ?1",
                        [thread.as_str()],
                        |_| Ok(()),
                    )
                    .optional()
            })
            .await
    };
    if matches!(granted, Ok(Some(()))) {
        return Ok(());
    }
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(serde_json::to_vec(spec).expect("serializable build spec"));
    let id = QuestionId(format!("build:{}:{digest:x}", ctx.request));
    let place = match (&spec.host, spec.labels.is_empty()) {
        (Some(host), _) => format!("on {host}"),
        (None, false) => format!("on a host with {}", spec.labels.join(" ")),
        (None, true) => "on one of your build hosts".to_owned(),
    };
    let secrets = spec
        .env
        .iter()
        .filter_map(|(key, value)| {
            value
                .strip_prefix("secret:")
                .map(|name| format!("{key}=secret:{name}"))
        })
        .collect::<Vec<_>>();
    let env = if secrets.is_empty() {
        String::new()
    } else {
        format!(" with {}", secrets.join(", "))
    };
    let text = format!("Run a build {place}{env} for this thread?\n$ {}", spec.command);
    if text.len() > ftll_protocol::tool::MAX_QUESTION {
        return Err(ToolResult::error(
            "Shorten the command so it fits in an approval request.",
        ));
    }
    let question = Question {
        id: id.clone(),
        thread: thread.clone(),
        machine: ctx.caller.machine.clone(),
        project: ctx.caller.project().clone(),
        text,
        options: vec![ALLOW_ONCE.into(), ALWAYS.into(), DECLINE.into()],
        asked_at: ftll_store::now(),
        answer: None,
        answered_at: None,
        decision_card: None,
        push_hooks: None,
        secret_name: None,
    };
    let mut answers = ctx.commander.tools().answers.subscribe();
    let run = ctx.caller.run.clone();
    ctx.commander
        .with(move |inner| crate::tools::ask::asked(&mut inner.core, question, run))
        .await
        .map_err(|error| ToolResult::error(error.to_string()))?;
    let deadline = tokio::time::Instant::now() + APPROVAL_WAIT;
    loop {
        let key = id.clone();
        let answer = ctx
            .commander
            .read(move |core| crate::tools::ask::answer_of(core, &key))
            .await
            .map_err(|error| ToolResult::error(error.to_string()))?;
        match answer.as_deref() {
            Some(ALLOW_ONCE) => return Ok(()),
            Some(ALWAYS) => {
                let _ = ctx
                    .commander
                    .with(move |inner| {
                        inner.core.conn().execute(
                            "INSERT OR IGNORE INTO build_grants (thread, at) VALUES (?1, ?2)",
                            params![thread.as_str(), ftll_store::now()],
                        )
                    })
                    .await;
                return Ok(());
            }
            Some(other) => {
                return Err(ToolResult::error(format!(
                    "The user didn't allow the build ({other}). Nothing ran."
                )));
            }
            None => {}
        }
        if !matches!(
            tokio::time::timeout_at(deadline, answers.changed()).await,
            Ok(Ok(()))
        ) {
            return Err(ToolResult::error(
                "The user hasn't allowed the build yet; it waits in their Inbox. Nothing ran. Call `run` again \
                 once they have.",
            ));
        }
    }
}

async fn run(ctx: &Ctx, spec: Spec, key: Option<String>, wait: u64) -> Done {
    if let Err(why) = spec.check() {
        return ToolResult::error(why).into();
    }
    if let Err(result) = approved(ctx, &spec).await {
        return result.into();
    }
    let submit = Submit {
        request: ctx.request.as_str().to_owned(),
        key,
        thread: ctx.caller.id().clone(),
        project: ctx.caller.project().clone(),
        caller: ctx.caller.machine.clone(),
        spec: spec.clone(),
    };
    let queued = ctx
        .commander
        .with(move |inner| queue::submit(&mut inner.core, submit))
        .await;
    let build = match queued {
        Ok(Ok(build)) => build,
        Ok(Err(error)) => return ToolResult::error(error.message).into(),
        Err(error) => return failed(error),
    };
    ctx.commander.builds().touch();
    // No host could ever take it: say so now rather than leave it waiting unexplained.
    let hosts = super::candidates(&ctx.commander).await;
    let wants = spec.wants();
    let may_match = hosts.iter().any(|host| {
        wire::matches(&wants, &host.labels)
            && spec
                .host
                .as_ref()
                .is_none_or(|named| named == &host.machine || named.as_str() == host.name)
    });
    if wait > 0 {
        return finished(ctx, &build.id, wait, true).await;
    }
    let mut result = shown(&build);
    if !may_match {
        result["note"] = json!(format!(
            "No online build host matches{}. The build waits until one does; `hosts` lists them, and the user \
             turns Builds on for a machine on FTLL's Machines screen.",
            if spec.labels.is_empty() {
                String::new()
            } else {
                format!(" {}", spec.labels.join(" "))
            }
        ));
    }
    Done::kept(ToolResult::json(&result))
}

/// The caller's build `id`, as a tool result when it isn't one.
/// Where `row` runs and why ("forge, the build machine"), once it is placed.
async fn ran_on(ctx: &Ctx, row: &queue::Row) -> Option<String> {
    let host = row.build.host.clone()?;
    let (machines, values) = ctx
        .commander
        .read(|core| (core.machines(), crate::settings::store::load(core.conn())))
        .await;
    let name = machines
        .iter()
        .find(|m| m.id == host)
        .map_or_else(|| host.to_string(), |m| m.name.clone());
    let roles = ctx.commander.fleet().host(&host, &values.ok()?).roles;
    Some(ftll_protocol::fleet::ran_on(
        &name,
        &roles,
        host == row.caller,
        ftll_protocol::fleet::Work::Build,
    ))
}

async fn mine(ctx: &Ctx, id: &str) -> Result<queue::Row, Done> {
    let wanted = id.to_owned();
    let found = ctx
        .commander
        .read(move |core| queue::get(core.conn(), &wanted))
        .await;
    match found {
        Ok(Some(row)) if &row.build.thread == ctx.caller.id() => Ok(row),
        Ok(_) => {
            Err(ToolResult::error(format!("This thread has no build {id}. `list` has its builds.")).into())
        }
        Err(error) => Err(failed(error)),
    }
}

/// The build, waiting up to `wait` seconds for it to end, with the end of its log once it has.
async fn finished(ctx: &Ctx, id: &str, wait: u64, keep: bool) -> Done {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(wait.min(MAX_WAIT_SECS));
    let mut changes = ctx.commander.builds().changes();
    let row = loop {
        changes.borrow_and_update();
        let row = match mine(ctx, id).await {
            Ok(row) => row,
            Err(done) => return done,
        };
        if row.build.state.is_done() || wait == 0 {
            break row;
        }
        if tokio::time::timeout_at(deadline, changes.changed())
            .await
            .is_err()
        {
            break row;
        }
    };
    let mut shown = shown(&row.build);
    if let Some(on) = ran_on(ctx, &row).await {
        shown["ran_on"] = json!(on);
    }
    if row.build.state.is_done() {
        let len = ctx.commander.builds().logs.len(id).await;
        if let Ok(page) = ctx
            .commander
            .builds()
            .logs
            .read(id, len.saturating_sub(LOG_PAGE), LOG_PAGE)
            .await
        {
            shown["log_tail"] = json!(String::from_utf8_lossy(&page.bytes));
        }
    } else if wait > 0 {
        shown["note"] =
            json!("Still going. `status` with `wait` waits again; `logs` reads what it has printed.");
    }
    let result = ToolResult::json(&shown);
    if keep { Done::kept(result) } else { result.into() }
}

async fn status(ctx: &Ctx, id: &str, wait: u64) -> Done {
    finished(ctx, id, wait, false).await
}

async fn logs(ctx: &Ctx, id: &str, after: u64) -> Done {
    let row = match mine(ctx, id).await {
        Ok(row) => row,
        Err(done) => return done,
    };
    match ctx.commander.builds().logs.read(id, after, LOG_PAGE).await {
        Ok(page) => {
            let next = page.from + page.bytes.len() as u64;
            ToolResult::json(&json!({
                "build": id,
                "state": row.build.state,
                "from": page.from,
                "next": next,
                "length": page.len,
                "more": next < page.len || !row.build.state.is_done(),
                "text": String::from_utf8_lossy(&page.bytes),
            }))
            .into()
        }
        Err(error) => failed(error),
    }
}

/// Sends `build.stop` to `host` now, if it is online; a driver sends it again later otherwise.
pub(crate) async fn stop_on(commander: &Arc<Commander>, host: &MachineId, id: &str) {
    let request = RequestId(format!("{id}/stop-{}", super::random_suffix()));
    let command = MachineCommand::Build(Command::Stop { build: id.to_owned() });
    if let Err(error) = forward(commander, host, request, command, Delivery::Now).await {
        tracing::debug!(build = %id, %error, "a build's stop waits for its host");
    }
}

async fn cancel(ctx: &Ctx, id: &str) -> Done {
    let (wanted, thread) = (id.to_owned(), ctx.caller.id().clone());
    let outcome = ctx
        .commander
        .with(move |inner| queue::cancel(&mut inner.core, &wanted, Some(&thread)))
        .await;
    ctx.commander.builds().touch();
    match outcome {
        Ok(Ok(Cancelled::Final(build))) => Done::kept(ToolResult::json(&shown(&build))),
        Ok(Ok(Cancelled::OnHost(build, host))) => {
            stop_on(&ctx.commander, &host, id).await;
            Done::kept(ToolResult::json(&shown(&build)))
        }
        Ok(Err(error)) => ToolResult::error(error.message).into(),
        Err(error) => failed(error),
    }
}

async fn artifacts(ctx: &Ctx, id: &str, into: &str) -> Done {
    let row = match mine(ctx, id).await {
        Ok(row) => row,
        Err(done) => return done,
    };
    if let Err(why) = wire::relative(into) {
        return ToolResult::error(format!("`into` {into}: {why}")).into();
    }
    if !row.build.state.is_done() {
        return ToolResult::error("The build hasn't ended yet. `status` with `wait` waits for it.").into();
    }
    if row.build.artifacts.is_empty() {
        return ToolResult::error(
            "This build kept no artifacts. `run` keeps the files its `artifacts` globs match.",
        )
        .into();
    }
    let Some(host) = row.build.host.clone() else {
        return ToolResult::error("This build never ran on a host.").into();
    };
    let link_of = |machine: &MachineId| {
        ctx.commander
            .linked(machine)
            .map(|linked| linked.link)
            .ok_or_else(|| format!("{machine} is offline; try again once it is back."))
    };
    let store = ctx.commander.builds().blobs.clone();
    for artifact in &row.build.artifacts {
        let here = {
            let (store, blob) = (store.clone(), artifact.blob.clone());
            tokio::task::spawn_blocking(move || store.has(&blob))
                .await
                .unwrap_or(false)
        };
        if !here {
            let link = match link_of(&host) {
                Ok(link) => link,
                Err(why) => return ToolResult::error(why).into(),
            };
            if let Err(error) = store.fetch_from(&link, &artifact.blob, artifact.size).await {
                return ToolResult::error(format!(
                    "{} couldn't be fetched from {host}: {}",
                    artifact.path, error.message
                ))
                .into();
            }
        }
        let link = match link_of(&ctx.caller.machine) {
            Ok(link) => link,
            Err(why) => return ToolResult::error(why).into(),
        };
        if let Err(error) = store.push_to(&link, &artifact.blob, artifact.size).await {
            return ToolResult::error(format!(
                "{} couldn't be sent here: {}",
                artifact.path, error.message
            ))
            .into();
        }
    }
    let place = MachineCommand::Build(Command::Place {
        thread: ctx.caller.id().clone(),
        into: into.to_owned(),
        files: row.build.artifacts.clone(),
    });
    match forward(
        &ctx.commander,
        &ctx.caller.machine,
        ctx.derived("place"),
        place,
        Delivery::Now,
    )
    .await
    {
        Ok(MachineReply::Build(wire::Reply::Placed { files })) => Done::kept(ToolResult::json(&json!({
            "build": id,
            "into": into,
            "files": files.into_iter().map(|(path, size)| json!({"path": path, "size": size})).collect::<Vec<_>>(),
        }))),
        Ok(_) => failed("the checkout's machine answered with something else"),
        Err(error) => ToolResult::error(error.message).into(),
    }
}

async fn list(ctx: &Ctx) -> Done {
    let thread = ctx.caller.id().clone();
    match ctx
        .commander
        .read(move |core| queue::of_thread(core.conn(), &thread, 50))
        .await
    {
        Ok(rows) => {
            let builds: Vec<Value> = rows.iter().map(|row| shown(&row.build)).collect();
            let running = rows.iter().filter(|row| !row.build.state.is_done()).count();
            ToolResult::json(&json!({ "builds": builds, "open": running })).into()
        }
        Err(error) => failed(error),
    }
}
