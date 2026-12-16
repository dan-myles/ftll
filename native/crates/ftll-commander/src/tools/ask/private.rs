//! Private Inbox requests. The tool names a new configuration secret and explains its use.
//! Only an admin can supply the value or choose a 1Password reference.

use std::{process::Stdio, sync::Arc, time::Duration};

use ftll_protocol::config::{self, MAX_SECRET, MAX_SECRETS, SecretValue};
use ftll_protocol::tool::{self, Question, QuestionId, ToolResult};
use ftll_protocol::{ErrorCode, Event, Reply, RpcError};
use serde::Deserialize;
use tokio::io::AsyncReadExt;

use super::{BoxFuture, Ctx, Done, Handler};
use crate::Commander;
use crate::loadout::store;

pub struct RequestSecret;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    name: Option<String>,
    reason: Option<String>,
    wait_for: Option<QuestionId>,
}

impl Handler for RequestSecret {
    fn name(&self) -> &'static str {
        ftll_mcp::tools::ask::PRIVATE.name
    }

    fn run<'a>(&'a self, ctx: &'a Ctx, arguments: serde_json::Value) -> BoxFuture<'a, Done> {
        Box::pin(async move {
            let usage = || {
                ToolResult::error("Give a new secret name and reason, or wait_for with a previous request ID. Never send a value.").into()
            };
            let Ok(args) = serde_json::from_value::<Args>(arguments) else {
                return usage();
            };
            let (id, new) = match (args.name, args.reason, args.wait_for) {
                (None, None, Some(id)) if id.as_str().starts_with("secret:") => (id, false),
                (Some(name), Some(reason), None)
                    if config::is_secret_name(&name) && !reason.trim().is_empty() && reason.len() <= 1024 =>
                {
                    let id = QuestionId(format!("secret:{}", ctx.request));
                    let question = Question {
                        id: id.clone(),
                        thread: ctx.caller.id().clone(),
                        machine: ctx.caller.machine.clone(),
                        project: ctx.caller.project().clone(),
                        text: reason.trim().into(),
                        options: Vec::new(),
                        asked_at: ftll_store::now(),
                        answer: None,
                        answered_at: None,
                        decision_card: None,
                        push_hooks: None,
                        secret_name: Some(name),
                    };
                    let run = ctx.caller.run.clone();
                    if let Err(error) = ctx
                        .commander
                        .with(move |inner| super::asked(&mut inner.core, question, run))
                        .await
                    {
                        return super::internal(error);
                    }
                    (id, true)
                }
                _ => return usage(),
            };
            super::wait(ctx, id, new, Duration::from_secs(super::WAIT_SECS)).await
        })
    }
}

fn conflict(message: &str) -> RpcError {
    RpcError::new(ErrorCode::Conflict, message)
}

fn failed(_: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, "Could not save the secret on the construct.")
}

const SAVED: &str = "Saved to the FTLL vault.";
const UNREADABLE: &str =
    "Could not read this reference. Check the 1Password CLI on the construct and unlock the vault.";

fn find_op(path: &std::ffi::OsStr) -> Option<std::path::PathBuf> {
    std::env::split_paths(path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(if cfg!(windows) { "op.exe" } else { "op" }))
        .find(|candidate| {
            let Ok(meta) = candidate.metadata() else {
                return false;
            };
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if meta.permissions().mode() & 0o111 == 0 {
                    return false;
                }
            }
            meta.is_file()
        })
}

/// Probe only while needed, outside the queue lock. Recheck on submit in case the CLI moved.
pub(crate) async fn op_program() -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    tokio::task::spawn_blocking(move || find_op(&path))
        .await
        .ok()
        .flatten()
}

/// Use only the administrator's reference. Do not pass it through a shell or relay CLI errors.
async fn read_ref(program: &std::ffi::OsStr, reference: &str) -> Result<SecretValue, RpcError> {
    if reference.len() > 2048
        || reference.chars().any(char::is_control)
        || !reference.strip_prefix("op://").is_some_and(|path| {
            let mut parts = path.split('/');
            (3..=4).contains(&parts.clone().count()) && parts.all(|p| !p.trim().is_empty())
        })
    {
        return Err(RpcError::new(
            ErrorCode::BadRequest,
            "Use op://vault/item/field or op://vault/item/section/field.",
        ));
    }
    let read = async {
        let mut child = tokio::process::Command::new(program)
            .args(["read", "--no-newline", reference])
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut bytes = Vec::new();
        child
            .stdout
            .take()?
            .take(MAX_SECRET as u64 + 1)
            .read_to_end(&mut bytes)
            .await
            .ok()?;
        if bytes.is_empty() || bytes.len() > MAX_SECRET || !child.wait().await.ok()?.success() {
            return None;
        }
        String::from_utf8(bytes).ok().map(SecretValue)
    };
    tokio::time::timeout(Duration::from_secs(30), read)
        .await
        .ok()
        .flatten()
        .ok_or_else(|| conflict(UNREADABLE))
}

fn pending(
    core: &crate::core::Core,
    id: &QuestionId,
    request: &ftll_protocol::RequestId,
) -> Result<Option<(Question, String)>, RpcError> {
    let q = super::question(core, id)
        .map_err(failed)?
        .ok_or_else(|| conflict("This request is gone."))?;
    let name = q
        .secret_name
        .clone()
        .ok_or_else(|| conflict("This question does not take a secret."))?;
    match q.answer.as_deref() {
        Some(SAVED) if store::receipt(core.conn(), request).map_err(failed)?.is_some() => return Ok(None),
        Some(SAVED) => return Err(conflict("Another client already saved this secret.")),
        Some(_) => return Err(conflict("This request was declined.")),
        None => {}
    }
    let secrets = store::secrets(core.conn()).map_err(failed)?;
    if secrets.contains_key(&name) {
        return Err(conflict(
            "This name already exists. Manage it in Settings or decline the request.",
        ));
    }
    if secrets.len() >= MAX_SECRETS {
        return Err(conflict("The vault is full."));
    }
    Ok(Some((q, name)))
}

pub(super) async fn save(
    commander: &Arc<Commander>,
    request: ftll_protocol::RequestId,
    id: QuestionId,
    value: SecretValue,
    one_password: bool,
) -> Result<Reply, RpcError> {
    let request = ftll_protocol::RequestId(format!("private:{id}:{request}"));
    let check = request.clone();
    let key = id.clone();
    let Some((_, name)) = commander.read(move |core| pending(core, &key, &check)).await? else {
        return Ok(Reply::Accepted);
    };
    let value = if one_password {
        let op = op_program().await.ok_or_else(|| conflict(UNREADABLE))?;
        read_ref(op.as_os_str(), value.expose()).await?
    } else {
        value
    };
    if value.expose().is_empty() || value.expose().len() > MAX_SECRET {
        return Err(RpcError::new(
            ErrorCode::BadRequest,
            "Enter a value of up to 64 KiB.",
        ));
    }
    // Recheck both the question and the name under the lock. Saving and answering commit together.
    let changed = commander
        .with(move |inner| -> Result<bool, RpcError> {
            let core = &mut inner.core;
            let Some((mut q, current)) = pending(core, &id, &request)? else {
                return Ok(false);
            };
            if name != current {
                return Err(conflict("The request changed."));
            }
            let reference = crate::secrets::delivery::save(core, &name, value.expose(), true)?
                .ok_or_else(|| conflict("The name is already in use."))?;
            let rev = config::Rev(store::rev(core.conn()).map_err(failed)?.0 + 1);
            let now = ftll_store::now();
            q.answer = Some(SAVED.into());
            q.answered_at = Some(now);
            let json = serde_json::to_string(&q).map_err(failed)?;
            let events = vec![
                Event::Config(config::Event::SecretSet {
                    name: name.clone(),
                    rev,
                }),
                Event::Tool(tool::Event::Answered {
                    question: id.clone(),
                    answer: SAVED.into(),
                }),
            ];
            core.write(events, |tx| {
                store::put_secret(tx, &reference, now)?;
                store::save_receipt(tx, &request, &config::Reply::Changed { rev, changed: true }, now)?;
                store::record_revision(tx, rev, &format!("set secret {name}"), now)?;
                tx.execute(
                    "UPDATE questions SET answered = 1, json = ?2 WHERE id = ?1",
                    [id.as_str(), &json],
                )?;
                Ok(())
            })
            .map_err(failed)?;
            Ok(true)
        })
        .await?;
    if changed {
        commander.loadouts().changed();
        commander.queue_signal().bump();
        commander.hub_signal().bump();
        commander.tools().answers.send_modify(|n| *n = n.wrapping_add(1));
    }
    Ok(Reply::Accepted)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[tokio::test]
    async fn a_reference_is_one_argument_and_a_failed_read_keeps_both_streams_private() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().as_os_str();
        assert!(find_op(path).is_none());
        let op = dir.path().join("op");
        std::fs::write(
            &op,
            r#"#!/bin/sh
if [ "$1" = read ] && [ "$2" = --no-newline ] && [ "$3" = 'op://test/example item/token' ]; then
    printf 'fake value'
else
    printf 'private stdout'
    printf 'private stderr' >&2
    exit 1
fi
"#,
        )
        .unwrap();
        assert!(find_op(path).is_none(), "a plain file cannot read references");
        std::fs::set_permissions(&op, std::fs::Permissions::from_mode(0o700)).unwrap();
        let op = find_op(path).expect("the stand-in is executable");
        let got = read_ref(op.as_os_str(), "op://test/example item/token")
            .await
            .unwrap();
        assert_eq!(got.expose(), "fake value");
        let err = read_ref(op.as_os_str(), "op://test/missing/token")
            .await
            .unwrap_err();
        assert_eq!(err.message, UNREADABLE);
    }
}
