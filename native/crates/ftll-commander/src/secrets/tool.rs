//! Direct, single-attempt dispatch. The ordinary router retries timed-out requests, which would
//! be unsafe for shell commands. A lost reply has an explicitly uncertain outcome.
use super::delivery;
use crate::tools::{BoxFuture, Ctx, Done, Handler, ask};
use ftll_mcp::tools::secret::{Action, NAME};
use ftll_protocol::{
    ClientRequest, Command, Reply, Request, RuntimeMode, build,
    tool::{Question, QuestionId, ToolResult},
};
use serde_json::{Value, json};
use std::time::Duration;

pub(crate) struct SecretTool;

impl Handler for SecretTool {
    fn name(&self) -> &'static str {
        NAME
    }

    fn run<'a>(&'a self, ctx: &'a Ctx, arguments: Value) -> BoxFuture<'a, Done> {
        Box::pin(async move {
            match perform(ctx, arguments).await {
                Ok(result) => result,
                Err(error) => error.into(),
            }
        })
    }
}

fn failed(error: impl std::fmt::Display) -> ToolResult {
    ToolResult::error(error.to_string())
}

async fn perform(ctx: &Ctx, arguments: Value) -> Result<Done, ToolResult> {
    let thread = ctx.caller.id().clone();
    let machine = ctx.caller.machine.clone();
    let action = ftll_mcp::tools::parse(&arguments, "Use list, or run with command and env.")?;
    let Action::Run {
        command,
        env,
        timeout,
    } = action
    else {
        let Action::List { after } = action else {
            unreachable!()
        };
        let listed = ctx
            .commander
            .read(move |core| {
                let who = delivery::agent(core, &thread, &machine, &machine, "list")?;
                delivery::list(core, &who)
            })
            .await
            .map_err(failed)?;
        let mut page = Vec::new();
        let mut size = 0;
        let mut more = false;
        for (name, scope) in listed {
            if after.as_ref().is_some_and(|last| name <= *last) {
                continue;
            }
            let item = json!({"name": name, "scope": scope});
            size += item.to_string().len();
            if size > 48 * 1024 && !page.is_empty() {
                more = true;
                break;
            }
            page.push(item);
        }
        return Ok(ToolResult::ok(json!({"secrets": page, "more": more}).to_string()).into());
    };
    let spec = build::Spec {
        command,
        env: env.into_iter().collect(),
        timeout_secs: timeout.unwrap_or(60),
        ..Default::default()
    };
    spec.check().map_err(failed)?;
    if spec.timeout_secs > 600
        || spec.env.is_empty()
        || spec.env.iter().any(|(_, r)| !r.starts_with("secret:"))
    {
        return Err(failed(
            "Use env with secret:NAME references and a timeout of 1 to 600 seconds.",
        ));
    }
    approve(ctx, &spec).await?;
    let link = ctx
        .commander
        .linked(&machine)
        .ok_or_else(|| failed("The satellite is offline. No secrets were sent."))?;
    let generation = link.generation;
    let id = ctx.derived("secret");
    let request = format!("run/{id}");
    let vars = spec.env;
    let env = ctx
        .commander
        .read(move |core| {
            if !core.is_current(&machine, generation) {
                return Err(ftll_protocol::RpcError::new(
                    ftll_protocol::ErrorCode::Forbidden,
                    "This link was replaced.",
                ));
            }
            let who = delivery::agent(core, &thread, &machine, &machine, "run")?;
            delivery::dispatch(core, who, &request, &vars)
        })
        .await
        .map_err(failed)?;
    let job = build::Command::SecretRun {
        thread: ctx.caller.id().clone(),
        line: spec.command,
        env,
        timeout_secs: spec.timeout_secs,
    };
    let request = ClientRequest::new(id, Request::Command(Command::Build(job)));
    let result = match link
        .link
        .request_within::<_, Reply>(&request, Duration::from_secs(spec.timeout_secs + 15))
        .await
    {
        Ok(Reply::Build(build::Reply::SecretOutput {
            code,
            output,
            truncated,
        })) => ToolResult::ok(json!({"exit_code":code, "output":output, "truncated":truncated}).to_string()),
        Err(ftll_link::LinkError::Remote(error)) => failed(error.message),
        _ => failed(
            "The satellite didn't confirm the result. The command may have run. Check before retrying.",
        ),
    };
    Ok(Done::kept(result))
}

/// A build grant is for build hosts. It never grants a shell in the caller's checkout.
async fn approve(ctx: &Ctx, spec: &build::Spec) -> Result<(), ToolResult> {
    if ctx.caller.thread.runtime_mode == RuntimeMode::FullAccess {
        return Ok(());
    }
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(serde_json::to_vec(spec).map_err(failed)?);
    let id = QuestionId(format!("vault:{}:{digest:x}", ctx.request));
    let names = spec
        .env
        .iter()
        .map(|(var, name)| format!("{var}={name}"))
        .collect::<Vec<_>>()
        .join(", ");
    let text = format!(
        "Run this command on {} with {names}?\n$ {}",
        ctx.caller.machine, spec.command
    );
    if text.len() > ftll_protocol::tool::MAX_QUESTION {
        return Err(failed("Shorten the command so it fits in an approval request."));
    }
    let question = Question {
        id: id.clone(),
        thread: ctx.caller.id().clone(),
        machine: ctx.caller.machine.clone(),
        project: ctx.caller.project().clone(),
        text,
        options: vec!["Decline".into(), "Allow once".into()],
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
        .with(move |inner| ask::asked(&mut inner.core, question, run))
        .await
        .map_err(failed)?;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(300);
    loop {
        let key = id.clone();
        if let Some(answer) = ctx
            .commander
            .read(move |core| ask::answer_of(core, &key))
            .await
            .map_err(failed)?
        {
            if answer == "Allow once" {
                return Ok(());
            }
            return Err(failed("The command was declined. Nothing ran."));
        }
        if !matches!(
            tokio::time::timeout_at(deadline, answers.changed()).await,
            Ok(Ok(()))
        ) {
            let _ = ctx
                .commander
                .with(move |inner| ask::answer(&mut inner.core, &id, "Expired".into()))
                .await;
            return Err(failed("The approval expired. Nothing ran."));
        }
    }
}
