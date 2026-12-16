//! The Board's part of the decision queue (`docs/COMMANDER.md` §3.8): what on a Board only a
//! person can settle, as queue entries, and their answers carried back through [`super::apply`].
//!
//! - `board:grant:<project>:<seq>:<cap>.<ask>`: a task wants a review round past its cap. "Grant another
//!   round" grants it ([`Op::Grant`]); dismissing it declines ([`Op::Decline`]), and its worker
//!   hears either way. A later ask gets a new key even if the cap stays put.
//! - `board:post:<project>:<post>`: a question or review post no agent was asked. Words answer it
//!   on the Board ([`Op::Post`] with `answers`); dismissing it stops it waiting ([`Op::Settle`]).
//!
//! Each answer runs under the request id `queue/<entry>`, so the queue's own claim and the Board's
//! receipt both make it land once.

use ftll_protocol::hub::board::{GENERAL, PostKind};
use ftll_protocol::queue::{Answer, Entry, Kind};
use ftll_protocol::{ErrorCode, Millis, ProjectId, RequestId, RpcError, ThreadId};
use rusqlite::params;

use super::{Op, Who, apply, int, load, seq_of, short};
use crate::core::Core;

/// The one option a grant offers.
pub const GRANT: &str = "Grant another round";

fn entry(key: String, at: Millis, title: String) -> Entry {
    Entry {
        key,
        kind: Kind::Question,
        urgent: false,
        at,
        title,
        detail: String::new(),
        project: None,
        thread: None,
        machine: None,
        swarm: false,
        options: Vec::new(),
        recommended: None,
        other: false,
        in_thread: false,
        decision_card: None,
        push_hooks: None,
        secret_name: None,
        approval: None,
        notify: false,
        failed: None,
        item: None,
    }
}

/// An existing ask keeps its key when an old database opens.
fn grant_key(cap: i64, ask: u64) -> String {
    if ask == 0 {
        cap.to_string()
    } else {
        format!("{cap}.{ask}")
    }
}

/// Every Board item waiting on the user, on every project, oldest first (at most `limit`).
pub fn entries(core: &Core, limit: usize) -> crate::Result<Vec<Entry>> {
    let conn = core.conn();
    let mut out = Vec::new();
    let mut statement = conn.prepare_cached(
        "SELECT project, seq, title, round, cap, lease_thread, lease_machine, updated, review_ask FROM board_tasks
          WHERE review_waiting = 1 ORDER BY updated, project, seq LIMIT ?1",
    )?;
    let rows = statement.query_map([limit as i64], |r| {
        Ok((
            ProjectId(r.get(0)?),
            seq_of(r.get(1)?),
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, i64>(4)?,
            r.get::<_, Option<String>>(5)?,
            r.get::<_, Option<String>>(6)?,
            r.get::<_, Millis>(7)?,
            r.get::<_, u64>(8)?,
        ))
    })?;
    for row in rows {
        let (project, seq, title, round, cap, holder, machine, at, ask) = row?;
        let mut e = entry(
            format!("board:grant:{project}:{seq}:{}", grant_key(cap, ask)),
            at,
            format!("#{seq} {title} wants review round {}", round + 1),
        );
        e.detail = format!(
            "It has had {round} review rounds, its cap. Grant one more, or dismiss to leave it at {round}."
        );
        e.options = vec![GRANT.to_owned()];
        e.swarm = true;
        e.thread = holder.map(ThreadId);
        e.machine = machine.map(ftll_protocol::MachineId);
        e.project = Some(project);
        out.push(e);
    }
    let mut statement = conn.prepare_cached(
        "SELECT project, id, kind, thread, author, body, at FROM board_posts WHERE waiting = 1 ORDER BY id LIMIT ?1",
    )?;
    let rows = statement.query_map([limit as i64], |r| {
        Ok((
            ProjectId(r.get(0)?),
            seq_of(r.get(1)?),
            r.get::<_, String>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, Millis>(6)?,
        ))
    })?;
    for row in rows {
        let (project, post, kind, thread, author, body, at) = row?;
        let first: String = body
            .lines()
            .next()
            .unwrap_or_default()
            .chars()
            .take(160)
            .collect();
        let what = if kind == PostKind::Review.name() {
            "asks for a review"
        } else {
            "asks"
        };
        let mut e = entry(format!("board:post:{project}:{post}"), at, first);
        e.detail = format!("{author} {what} on the Board:\n\n{body}");
        e.other = true;
        e.thread = thread.map(ThreadId);
        e.project = Some(project);
        out.push(e);
    }
    out.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.key.cmp(&b.key)));
    out.truncate(limit);
    Ok(out)
}

fn unknown() -> RpcError {
    RpcError::new(ErrorCode::NotFound, "no such entry")
}

/// Carries `answer` to entry `key` (`board:<rest>`) back to its Board. Returns the record's title.
pub fn answer(core: &mut Core, key: &str, rest: &str, answer: &Answer) -> Result<String, RpcError> {
    let request = RequestId(format!("queue/{key}"));
    let (what, rest) = rest.split_once(':').ok_or_else(unknown)?;
    let (place, id) = rest.rsplit_once(':').ok_or_else(unknown)?;
    match what {
        "grant" => {
            let (project, seq) = place.rsplit_once(':').ok_or_else(unknown)?;
            let (project, seq) = (
                ProjectId(project.to_owned()),
                seq.parse::<u64>().map_err(|_| unknown())?,
            );
            // A crash between applying the answer and recording it in the queue
            // leaves a receipt. Allow that replay even though the ask is gone.
            let applied = super::receipt(core.conn(), &request)
                .map_err(RpcError::internal)?
                .is_some();
            let row = load(core.conn(), &project, seq)
                .map_err(|e| RpcError::new(ErrorCode::Internal, e.to_string()))?
                .ok_or_else(unknown)?;
            if !applied && (!row.review.waiting || grant_key(i64::from(row.review.cap), row.review.ask) != id)
            {
                return Err(RpcError::new(
                    ErrorCode::Conflict,
                    "This review request changed. Check the Board.",
                ));
            }
            let op = match answer {
                Answer::Text { text } if text == GRANT => Op::Grant {
                    seq,
                    ask: row.review.ask,
                },
                Answer::Dismiss => Op::Decline { seq },
                _ => {
                    return Err(RpcError::new(
                        ErrorCode::BadRequest,
                        format!("this entry's answer is {GRANT}, or dismiss it"),
                    ));
                }
            };
            apply(core, &request, &Who::User, &project, op)?;
            Ok(format!("#{seq} {}: another review round", row.title))
        }
        "post" => {
            let project = ProjectId(place.to_owned());
            let post = id.parse::<u64>().map_err(|_| unknown())?;
            let found: Option<(String, String)> = core
                .conn()
                .query_row(
                    "SELECT channel, body FROM board_posts WHERE project = ?1 AND id = ?2",
                    params![project.as_str(), int(post)],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .ok();
            let (channel, body) = found.ok_or_else(unknown)?;
            let op = match answer {
                Answer::Text { text } => Op::Post {
                    channel: Some(if channel.is_empty() {
                        GENERAL.to_owned()
                    } else {
                        channel
                    }),
                    kind: PostKind::Decision,
                    body: text.clone(),
                    task: None,
                    mentions: Vec::new(),
                    answers: Some(post),
                },
                Answer::Dismiss => Op::Settle { post },
                _ => {
                    return Err(RpcError::new(
                        ErrorCode::BadRequest,
                        "a Board question takes words, or dismiss it",
                    ));
                }
            };
            apply(core, &request, &Who::User, &project, op)?;
            Ok(short(&body))
        }
        _ => Err(unknown()),
    }
}
