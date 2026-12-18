//! The Outbox (`docs/COMMANDER.md` §3.3): `notify_user`, Commander or a project's PM telling or asking the user,
//! and the answer going back to it as an inbox event.
//!
//! - A notice's id comes from the tool call's request id, so a resent call sends one notice.
//! - Inside the dedupe window (`attention.dedupe_minutes`) a notice with the same key (its
//!   `dedupe`, else its title) that is still unanswered is the same notice: its count of repeats
//!   moves and nothing new waits or notifies.
//! - Notices live in `queue_notices` (the queue's subject, [`crate::queue::QUEUE`]); `attention`
//!   and `urgent` ones are entries of the decision queue until answered.
//! - Answering one ([`answer`]) marks it answered, claims its queue entry and adds the PM's
//!   `outbox_answered` inbox event (origin `notice:<id>`, unique) in one transaction, so however
//!   often it is answered, on however many devices, the PM hears once.

use ftll_mcp::tools::hub::{Args, NAME};
use ftll_protocol::hub::InboxKind;
use ftll_protocol::hub::outbox::{Ask, Notice, NoticeId};
use ftll_protocol::queue::{self, Answer};
use ftll_protocol::tool::ToolResult;
use ftll_protocol::{ErrorCode, Event, MachineId, Millis, ProjectId, RpcError, ThreadId};
use rusqlite::{OptionalExtension, params};

use crate::core::Core;
use crate::queue::Answered;
use crate::tools::{BoxFuture, Ctx, Done, Handler};

/// `project_hub`: the project's own tools, registered once. `notify_user` runs here; the timers
/// (`schedule_timer`, `list_timers`, `cancel_timer`) run in [`crate::scheduler::tool::run`].
pub struct HubTool;

impl Handler for HubTool {
    fn name(&self) -> &'static str {
        NAME
    }

    fn run<'a>(&'a self, ctx: &'a Ctx, arguments: serde_json::Value) -> BoxFuture<'a, Done> {
        Box::pin(async move {
            // One tool, by action: the Outbox's here, the timers' in the scheduler.
            let ask = match Args::parse(&arguments) {
                Ok(Args::Notify(notify)) => match notify.ask() {
                    Ok(ask) => ask,
                    Err(result) => return result.into(),
                },
                Ok(Args::Timer(timer)) => return crate::scheduler::tool::run(ctx, timer).await,
                // Dreaming (H8)
                Ok(Args::TriggerDream) => return crate::hub::dream::tool::trigger(ctx).await,
                // Hub finish (H11)
                Ok(Args::Federation(federation)) => return federation_run(ctx, federation).await,
                Err(result) => return result.into(),
            };
            let (thread, machine, project) = (
                ctx.caller.id().clone(),
                ctx.caller.machine.clone(),
                ctx.caller.project().clone(),
            );
            let id = NoticeId(format!("n:{}", ctx.request));
            let level = ask.level();
            let sent = ctx
                .commander
                .with(move |inner| {
                    notify(
                        &mut inner.core,
                        id,
                        &thread,
                        &machine,
                        &project,
                        ask,
                        ftll_store::now(),
                    )
                })
                .await;
            match sent {
                Ok(Sent::New(id)) => {
                    ctx.commander.queue_signal().bump();
                    let tail = if level.queued() {
                        " It waits in their Inbox; their answer comes to your inbox as an `outbox_answered` event."
                    } else {
                        " It doesn't wait for an answer."
                    };
                    Done::kept(ToolResult::ok(format!(
                        "Sent to the user as notice {id} ({}).{tail}",
                        level.name()
                    )))
                }
                Ok(Sent::Repeat(id)) => Done::kept(ToolResult::ok(format!(
                    "The user has this already, as notice {id}, not answered yet: it counts as a repeat and \
                     doesn't notify again."
                ))),
                Err(error) => Done::fresh(ToolResult::error(error.message)),
            }
        })
    }
}

// Hub finish (H11)
/// `list_hubs`, `message_project`, `bootstrap_project` and `groom_board`.
async fn federation_run(ctx: &Ctx, args: ftll_mcp::tools::federation::FederationArgs) -> Done {
    use ftll_mcp::tools::federation::FederationArgs;
    match args {
        FederationArgs::ListHubs => crate::hub::federation::list_hubs(ctx).await,
        FederationArgs::MessageProject(message) => crate::hub::federation::message(ctx, message).await,
        FederationArgs::BootstrapProject(boot) => crate::hub::bootstrap::bootstrap(ctx, boot).await,
        FederationArgs::GroomBoard => {
            let project = ctx.caller.project().clone();
            let groomed = ctx
                .commander
                .read(move |core| crate::hub::grooming::groom(core.conn(), &project, ftll_store::now()))
                .await;
            match groomed {
                Ok(suggestions) => Done::fresh(ToolResult::json(&serde_json::json!({
                    "suggestions": suggestions,
                    "note": "Nothing changed. Apply what you agree with through project_board (update: labels, \
                             priority; cancel), and leave the rest.",
                }))),
                Err(error) => Done::fresh(ToolResult::error(error.to_string())),
            }
        }
    }
}

/// How a `notify_user` went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Sent {
    New(NoticeId),
    /// The same notice, still unanswered inside the dedupe window.
    Repeat(NoticeId),
}

pub(crate) fn load(conn: &rusqlite::Connection, id: &NoticeId) -> crate::Result<Option<Notice>> {
    let json: Option<String> = conn
        .query_row(
            "SELECT json FROM queue_notices WHERE id = ?1",
            [id.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    Ok(json.map(|json| serde_json::from_str(&json)).transpose()?)
}

/// Sends a notice from the project's lead or Commander's own session.
pub fn notify(
    core: &mut Core,
    id: NoticeId,
    thread: &ThreadId,
    machine: &MachineId,
    project: &ProjectId,
    ask: Ask,
    now: Millis,
) -> Result<Sent, RpcError> {
    let conn = core.conn();
    if let Some(known) = load(conn, &id).map_err(RpcError::internal)? {
        return Ok(Sent::New(known.id));
    }
    let leads = crate::hub::pm_project(conn, thread).map_err(RpcError::internal)?;
    let chief = crate::chief::is_chief(conn, thread).map_err(RpcError::internal)?
        && crate::chief::project(conn).map_err(RpcError::internal)?.as_ref() == Some(project);
    if chief
        && crate::chief::guard::paused(conn)
            .map_err(RpcError::internal)?
            .is_some()
    {
        return Err(RpcError::new(ErrorCode::Conflict, "Construct is paused."));
    }
    if !chief && leads.as_ref() != Some(project) {
        return Err(RpcError::new(
            ErrorCode::Forbidden,
            "Only Construct or a swarm's lead thread can notify the user. To ask the user something, call `ftll_ask_user`.",
        ));
    }
    let mut ask = ask.check().map_err(|e| RpcError::new(ErrorCode::BadRequest, e))?;
    if !ask.options.is_empty() || ask.decision_card.is_some() {
        let card = ask
            .decision_card
            .as_mut()
            .ok_or_else(|| RpcError::new(ErrorCode::BadRequest, ftll_mcp::tools::decision::USAGE))?;
        ftll_mcp::tools::decision::check(card, Some(&ask.title), &ask.options)
            .map_err(|e| RpcError::new(ErrorCode::BadRequest, e.text))?;
    }
    let dedupe = ask.dedupe.clone().unwrap_or_else(|| ask.title.to_lowercase());
    let window = crate::queue::policy(core)
        .map_err(RpcError::internal)?
        .dedupe_ms();
    if window > 0 {
        let held: Option<String> = core
            .conn()
            .query_row(
                "SELECT json FROM queue_notices WHERE project = ?1 AND dedupe = ?2 AND answered = 0
                   AND at >= ?3 ORDER BY at DESC LIMIT 1",
                params![project.as_str(), dedupe, now - window],
                |r| r.get(0),
            )
            .optional()
            .map_err(RpcError::internal)?;
        if let Some(json) = held {
            let mut notice: Notice = serde_json::from_str(&json).map_err(RpcError::internal)?;
            notice.repeats += 1;
            let json = serde_json::to_string(&notice).map_err(RpcError::internal)?;
            let id = notice.id.clone();
            core.write(Vec::new(), move |tx| {
                tx.execute(
                    "UPDATE queue_notices SET json = ?2 WHERE id = ?1",
                    params![id.as_str(), json],
                )?;
                Ok(())
            })
            .map_err(RpcError::internal)?;
            return Ok(Sent::Repeat(notice.id));
        }
    }
    let open: i64 = core
        .conn()
        .query_row(
            "SELECT count(*) FROM queue_notices WHERE project = ?1 AND answered = 0 AND level IN ('attention', 'urgent')",
            [project.as_str()],
            |r| r.get(0),
        )
        .map_err(RpcError::internal)?;
    if ask.level().queued() && open >= crate::queue::MAX_OPEN_NOTICES {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            format!(
                "The user has {open} of this swarm's notices waiting already. Wait for answers before asking more."
            ),
        ));
    }
    let notice = Notice {
        id: id.clone(),
        project: project.clone(),
        thread: thread.clone(),
        machine: machine.clone(),
        level: ask.level(),
        title: ask.title,
        body: ask.body,
        options: ask.options,
        decision_card: ask.decision_card,
        recommended: ask.recommended,
        dedupe: ask.dedupe,
        repeats: 0,
        at: now,
        answer: None,
        answered_at: None,
    };
    let event = Event::Queue(queue::Event::Notice {
        notice: Box::new(notice.clone()),
    });
    core.write(vec![event], move |tx| {
        insert(tx, &notice, &dedupe)?;
        if chief {
            tx.execute(
                "INSERT INTO chief_notices (entry, at) VALUES (?1, ?2)",
                params![notice.id.as_str(), now],
            )?;
            let request = ftll_protocol::RequestId(notice.id.as_str().trim_start_matches("n:").into());
            crate::chief::guard::audit(
                tx,
                &request,
                "notify_user",
                Some(&notice.title),
                notice.level.name(),
                now,
            )?;
        }
        Ok(())
    })
    .map_err(RpcError::internal)?;
    tracing::info!(notice = %id, %project, "a swarm notified the user");
    Ok(Sent::New(id))
}

/// Store a notice in the transaction with the action that produced it.
/// The caller includes its queue event in the same commit.
pub(crate) fn insert(tx: &rusqlite::Connection, notice: &Notice, dedupe: &str) -> crate::Result<()> {
    tx.execute(
        "INSERT INTO queue_notices (id, project, thread, level, dedupe, at, answered, json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7)",
        params![
            notice.id.as_str(),
            notice.project.as_str(),
            notice.thread.as_str(),
            notice.level.name(),
            dedupe,
            notice.at,
            serde_json::to_string(notice)?
        ],
    )?;
    Ok(())
}

/// Answers notice `id` (queue entry `key`): the PM gets an `outbox_answered` inbox event.
pub fn answer(
    core: &mut Core,
    key: &str,
    id: &NoticeId,
    answer: Answer,
    now: Millis,
) -> Result<Answered, RpcError> {
    let mut notice = load(core.conn(), id)
        .map_err(RpcError::internal)?
        .ok_or_else(|| RpcError::new(ErrorCode::NotFound, format!("no notice {id}")))?;
    let words = match &answer {
        Answer::Text { text } => {
            if notice.options.is_empty() {
                return Err(RpcError::new(
                    ErrorCode::BadRequest,
                    "this notice only tells; dismiss it",
                ));
            }
            text.clone()
        }
        Answer::Dismiss => "(dismissed without an answer)".to_owned(),
        Answer::Approval { .. } | Answer::Answers { .. } => {
            return Err(RpcError::new(ErrorCode::BadRequest, "a notice takes words"));
        }
    };
    if notice.answer.is_some() {
        // Answered before this claim was written (a commander older than the queue's claims):
        // the same words again are a repeat, others a conflict.
        return if notice.answer.as_deref() == Some(words.as_str()) {
            Ok(Answered::Again)
        } else {
            Err(RpcError::new(ErrorCode::Conflict, "already answered"))
        };
    }
    notice.answer = Some(words.clone());
    notice.answered_at = Some(now);
    let json = serde_json::to_string(&notice).map_err(RpcError::internal)?;
    let answer_json = serde_json::to_string(&answer).map_err(RpcError::internal)?;
    let summary = match &answer {
        Answer::Dismiss => format!("The user dismissed \"{}\"", notice.title),
        _ => format!("The user answered \"{}\": {words}", notice.title),
    };
    let detail = format!("notice {}", notice.id);
    let event = Event::Queue(queue::Event::Answered {
        entry: key.to_owned(),
        answer,
    });
    let (key, id) = (key.to_owned(), notice.id.clone());
    let (project, thread, machine, title) = (
        notice.project.clone(),
        notice.thread.clone(),
        notice.machine.clone(),
        notice.title.clone(),
    );
    core.write(vec![event], move |tx| {
        tx.execute(
            "UPDATE queue_notices SET answered = 1, json = ?2 WHERE id = ?1",
            params![id.as_str(), json],
        )?;
        // Ownership survives rotation of the session that asked.
        if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM chief_notices WHERE entry = ?1)",
            [id.as_str()],
            |r| r.get::<_, bool>(0),
        )? {
            crate::captain::inbox::insert(
                tx,
                &ftll_protocol::captain::CaptainId(crate::chief::ID.into()),
                InboxKind::OutboxAnswered,
                Some(&thread),
                Some(&machine),
                &summary,
                &detail,
                &format!("notice:{id}"),
                now,
            )?;
        } else {
            crate::hub::inbox::insert(
                tx,
                &project,
                InboxKind::OutboxAnswered,
                Some(&thread),
                Some(&machine),
                &summary,
                &detail,
                &format!("notice:{id}"),
                now,
            )?;
        }
        crate::queue::claim_in(tx, &key, &title, &answer_json, 0, "done", None, now)
    })
    .map_err(RpcError::internal)?;
    Ok(Answered::Here {
        question: false,
        hub: true,
    })
}

/// Every notice, newest first, for checks.
#[doc(hidden)]
pub fn notices(core: &Core) -> crate::Result<Vec<Notice>> {
    let mut statement = core
        .conn()
        .prepare("SELECT json FROM queue_notices ORDER BY at DESC, id")?;
    let rows = statement.query_map([], |r| r.get::<_, String>(0))?;
    let mut notices = Vec::new();
    for json in rows {
        notices.push(serde_json::from_str(&json?)?);
    }
    Ok(notices)
}
