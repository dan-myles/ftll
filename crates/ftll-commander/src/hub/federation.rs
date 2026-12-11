//! Swarms talking across projects (H11): `list_hubs` and `message_project`.
//!
//! - **Who.** Any agent may list the swarms. Only a swarm's orchestrator, as its link names it,
//!   messages another project's; a project that turned messages off (`accept_messages: false`)
//!   refuses them.
//! - **Hops.** A message starts at hop 1; answering one (`reply_to`, or a message from the same
//!   project in the wake the orchestrator is working on) is one more. Past
//!   [`MAX_PROJECT_HOPS`] it is refused, so two orchestrators can't keep each other awake. The hop
//!   is the commander's count (`hub_messages`), never an argument.
//! - **Once.** A message is kept under its sender, target and key (its `dedupe`, else the call's
//!   request id) in the transaction that puts it in the target's inbox, so a retry finds it there
//!   and delivers nothing new.
//!
//! [`MAX_PROJECT_HOPS`]: ftll_mcp::tools::federation::MAX_PROJECT_HOPS

use ftll_mcp::tools::federation::{MAX_PROJECT_HOPS, Message};
use ftll_protocol::hub::InboxKind;
use ftll_protocol::tool::ToolResult;
use ftll_protocol::{ErrorCode, Millis, ProjectId, RpcError, ThreadId};
use rusqlite::{OptionalExtension, params};
use serde_json::json;

use super::{inbox, load, pm_project, rows};
use crate::core::Core;
use crate::tools::{Ctx, Done};

fn refused(code: ErrorCode, message: impl Into<String>) -> RpcError {
    RpcError::new(code, message.into())
}

fn internal(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::Internal, error.to_string())
}

fn name_of(core: &Core, project: &ProjectId) -> String {
    core.project(project)
        .ok()
        .flatten()
        .map_or_else(|| project.to_string(), |p| p.name)
}

/// `list_hubs`: every project with its swarm on.
pub fn list(core: &Core) -> crate::Result<serde_json::Value> {
    let hubs: Vec<_> = rows(core.conn())?
        .into_iter()
        .filter(|row| row.enabled)
        .map(|row| {
            json!({
                "project": row.project,
                "name": name_of(core, &row.project),
                "goal": row.settings.goal,
                "orchestrator": row.pm,
                "accepts_messages": row.settings.accepts_messages(),
            })
        })
        .collect();
    Ok(json!({ "hubs": hubs }))
}

/// How one `message_project` went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delivered {
    /// Put in the target's inbox as event `event`, at `hop`.
    New { event: u64, hop: u32 },
    /// Delivered before under the same key: nothing new.
    Repeat { event: u64, hop: u32 },
}

/// The hop of the message that inbox event `event` of `project` delivered, if it is one.
fn hop_of_event(
    conn: &rusqlite::Connection,
    project: &ProjectId,
    event: u64,
) -> crate::Result<Option<(u32, ProjectId)>> {
    Ok(conn
        .query_row(
            "SELECT m.hop, m.sender FROM hub_messages m JOIN hub_inbox i ON i.id = m.inbox
              WHERE m.inbox = ?1 AND i.project = ?2",
            params![event as i64, project.as_str()],
            |r| {
                Ok((
                    u32::try_from(r.get::<_, i64>(0)?).unwrap_or(u32::MAX),
                    ProjectId(r.get(1)?),
                ))
            },
        )
        .optional()?)
}

/// The highest hop among messages from `from` in the wake `project`'s orchestrator is working on
/// (its newest wake, while sending or sent): answering them without `reply_to` is still an answer.
fn hop_in_open_wake(
    conn: &rusqlite::Connection,
    project: &ProjectId,
    from: &ProjectId,
) -> crate::Result<u32> {
    let hop: Option<i64> = conn.query_row(
        "SELECT max(m.hop) FROM hub_messages m JOIN hub_inbox i ON i.id = m.inbox
          WHERE i.project = ?1 AND m.sender = ?2 AND i.wake = (
            SELECT id FROM hub_wakes WHERE project = ?1 AND state IN ('sending', 'sent')
             ORDER BY id DESC LIMIT 1)",
        params![project.as_str(), from.as_str()],
        |r| r.get(0),
    )?;
    Ok(hop.map_or(0, |h| u32::try_from(h).unwrap_or(u32::MAX)))
}

/// Sends `message` from `caller`, the orchestrator of `sender`'s swarm, under `key`. Everything is
/// checked and written under the core's lock, in one transaction.
pub fn send(
    core: &mut Core,
    caller: &ThreadId,
    sender: &ProjectId,
    message: &Message,
    key: &str,
    now: Millis,
) -> Result<Delivered, RpcError> {
    message.check().map_err(|e| refused(ErrorCode::BadRequest, e))?;
    let conn = core.conn();
    let mine = load(conn, sender).map_err(internal)?;
    let orchestrates = mine.as_ref().is_some_and(|row| row.enabled)
        && pm_project(conn, caller).map_err(internal)?.as_ref() == Some(sender);
    if !orchestrates {
        return Err(refused(
            ErrorCode::Forbidden,
            "Only a swarm's orchestrator messages another project's.",
        ));
    }
    let target = &message.project;
    if target == sender {
        return Err(refused(
            ErrorCode::BadRequest,
            "That is your own project. Post on its Board, or message its threads with ftll_thread send.",
        ));
    }
    // A retry under the same key delivered already: the same answer, nothing new.
    let kept: Option<(i64, i64)> = conn
        .query_row(
            "SELECT inbox, hop FROM hub_messages WHERE sender = ?1 AND target = ?2 AND key = ?3",
            params![sender.as_str(), target.as_str(), key],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(internal)?;
    if let Some((event, hop)) = kept {
        return Ok(Delivered::Repeat {
            event: u64::try_from(event).unwrap_or_default(),
            hop: u32::try_from(hop).unwrap_or_default(),
        });
    }
    let Some(theirs) = load(conn, target).map_err(internal)?.filter(|row| row.enabled) else {
        return Err(refused(
            ErrorCode::NotFound,
            format!("Project {target} has no swarm on. list_hubs has the ones that do."),
        ));
    };
    if !theirs.settings.accepts_messages() {
        return Err(refused(
            ErrorCode::Forbidden,
            format!("Project {target} doesn't take messages from other projects."),
        ));
    }
    let mut hop = 1 + hop_in_open_wake(conn, sender, target).map_err(internal)?;
    if let Some(event) = message.reply_to {
        let Some((replied, from)) = hop_of_event(conn, sender, event).map_err(internal)? else {
            return Err(refused(
                ErrorCode::BadRequest,
                format!("Inbox event {event} isn't a message from another project to yours."),
            ));
        };
        if &from != target {
            return Err(refused(
                ErrorCode::BadRequest,
                format!("Inbox event {event} came from project {from}, not {target}."),
            ));
        }
        hop = hop.max(replied + 1);
    }
    if hop > MAX_PROJECT_HOPS {
        return Err(refused(
            ErrorCode::Conflict,
            format!(
                "This would be hop {hop} between the two projects; a conversation goes {MAX_PROJECT_HOPS} hops (a \
                 message and its answer). Settle it in your own project, or ask the user with notify_user."
            ),
        ));
    }
    let from_name = name_of(core, sender);
    let subject = message.subject.trim().to_owned();
    let body = message.body.trim().to_owned();
    let (sender, target, key) = (sender.clone(), target.clone(), key.to_owned());
    let origin = format!("message:{sender}:{key}");
    let mut delivered = None;
    core.write(Vec::new(), |tx| {
        inbox::insert(
            tx,
            &target,
            InboxKind::ProjectMessage,
            None,
            None,
            &format!("{from_name} wrote: {subject}"),
            "",
            &origin,
            now,
        )?;
        let event: i64 = tx.query_row("SELECT id FROM hub_inbox WHERE origin = ?1", [&origin], |r| r.get(0))?;
        // What only the model needs: the body, who sent it, and how to answer.
        let answer = if hop < MAX_PROJECT_HOPS {
            format!(
                "answer with project_hub message_project, project {sender}, reply_to {event}; that answer ends \
                 the exchange"
            )
        } else {
            "this answers your message; the exchange ends here, so don't reply".to_owned()
        };
        let detail = format!("from project {sender} (\"{from_name}\"), hop {hop} of {MAX_PROJECT_HOPS}; {answer}. {body}");
        tx.execute(
            "UPDATE hub_inbox SET detail = ?2 WHERE id = ?1",
            params![event, detail.trim_end()],
        )?;
        tx.execute(
            "INSERT INTO hub_messages (sender, target, key, hop, inbox, at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![sender.as_str(), target.as_str(), key, hop, event, now],
        )?;
        delivered = Some(event);
        Ok(())
    })
    .map_err(internal)?;
    core.hub_signal().bump();
    Ok(Delivered::New {
        event: delivered.and_then(|e| u64::try_from(e).ok()).unwrap_or_default(),
        hop,
    })
}

/// `message_project`, run for the tool.
pub async fn message(ctx: &Ctx, message: Message) -> Done {
    let (caller, sender) = (ctx.caller.id().clone(), ctx.caller.project().clone());
    let key = message
        .dedupe
        .clone()
        .unwrap_or_else(|| format!("request:{}", ctx.request));
    let sent = ctx
        .commander
        .with(move |inner| {
            send(
                &mut inner.core,
                &caller,
                &sender,
                &message,
                &key,
                ftll_store::now(),
            )
        })
        .await;
    match sent {
        Ok(Delivered::New { event, hop }) => Done::kept(ToolResult::json(&json!({
            "delivered": true, "event": event, "hop": hop,
            "note": "It wakes that project's orchestrator; its answer, if any, comes to your inbox as a project_message.",
        }))),
        Ok(Delivered::Repeat { event, hop }) => Done::kept(ToolResult::json(&json!({
            "delivered": false, "event": event, "hop": hop,
            "note": "Delivered before under this dedupe key; nothing new was sent.",
        }))),
        Err(error) => Done::fresh(ToolResult::error(error.message)),
    }
}

/// `list_hubs`, run for the tool.
pub async fn list_hubs(ctx: &Ctx) -> Done {
    match ctx.commander.read(list).await {
        Ok(listed) => Done::fresh(ToolResult::json(&listed)),
        Err(error) => Done::fresh(ToolResult::error(error.to_string())),
    }
}

/// Inbox events of `project` that other projects' orchestrators sent, oldest first, as
/// `(event, detail)`: a seam for tests.
#[doc(hidden)]
pub fn received(core: &Core, project: &ProjectId) -> crate::Result<Vec<(u64, String)>> {
    let mut statement = core.conn().prepare(
        "SELECT i.id, i.detail FROM hub_messages m JOIN hub_inbox i ON i.id = m.inbox
          WHERE m.target = ?1 ORDER BY i.id",
    )?;
    let rows = statement.query_map([project.as_str()], |r| {
        Ok((u64::try_from(r.get::<_, i64>(0)?).unwrap_or_default(), r.get(1)?))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
