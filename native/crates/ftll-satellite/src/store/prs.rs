//! Pull request rows of the satellite's own: marks (what a watch already told the agent, which
//! pull requests the user unlinked, when a watch began) and the follow-ups owed to agents.
//!
//! Both are written in the same transaction as the `thread.pr_*` event that makes them true, so a
//! crash never leaves a follow-up recorded without its mark, or the other way round.

use ftll_protocol::ThreadId;
use rusqlite::{OptionalExtension, Transaction, params};

use super::{Result, Store};

/// One row to write with a batch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    /// Set `key` for `thread`, keeping the first time it was set.
    Mark { thread: ThreadId, key: String, at: i64 },
    /// Clear every mark of `thread` that starts with `prefix`.
    Unmark { thread: ThreadId, prefix: String },
    /// A follow-up for `thread`'s agent.
    Wake {
        id: String,
        thread: ThreadId,
        text: String,
        at: i64,
    },
    /// The follow-up was delivered, or can't be: it is not tried again.
    Done { id: String },
    /// The follow-up's last try was refused (the agent was busy); the next goes under a new
    /// request id.
    Retry { id: String },
}

/// A follow-up not yet delivered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wake {
    pub id: String,
    pub thread: ThreadId,
    pub text: String,
    pub attempt: u32,
}

pub(super) fn write(tx: &Transaction<'_>, row: Row) -> Result<()> {
    match row {
        Row::Mark { thread, key, at } => {
            tx.execute(
                "INSERT OR IGNORE INTO git_pr_marks (thread, key, at) VALUES (?1, ?2, ?3)",
                params![thread.as_str(), key, at],
            )?;
        }
        Row::Unmark { thread, prefix } => {
            tx.execute(
                "DELETE FROM git_pr_marks WHERE thread = ?1 AND substr(key, 1, length(?2)) = ?2",
                params![thread.as_str(), prefix],
            )?;
        }
        Row::Wake { id, thread, text, at } => {
            tx.execute(
                "INSERT OR IGNORE INTO git_pr_wakes (id, thread, text, at) VALUES (?1, ?2, ?3, ?4)",
                params![id, thread.as_str(), text, at],
            )?;
        }
        Row::Done { id } => {
            tx.execute("UPDATE git_pr_wakes SET done = 1 WHERE id = ?1", [id])?;
        }
        Row::Retry { id } => {
            tx.execute(
                "UPDATE git_pr_wakes SET attempt = attempt + 1 WHERE id = ?1",
                [id],
            )?;
        }
    }
    Ok(())
}

impl Store {
    /// When `key` was first set for `thread`, if it is.
    pub fn pr_mark(&self, thread: &ThreadId, key: &str) -> Result<Option<i64>> {
        Ok(self
            .conn()
            .prepare_cached("SELECT at FROM git_pr_marks WHERE thread = ?1 AND key = ?2")?
            .query_row(params![thread.as_str(), key], |row| row.get(0))
            .optional()?)
    }

    /// Every key of `thread`'s marks that starts with `prefix`.
    pub fn pr_marks(&self, thread: &ThreadId, prefix: &str) -> Result<Vec<String>> {
        let mut statement = self.conn().prepare_cached(
            "SELECT key FROM git_pr_marks WHERE thread = ?1 AND substr(key, 1, length(?2)) = ?2",
        )?;
        let rows = statement.query_map(params![thread.as_str(), prefix], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn pr_wake_current(&self, id: &str, attempt: u32) -> Result<bool> {
        Ok(self.conn().query_row(
            "SELECT EXISTS(SELECT 1 FROM git_pr_wakes WHERE id=?1 AND attempt=?2 AND done=0)",
            params![id, attempt],
            |row| row.get(0),
        )?)
    }

    pub(crate) fn pr_wake_pending(&self, thread: &ThreadId) -> Result<bool> {
        Ok(self.conn().query_row(
            "SELECT EXISTS(SELECT 1 FROM git_pr_wakes WHERE thread=?1 AND done=0)",
            [thread.as_str()],
            |row| row.get(0),
        )?)
    }

    /// Follow-ups not yet delivered, oldest first.
    pub fn pr_wakes(&self) -> Result<Vec<Wake>> {
        let mut statement = self.conn().prepare_cached(
            "SELECT id, thread, text, attempt FROM git_pr_wakes WHERE done = 0 ORDER BY at, id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(Wake {
                id: row.get(0)?,
                thread: ThreadId(row.get(1)?),
                text: row.get(2)?,
                attempt: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Every follow-up ever recorded for `thread`, delivered or not, oldest first: for tests.
    pub fn pr_wakes_of(&self, thread: &ThreadId) -> Result<Vec<(String, bool)>> {
        let mut statement = self
            .conn()
            .prepare_cached("SELECT text, done FROM git_pr_wakes WHERE thread = ?1 ORDER BY at, id")?;
        let rows = statement.query_map([thread.as_str()], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// A recently closed PR can reopen. A merge is final.
    pub fn threads_with_live_prs(&self, since: i64) -> Result<Vec<ftll_protocol::Thread>> {
        let mut statement = self.conn().prepare_cached(
            "SELECT json FROM threads WHERE json_extract(json, '$.pr.state') IN ('open', 'draft')
             OR (json_extract(json, '$.pr.state') = 'closed' AND EXISTS (
                SELECT 1 FROM git_pr_marks m WHERE m.thread = threads.id AND
                m.key = 'closed:' || json_extract(json, '$.pr.number') || ':' AND m.at > ?1))",
        )?;
        let rows = statement.query_map([since], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for json in rows {
            out.push(serde_json::from_str(&json?)?);
        }
        Ok(out)
    }

    /// Threads with no pull request linked, active since `since`: candidates to find one by branch.
    pub fn threads_without_prs(&self, since: i64) -> Result<Vec<ftll_protocol::Thread>> {
        let mut statement = self.conn().prepare_cached(
            "SELECT json FROM threads WHERE json_extract(json, '$.pr') IS NULL AND updated_at >= ?1",
        )?;
        let rows = statement.query_map([since], |row| row.get::<_, String>(0))?;
        let mut out = Vec::new();
        for json in rows {
            out.push(serde_json::from_str(&json?)?);
        }
        Ok(out)
    }
}
