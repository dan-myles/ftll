//! Agents talking to each other (unit M1).
//!
//! - **Attribution.** A message one agent sends a thread starts with a line saying who sent it,
//!   so the receiving agent never takes it for the user: `[FTLL: the agent in thread "<title>"
//!   (<id>) sent this, not the user.]`, or `[FTLL: the agent <name> sent this, not the user.]` for
//!   an agent outside FTLL, then a line saying how to answer and the hop count.
//! - **Hops.** A conversation between agents is bounded: the message that started the caller's
//!   current work carries its hop (in its attribution, or for a launched thread's brief, in
//!   `tool_children.hop`), and every message or launch is one more. Past [`MAX_HOPS`] it is
//!   refused, saying why. Read from the transcript, so a restart loses nothing.
//! - **Rate.** At most [`PAIR_LIMIT`] messages from one agent to one thread (or mailbox) in
//!   [`PAIR_WINDOW`], counted in SQLite under the core's lock.
//! - **Mailboxes.** An agent outside FTLL has one, `agent:<name>`: threads answer it with
//!   `send`, and it reads with the `inbox` tool. A thread may write to a mailbox only of an agent
//!   that messaged it or launched it.

use std::time::{Duration, Instant};

use ftll_mcp::tools::fleet::{INBOX_MAX, INBOX_USAGE, InboxAction, Mail};
use ftll_mcp::tools::parse;
use ftll_mcp::tools::thread::{AGENT_PREFIX, WAIT_DEFAULT, WAIT_MAX};
use ftll_protocol::tool::ToolResult;
use ftll_protocol::{Millis, ThreadId, TurnItemBody, TurnItemId};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

use super::agent::{Act, Agent, AgentTool};
use super::{BoxFuture, Caller, Done};
use crate::core::Core;

/// The most hops a conversation between agents goes before FTLL stops it.
pub const MAX_HOPS: u32 = 8;
/// Messages one agent may send one thread or mailbox per window.
pub const PAIR_LIMIT: u32 = 12;
pub const PAIR_WINDOW: Millis = 10 * 60 * 1000;
/// How long mail and the record of who messaged whom are kept.
pub const KEEP_MAIL: Millis = 7 * 24 * 60 * 60 * 1000;
/// The most messages one mailbox holds; older ones go first.
const MAILBOX_MAX: i64 = 1_000;
/// How a sender's title is cut in an attribution.
const TITLE_MAX: usize = 80;

const OPENING: &str = "[FTLL: ";

/// `title` fit for a quoted attribution: one line, no quotes, cut.
fn clean(title: &str) -> String {
    let one: String = title
        .chars()
        .map(|c| if c == '"' || c.is_control() { ' ' } else { c })
        .collect();
    let one = one.split_whitespace().collect::<Vec<_>>().join(" ");
    if one.chars().count() > TITLE_MAX {
        let mut cut: String = one.chars().take(TITLE_MAX).collect();
        cut.push('…');
        cut
    } else {
        one
    }
}

/// The lines a message from `agent` starts with, at `hop`.
pub fn attribution(agent: &Agent, hop: u32) -> String {
    let (who, address) = match agent {
        Agent::Thread(caller) => (
            format!(
                "the agent in thread \"{}\" ({})",
                clean(&caller.thread.title),
                caller.id()
            ),
            caller.id().0.clone(),
        ),
        Agent::Outside(outside) => (format!("the agent {}", outside.name), outside.address()),
    };
    format!(
        "{OPENING}{who} sent this, not the user.]\n[To answer, use the thread tool: action send, thread {address}. \
         Hop {hop} of {MAX_HOPS}.]\n\n"
    )
}

/// The lines a Board notice starts with (N3/S5): who posted, and the hop, read back by
/// [`hop_in`] when the notice's thread acts on it, so Board mentions count toward a conversation's
/// hops as messages do.
pub fn board_attribution(title: &str, thread: &ThreadId, hop: u32) -> String {
    format!(
        "{OPENING}the agent in thread \"{}\" ({thread}) posted this on the Board, not the user.]\n\
         [To answer, post on the Board with project_board. Hop {hop} of {MAX_HOPS}.]\n\n",
        clean(title)
    )
}

/// The hop an attributed message carries, if `text` is one. A Board notice's attribution sits
/// just inside its `<ftll-board>` block.
pub fn hop_in(text: &str) -> Option<u32> {
    let opened = format!("{}\n", ftll_protocol::hub::board::NOTICE_OPEN);
    let text = text.strip_prefix(opened.as_str()).unwrap_or(text);
    if !text.starts_with(OPENING) {
        return None;
    }
    let header: String = text.lines().take(2).collect::<Vec<_>>().join(" ");
    let at = header.find(" Hop ")?;
    header[at + 5..].split_whitespace().next()?.parse().ok()
}

/// The hop of the work `caller` is doing now: its latest message's, or its launch's for the brief.
pub fn hop_of(core: &Core, caller: &Caller) -> crate::Result<u32> {
    hop_of_thread(core, caller.id())
}

/// [`hop_of`] for thread `thread`: what the Board reads for a post's notices (N3/S5).
pub fn hop_of_thread(core: &Core, thread: &ThreadId) -> crate::Result<u32> {
    let Some(store) = core.thread_log(thread).and_then(|log| core.mirror_store(log)) else {
        return Ok(0);
    };
    let latest: Option<(String, i64)> = store
        .conn()
        .query_row(
            "SELECT id, (SELECT COUNT(*) FROM items u WHERE u.thread = ?1
                          AND json_extract(u.json, '$.body.type') = 'user_message')
             FROM items WHERE thread = ?1 AND json_extract(json, '$.body.type') = 'user_message'
             ORDER BY ordinal DESC LIMIT 1",
            [thread.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let launched: Option<u32> = core
        .conn()
        .query_row(
            "SELECT hop FROM tool_children WHERE thread = ?1",
            [thread.as_str()],
            |row| row.get(0),
        )
        .optional()?;
    let Some((item, count)) = latest else {
        return Ok(launched.unwrap_or(0));
    };
    let text = match store.item(&TurnItemId(item))?.map(|item| item.body) {
        Some(TurnItemBody::UserMessage { text, .. }) => text,
        _ => String::new(),
    };
    Ok(match (launched, count) {
        // The brief a launch started it with: its hop is the launch's, whatever the brief says,
        // so a brief can't wind the count back.
        (Some(hop), 1) => hop,
        // An agent's message carries its hop; the user's own is a fresh start.
        _ => hop_in(&text).unwrap_or_default(),
    })
}

/// The hop a new message or launch from `agent` would carry, or why it may not go.
pub async fn next_hop(act: &Act) -> Result<u32, ToolResult> {
    let current = match &act.agent {
        Agent::Thread(caller) => {
            let caller = caller.clone();
            act.commander
                .read(move |core| hop_of(core, &caller))
                .await
                .map_err(|error| ToolResult::error(format!("FTLL's commander failed: {error}")))?
        }
        Agent::Outside(_) => 0,
    };
    let hop = current + 1;
    if hop > MAX_HOPS {
        return Err(ToolResult::error(format!(
            "FTLL stopped this: the agents in this conversation have passed work back and forth {current} times, \
             and {MAX_HOPS} is the most. Finish with what you have, or ask the user with ask_user."
        )));
    }
    Ok(hop)
}

/// Counts one message from `sender` to `target` against their limit, or says it is over.
pub fn count(core: &Core, sender: &str, target: &str, now: Millis) -> Result<(), ToolResult> {
    let internal = |error: rusqlite::Error| ToolResult::error(format!("FTLL's commander failed: {error}"));
    let sent: u32 = core
        .conn()
        .query_row(
            "SELECT COUNT(*) FROM agent_messages WHERE sender = ?1 AND target = ?2 AND at > ?3",
            params![sender, target, now - PAIR_WINDOW],
            |row| row.get(0),
        )
        .map_err(internal)?;
    if sent >= PAIR_LIMIT {
        return Err(ToolResult::error(format!(
            "FTLL held this back: you've sent {target} {sent} messages in the last {} minutes, the most it allows. \
             Wait for an answer, or finish without one.",
            PAIR_WINDOW / 60_000
        )));
    }
    core.conn()
        .execute(
            "INSERT INTO agent_messages (sender, target, at) VALUES (?1, ?2, ?3)",
            params![sender, target, now],
        )
        .map_err(internal)?;
    core.conn()
        .execute("DELETE FROM agent_messages WHERE at < ?1", [now - KEEP_MAIL])
        .map_err(internal)?;
    Ok(())
}

/// Whether `thread` may write to `address`'s mailbox: that agent messaged it or launched it.
fn may_answer(core: &Core, thread: &ThreadId, address: &str, now: Millis) -> crate::Result<bool> {
    let messaged: Option<i64> = core
        .conn()
        .query_row(
            "SELECT 1 FROM agent_messages WHERE sender = ?1 AND target = ?2 AND at > ?3 LIMIT 1",
            params![address, thread.as_str(), now - KEEP_MAIL],
            |row| row.get(0),
        )
        .optional()?;
    let launched: Option<i64> = core
        .conn()
        .query_row(
            "SELECT 1 FROM tool_children WHERE thread = ?1 AND parent = ?2",
            params![thread.as_str(), address],
            |row| row.get(0),
        )
        .optional()?;
    Ok(messaged.is_some() || launched.is_some())
}

/// `send` to `agent:<name>`: the caller's answer, into that agent's mailbox.
pub async fn mail(act: &Act, to: &ThreadId, text: String) -> Done {
    let Agent::Thread(caller) = &act.agent else {
        return Done::fresh(ToolResult::error(
            "Agents outside FTLL message each other outside FTLL; send to a thread instead.",
        ));
    };
    let hop = match next_hop(act).await {
        Ok(hop) => hop,
        Err(result) => return result.into(),
    };
    let (caller, address, request) = (caller.clone(), to.0.clone(), act.request.clone());
    let delivered = act
        .commander
        .with(move |inner| {
            let core = &inner.core;
            let now = ftll_store::now();
            let internal = |error: rusqlite::Error| ToolResult::error(format!("FTLL's commander failed: {error}"));
            if !may_answer(core, caller.id(), &address, now)
                .map_err(|error| ToolResult::error(format!("FTLL's commander failed: {error}")))?
            {
                return Err(ToolResult::error(format!(
                    "There is no {address} you can answer: an agent outside FTLL gets messages only from the threads \
                     it messaged or launched."
                )));
            }
            count(core, caller.id().as_str(), &address, now)?;
            let agent = address.trim_start_matches(AGENT_PREFIX);
            core.conn()
                .execute(
                    "INSERT OR IGNORE INTO agent_mail (agent, request, sender, title, text, hop, at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                    params![
                        agent,
                        request.as_str(),
                        caller.id().as_str(),
                        caller.thread.title,
                        text,
                        hop,
                        now
                    ],
                )
                .map_err(internal)?;
            core.conn()
                .execute(
                    "DELETE FROM agent_mail WHERE agent = ?1 AND (at < ?2 OR seq <= (
                         SELECT seq FROM agent_mail WHERE agent = ?1 ORDER BY seq DESC LIMIT 1 OFFSET ?3))",
                    params![agent, now - KEEP_MAIL, MAILBOX_MAX],
                )
                .map_err(internal)?;
            let seq: i64 = core
                .conn()
                .query_row(
                    "SELECT seq FROM agent_mail WHERE request = ?1",
                    [request.as_str()],
                    |row| row.get(0),
                )
                .map_err(internal)?;
            Ok(seq)
        })
        .await;
    match delivered {
        Ok(seq) => {
            act.commander.tools().mail.send_modify(|n| *n = n.wrapping_add(1));
            Done::kept(ToolResult::json(&json!({
                "to": to,
                "seq": seq,
                "status": "in its mailbox; it reads it with its inbox tool",
            })))
        }
        Err(result) => result.into(),
    }
}

/// The `inbox` tool: an outside agent's mailbox.
pub struct InboxTool;

impl AgentTool for InboxTool {
    fn name(&self) -> &'static str {
        ftll_mcp::tools::fleet::INBOX
    }

    fn run<'a>(&'a self, act: &'a Act, arguments: Value) -> BoxFuture<'a, Done> {
        Box::pin(async move {
            let Agent::Outside(outside) = &act.agent else {
                return ToolResult::error(
                    "The inbox is for agents outside FTLL. Messages to you arrive in your own thread.",
                )
                .into();
            };
            let action = match parse::<InboxAction>(&arguments, INBOX_USAGE) {
                Ok(action) => action,
                Err(result) => return result.into(),
            };
            let name = outside.name.clone();
            match action {
                InboxAction::Read { after, limit } => {
                    let limit = limit.unwrap_or(INBOX_MAX).clamp(1, INBOX_MAX);
                    match read(act, &name, after, limit).await {
                        Ok(mail) => shown(mail),
                        Err(result) => result.into(),
                    }
                }
                InboxAction::Wait { after, timeout_secs } => {
                    let seconds = timeout_secs.unwrap_or(WAIT_DEFAULT).clamp(1, WAIT_MAX);
                    let deadline = Instant::now() + Duration::from_secs(seconds);
                    let mut changes = act.commander.tools().mail.subscribe();
                    loop {
                        changes.borrow_and_update();
                        match read(act, &name, after, INBOX_MAX).await {
                            Ok(mail) if !mail.is_empty() => return shown(mail),
                            Ok(_) => {}
                            Err(result) => return result.into(),
                        }
                        let changed = tokio::time::timeout_at(deadline.into(), changes.changed()).await;
                        if !matches!(changed, Ok(Ok(()))) {
                            return ToolResult::json(&json!({
                                "messages": [],
                                "note": format!("Nothing came in {seconds} s. Call wait again to keep waiting."),
                            }))
                            .into();
                        }
                    }
                }
            }
        })
    }
}

/// Mail as the agent gets it. Kept for the request id: the mail is marked read now, so a resend
/// after a lost answer must get the same messages, not an empty box.
fn shown(mail: Vec<Mail>) -> Done {
    let next = mail.last().map(|m| m.seq);
    Done::kept(ToolResult::json(&json!({
        "messages": mail,
        "next_after": next,
    })))
}

/// Mail for `agent` after `after` (by default, after what it read), marked read.
async fn read(act: &Act, agent: &str, after: Option<i64>, limit: u32) -> Result<Vec<Mail>, ToolResult> {
    let agent = agent.to_owned();
    act.commander
        .with(move |inner| {
            let conn = inner.core.conn();
            let read: i64 = conn
                .query_row("SELECT seq FROM agent_read WHERE agent = ?1", [&agent], |row| {
                    row.get(0)
                })
                .optional()?
                .unwrap_or(0);
            let after = after.unwrap_or(read);
            let mail: Vec<Mail> = {
                let mut statement = conn.prepare(
                    "SELECT seq, sender, title, text, hop, at FROM agent_mail
                     WHERE agent = ?1 AND seq > ?2 ORDER BY seq LIMIT ?3",
                )?;
                let rows = statement.query_map(params![agent, after, i64::from(limit)], |row| {
                    Ok(Mail {
                        seq: row.get(0)?,
                        from: row.get(1)?,
                        title: row.get(2)?,
                        text: row.get(3)?,
                        hop: row.get(4)?,
                        at: row.get(5)?,
                    })
                })?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            if let Some(last) = mail.last() {
                conn.execute(
                    "INSERT INTO agent_read (agent, seq) VALUES (?1, ?2)
                     ON CONFLICT (agent) DO UPDATE SET seq = MAX(seq, excluded.seq)",
                    params![agent, last.seq],
                )?;
            }
            Ok::<_, crate::Error>(mail)
        })
        .await
        .map_err(|error| ToolResult::error(format!("FTLL's commander failed: {error}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_attribution_carries_its_hop_and_reads_back() {
        let outside = Agent::Outside(super::super::agent::Outside {
            name: "claude".into(),
            device: None,
            scopes: Vec::new(),
        });
        let text = format!("{}say hi", attribution(&outside, 3));
        assert!(
            text.starts_with("[FTLL: the agent claude sent this, not the user.]\n"),
            "{text}"
        );
        assert!(text.contains("thread agent:claude"), "{text}");
        assert_eq!(hop_in(&text), Some(3));
        assert_eq!(hop_in("say hi Hop 3 of 8"), None);
        assert_eq!(clean("a \"quoted\"\ntitle"), "a quoted title");

        // Peer notices (N3/S5): a Board notice as delivered, inside its block, reads back too.
        let notice = format!(
            "{}\n{}x mentioned you on the Board in #general:\n\nhi\n{}",
            ftll_protocol::hub::board::NOTICE_OPEN,
            board_attribution("Build", &ThreadId("thr_1".into()), 5),
            ftll_protocol::hub::board::NOTICE_CLOSE
        );
        assert_eq!(hop_in(&notice), Some(5), "{notice}");
        assert_eq!(hop_in("<ftll-board>\nx mentioned you on the Board"), None);
    }
}
