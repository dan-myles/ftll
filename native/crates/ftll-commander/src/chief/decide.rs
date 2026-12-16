//! Decisions (C1 1c, `docs/CHIEF.md` §7.2): what Commander may not do alone becomes a decision in
//! the user's queue, showing **the exact command** it would run, its digest, and Commander's reason.
//!
//! - **Asking** ([`ask`]): any command that needs `admin`, and the outward or irreversible ones in
//!   [`OUTWARD`] even at `operate`. One decision per tool call (its request id), so a resend asks
//!   once.
//! - **Answering** ([`answer`]): Approve runs exactly the stored command, after its digest is
//!   checked again. Decline and dismiss refuse it. While Commander is paused, approving is refused and
//!   the decision keeps waiting.
//! - **Running** ([`run`]): claim each approval before dispatch. A request id alone cannot prevent
//!   a second execution of a local command. After a restart, report an unfinished claim as failed.

use std::sync::Arc;

use ftll_protocol::placement::Delivery;
use ftll_protocol::queue::{Answer, Decision, Entry, Kind};
use ftll_protocol::{Command, ErrorCode, Millis, RequestId, RpcError};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};

use crate::core::Core;
use crate::queue::Answered;
use crate::server::{Commander, router};

/// The chief subject's third step: its decisions.
pub const STEP_3: &str = "
    CREATE TABLE chief_decisions (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        request TEXT NOT NULL UNIQUE,
        name TEXT NOT NULL,
        command TEXT NOT NULL,
        digest TEXT NOT NULL,
        reason TEXT NOT NULL,
        state TEXT NOT NULL,
        result TEXT,
        at INTEGER NOT NULL,
        answered INTEGER
    );
    CREATE INDEX chief_decisions_by_state ON chief_decisions (state, id);
";

/// Commands Commander must ask for even at `operate`: outward (leaving FTLL, or other people see
/// them) or irreversible. Matched against the command's wire name, as a prefix.
pub const OUTWARD: &[&str] = &[
    // Machines that cost money.
    "provision.add",
    "provision.stop",
    "provision.resume",
    "provision.delete",
    "provision.drain",
    "provision.connect",
    "provision.disconnect",
    // Pull requests, issues and pushes: other people see them; a merge lands on a default branch.
    "pr.act",
    "issue.act",
    "git.publish",
    "git.action",
    // A suggestion can start planning. Creating its swarm or repository
    // still needs the person's approval of the exact command.
    "captain.create",
    "captain.promote",
    "hub.enable",
    "project.create",
    "placement.repo_add",
    "git.init",
    // Deletes.
    "thread.delete",
    "thread.clear",
    "thread.rewind",
    "git.worktree_remove",
    "git.restore",
    "project.archive",
    "captain.delete",
    "automation.delete",
    // Messages that leave FTLL, and links others open.
    "slack.",
    "artifact.share",
    // Software on the machines.
    "update.",
];

/// Approve, as the queue offers it.
pub const APPROVE: &str = "Approve";
pub const DECLINE: &str = "Decline";

/// Whether Commander must ask before `name` (a command needing `need`).
pub fn needs_asking(name: &str, admin: bool) -> bool {
    admin || OUTWARD.iter().any(|prefix| name.starts_with(prefix))
}

fn digest(command: &str) -> String {
    Sha256::digest(command.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Puts `command` in the user's queue for Commander's call `request`, once. Returns its id.
pub fn ask(
    tx: &Connection,
    request: &RequestId,
    command: &Command,
    thread: &ftll_protocol::ThreadId,
    card: &Decision,
    now: Millis,
) -> crate::Result<i64> {
    let json = serde_json::to_string(command)?;
    let name = crate::tools::agent::name_of(command);
    let reason = super::guard::reason(request).unwrap_or_else(|| "(no reason given)".into());
    tx.execute(
        "INSERT OR IGNORE INTO chief_decisions (request, name, command, digest, reason, state, at, thread, card)
         VALUES (?1, ?2, ?3, ?4, ?5, 'waiting', ?6, ?7, ?8)",
        params![request.as_str(), name, json, digest(&json), reason, now, thread.as_str(), serde_json::to_string(card)?],
    )?;
    Ok(tx.query_row(
        "SELECT id FROM chief_decisions WHERE request = ?1",
        [request.as_str()],
        |r| r.get(0),
    )?)
}

/// The decisions waiting on the user, as queue entries.
pub fn entries(conn: &Connection) -> crate::Result<Vec<Entry>> {
    let mut statement = conn.prepare(
        "SELECT id, name, command, digest, reason, at, thread, card FROM chief_decisions WHERE state = 'waiting' ORDER BY id LIMIT 50",
    )?;
    let rows = statement.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, Millis>(5)?,
            r.get::<_, Option<String>>(6)?,
            r.get::<_, Option<String>>(7)?,
        ))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (id, name, command, digest, reason, at, thread, card) = row?;
        let decision_card = card
            .as_deref()
            .map(serde_json::from_str::<Box<Decision>>)
            .transpose()?;
        let exact = serde_json::from_str::<serde_json::Value>(&command)
            .and_then(|v| serde_json::to_string_pretty(&v))
            .unwrap_or(command);
        out.push(Entry {
            key: format!("chief:{id}"),
            kind: Kind::Notice,
            urgent: false,
            at,
            title: decision_card.as_ref().map_or_else(|| format!("Construct asks to run {name}"), |card| card.question.clone()),
            detail: format!(
                "Why, in Construct's words: {reason}\n\nExactly what runs if you approve:\n{exact}\n\nsha256 {digest}"
            ),
            project: None,
            thread: thread.map(ftll_protocol::ThreadId),
            machine: None,
            swarm: false,
            options: vec![APPROVE.into(), DECLINE.into()],
            recommended: None,
            other: false,
            in_thread: false,
            decision_card,
            push_hooks: None,
            secret_name: None,
            approval: None,
            notify: false,
            failed: None,
            item: None,
        });
    }
    Ok(out)
}

/// The user answers decision `id` (the queue entry `key`).
pub fn answer(
    core: &mut Core,
    key: &str,
    id: &str,
    answer: &Answer,
    now: Millis,
) -> Result<Answered, RpcError> {
    let internal = |e: crate::Error| RpcError::new(ErrorCode::Internal, e.to_string());
    let id: i64 = id
        .parse()
        .map_err(|_| RpcError::new(ErrorCode::NotFound, "no such decision"))?;
    let row: Option<(String, String, String, String)> = core
        .conn()
        .query_row(
            "SELECT name, command, digest, state FROM chief_decisions WHERE id = ?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()
        .map_err(|e| internal(e.into()))?;
    let Some((name, command, stored, state)) = row else {
        return Err(RpcError::new(ErrorCode::NotFound, "no such decision"));
    };
    if state != "waiting" {
        return Err(RpcError::new(ErrorCode::Conflict, format!("already {state}")));
    }
    let approve = match answer {
        Answer::Text { text } if text == APPROVE => true,
        Answer::Text { text } if text == DECLINE => false,
        Answer::Dismiss => false,
        _ => return Err(RpcError::new(ErrorCode::BadRequest, "Choose Approve or Decline.")),
    };
    if approve && digest(&command) != stored {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "the command changed since Construct asked; it won't run. Decline it.",
        ));
    }
    if approve && super::guard::paused(core.conn()).map_err(internal)?.is_some() {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            "Construct is paused. Resume it, then approve this again.",
        ));
    }
    let state = if approve { "approved" } else { "declined" };
    let title = format!("Construct asks to run {name}");
    let event = ftll_protocol::Event::Queue(ftll_protocol::queue::Event::Answered {
        entry: key.to_owned(),
        answer: answer.clone(),
    });
    core.write(vec![event], |tx| {
        tx.execute(
            "UPDATE chief_decisions SET state = ?2, answered = ?3 WHERE id = ?1 AND state = 'waiting'",
            params![id, state, now],
        )?;
        if !approve {
            crate::captain::inbox::insert(
                tx,
                &ftll_protocol::captain::CaptainId(super::ID.into()),
                ftll_protocol::hub::InboxKind::OutboxAnswered,
                None,
                None,
                &format!("The user declined your decision {id} ({name})"),
                "it did not run",
                &format!("decision:{id}"),
                now,
            )?;
            super::guard::audit(
                tx,
                &RequestId(format!("decision/{id}")),
                &name,
                None,
                "declined by the user",
                now,
            )?;
        }
        crate::queue::claim_in(
            tx,
            key,
            &title,
            &serde_json::to_string(answer)?,
            0,
            "done",
            None,
            now,
        )
    })
    .map_err(internal)?;
    Ok(Answered::Here {
        question: false,
        hub: true,
    })
}

/// Runs approved decisions as they come, for as long as the commander lives: woken by every
/// change to the queue (an answer is one).
pub async fn drive(commander: std::sync::Weak<Commander>) {
    let mut changes = match commander.upgrade() {
        Some(strong) => strong.queue_signal().subscribe(),
        None => return,
    };
    loop {
        let Some(strong) = commander.upgrade() else {
            return;
        };
        if let Err(error) = run(strong).await {
            tracing::error!(%error, "could not process approved decisions");
        }
        if changes.changed().await.is_err() {
            return;
        }
    }
}

struct Approved {
    id: i64,
    name: String,
    command: String,
    digest: String,
}

fn claim(conn: &Connection) -> crate::Result<Option<Approved>> {
    let next = conn
        .query_row(
            "SELECT id, name, command, digest FROM chief_decisions
             WHERE state = 'approved' ORDER BY id LIMIT 1",
            [],
            |r| {
                Ok(Approved {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    command: r.get(2)?,
                    digest: r.get(3)?,
                })
            },
        )
        .optional()?;
    if let Some(row) = &next {
        let changed = conn.execute(
            "UPDATE chief_decisions SET state = 'running' WHERE id = ?1 AND state = 'approved'",
            [row.id],
        )?;
        if changed != 1 {
            return Err(rusqlite::Error::StatementChangedRows(changed).into());
        }
    }
    Ok(next)
}

/// Runs approved decisions as the user. Only an unclaimed approval can survive a restart and run.
pub async fn run(commander: Arc<Commander>) -> crate::Result<()> {
    while let Some(approved) = commander.with(|inner| claim(inner.core.conn())).await? {
        let id = approved.id;
        let outcome = match serde_json::from_str::<Command>(&approved.command) {
            Ok(_) if digest(&approved.command) != approved.digest => Err(RpcError::new(
                ErrorCode::Conflict,
                "The command changed after approval. It did not run.",
            )),
            Ok(command) => {
                router::command(
                    &commander,
                    RequestId(format!("queue/chief:{id}/0")),
                    command,
                    Delivery::Now,
                )
                .await
            }
            Err(error) => Err(RpcError::new(ErrorCode::Internal, error.to_string())),
        };
        let (state, result) = match &outcome {
            Ok(_) => ("ran", "it ran".to_owned()),
            Err(error) => ("failed", format!("it failed: {}", error.message)),
        };
        commander
            .with(move |inner| finish(&mut inner.core, id, &approved.name, state, &result))
            .await?;
    }
    Ok(())
}

/// Run before starting any drivers, when no live command can own a claim.
pub(crate) fn recover(core: &mut Core) -> crate::Result<()> {
    while let Some((id, name)) = core
        .conn()
        .query_row(
            "SELECT id, name FROM chief_decisions WHERE state = 'running' ORDER BY id LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get::<_, String>(1)?)),
        )
        .optional()?
    {
        finish(
            core,
            id,
            &name,
            "failed",
            "interrupted before FTLL could confirm it ran",
        )?;
    }
    Ok(())
}

fn finish(core: &mut Core, id: i64, name: &str, state: &str, result: &str) -> crate::Result<()> {
    let now = core.now();
    core.write(Vec::new(), |tx| {
        let changed = tx.execute(
            "UPDATE chief_decisions SET state = ?2, result = ?3 WHERE id = ?1 AND state = 'running'",
            params![id, state, result],
        )?;
        if changed != 1 {
            return Err(rusqlite::Error::StatementChangedRows(changed).into());
        }
        super::guard::audit(tx, &RequestId(format!("decision/{id}")), name, None, result, now)?;
        crate::captain::inbox::insert(
            tx,
            &ftll_protocol::captain::CaptainId(super::ID.into()),
            ftll_protocol::hub::InboxKind::OutboxAnswered,
            None,
            None,
            &format!("The user approved your decision {id} ({name}): {result}"),
            "",
            &format!("decision:{id}"),
            now,
        )?;
        Ok(())
    })?;
    core.hub_signal().bump();
    Ok(())
}
