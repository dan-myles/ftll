//! The satellite's SQLite database: the event log, its projections and command receipts from
//! [`ftll_store`], plus the satellite's own tables, which tie threads to their agent backend.
//!
//! [`Store::append`] is the main writer. It appends events, updates the projections they change,
//! and records any session mapping, backend keys and command receipt in one transaction, so a
//! crash never leaves a projection ahead of or behind the log.
//!
//! - [`schema`]: the satellite's tables, as a [`ftll_store::Subject`].
//! - `messages`: the backend's ids for user messages.

mod composer;
mod messages;
pub mod prs;
pub mod schema;

pub use ftll_store::{Outcome, RawThread, Result, StoreError, now, search};

pub use composer::{Outbound, OutboundPrompt, Queued};

use std::path::Path;

use ftll_backend::SessionId;
use ftll_protocol::{Attachment, Event, EventRecord, QueuedId, Reply, RequestId, ThreadId, TurnItemId};
use rusqlite::{OptionalExtension, params};

/// Everything one transaction writes.
#[derive(Debug, Default)]
pub struct Batch {
    pub events: Vec<Event>,
    /// A clone ends in the transaction that registers its folder. Recovery only removes unfinished jobs.
    pub cloned: Option<ftll_protocol::repo::CloneJob>,
    /// A thread's backend session from now on, logged as `thread.session_bound`.
    pub session: Option<(ThreadId, String, SessionId)>,
    /// The reply to remember for a command's request id.
    pub receipt: Option<(RequestId, Reply)>,
    /// Backend item keys for items in `events`, as `(thread, key, item)`.
    pub keys: Vec<(ThreadId, String, TurnItemId)>,
    // Sidebar & thread management
    /// The backend's ids for user messages in `events`, as `(item, message)`.
    pub messages: Vec<(TurnItemId, String)>,
    // Git actions
    /// Pull request marks and follow-ups, written with the events that make them true.
    pub prs: Vec<prs::Row>,
    // Composer
    /// The attachments of a message joining the queue in this batch.
    pub queued: Option<(QueuedId, Vec<Attachment>)>,
    /// A message admitted in this batch, on its way to the backend.
    pub outbound: Option<Outbound>,
    // S4
    /// How far the backend has told each session, as of the events in this batch.
    pub marks: Vec<(SessionId, String)>,
    /// `session` was just started, empty: nothing in it is told yet (an empty mark).
    pub fresh: bool,
    // Thread transfer (H9)
    /// A thread arriving from another machine: its attachment bytes and the move's record.
    pub transfer: Option<crate::transfer::Landing>,
    /// A local move keeps the item ids and their attachments across the delete and import.
    pub relocate: Option<ThreadId>,
}

/// Where a backend item key landed: the item, its run and place, and whether it is still open.
#[derive(Debug, Clone, PartialEq)]
pub struct Slot {
    pub id: TurnItemId,
    pub run: Option<ftll_protocol::RunId>,
    pub ordinal: u64,
    pub open: bool,
    // Transcript
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
    pub parent: Option<TurnItemId>,
}

/// The log store with the satellite's tables. Reads of the log and its projections go through to
/// [`ftll_store::Store`].
pub struct Store {
    log: ftll_store::Store,
}

impl std::ops::Deref for Store {
    type Target = ftll_store::Store;

    fn deref(&self) -> &ftll_store::Store {
        &self.log
    }
}

/// Where a thread runs and whether a move holds it, as its log says: the `sessions` and
/// `transfer_out` rows follow these events only.
fn bound(tx: &rusqlite::Transaction<'_>, event: &Event) -> Result<()> {
    match event {
        Event::ThreadSessionBound {
            thread,
            backend,
            session,
            fresh,
        } => {
            // S4: a session just started holds nothing told yet; one forked holds history.
            let mark = fresh.then_some("");
            tx.execute(
                "INSERT OR REPLACE INTO sessions (thread, backend, session, mark) VALUES (?1, ?2, ?3, ?4)",
                params![thread.as_str(), backend, session, mark],
            )?;
        }
        Event::ThreadFrozen { thread, transfer, to } => {
            tx.execute(
                "INSERT INTO transfer_out (thread, transfer, to_machine) VALUES (?1, ?2, ?3)",
                params![thread.as_str(), transfer, to.as_str()],
            )?;
        }
        Event::ThreadThawed { thread, transfer } => {
            tx.execute(
                "DELETE FROM transfer_out WHERE thread = ?1 AND transfer = ?2",
                params![thread.as_str(), transfer],
            )?;
        }
        _ => {}
    }
    Ok(())
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        Ok(Self {
            log: ftll_store::Store::open(path, &[&schema::SATELLITE, &crate::transfer::TRANSFER])?,
        })
    }

    pub fn open_in_memory() -> Result<Self> {
        Ok(Self {
            log: ftll_store::Store::open_in_memory(&[&schema::SATELLITE, &crate::transfer::TRANSFER])?,
        })
    }

    pub fn append(&mut self, batch: Batch) -> Result<Vec<EventRecord>> {
        let mut append = self.log.begin()?;
        // Keep the item_blobs delete trigger from discarding the moved items' bytes.
        // Both renames live in the same transaction as the move and its receipt.
        if let Some(old) = &batch.relocate {
            append.tx().execute(
                "UPDATE attachment_blobs SET owner = 'moving:' || owner
                 WHERE owner IN (SELECT 'item:' || id FROM items WHERE thread = ?1)",
                [old.as_str()],
            )?;
        }
        let mut events = batch.events;
        if let Some((thread, backend, session)) = batch.session {
            events.push(Event::ThreadSessionBound {
                thread,
                backend,
                session: session.0,
                fresh: batch.fresh,
            });
        }
        for event in events {
            bound(append.tx(), &event)?;
            if let Event::ThreadDeleted { thread } = &event {
                // The satellite's rows refer to the thread's items, so they go first.
                forget_thread(append.tx(), thread)?;
                composer::forget_thread(append.tx(), thread)?;
            }
            // Composer: before the log's projections, which may delete items its rows refer to.
            composer::apply(append.tx(), &event)?;
            append.event(event)?;
        }
        let tx = append.tx();
        if batch.relocate.is_some() {
            tx.execute(
                "UPDATE attachment_blobs SET owner = substr(owner, 8) WHERE owner LIKE 'moving:item:%'",
                [],
            )?;
        }
        if let Some((id, attachments)) = &batch.queued {
            composer::save_queued_attachments(tx, id, attachments)?;
        }
        if let Some(outbound) = &batch.outbound {
            composer::save_outbound(tx, outbound)?;
        }
        for (session, mark) in batch.marks {
            tx.execute(
                "UPDATE sessions SET mark = ?2 WHERE session = ?1",
                params![session.0, mark],
            )?;
        }
        for (thread, key, item) in batch.keys {
            tx.execute(
                "INSERT OR IGNORE INTO item_keys (thread, key, item) VALUES (?1, ?2, ?3)",
                params![thread.as_str(), key, item.as_str()],
            )?;
        }
        for (item, message) in batch.messages {
            tx.execute(
                "INSERT OR REPLACE INTO message_refs (item, backend) VALUES (?1, ?2)",
                params![item.as_str(), message],
            )?;
        }
        // Git actions
        for row in batch.prs {
            prs::write(tx, row)?;
        }
        // Thread transfer (H9)
        if let Some(landing) = &batch.transfer {
            crate::transfer::land(tx, landing)?;
        }
        if let Some(job) = batch.cloned {
            crate::clone::save_end(append.tx(), &job)?;
        }
        if let Some((request, reply)) = batch.receipt {
            append.receipt(&request, reply)?;
        }
        append.commit()
    }

    /// Remembers `outcome` for `request`, unless a batch already did.
    pub fn save_receipt(&mut self, request: &RequestId, outcome: &Outcome) -> Result<()> {
        self.log.save_receipt(request, outcome)
    }

    /// Where the backend key `key` landed in `thread`, if it has.
    pub fn slot(&self, thread: &ThreadId, key: &str) -> Result<Option<Slot>> {
        let found = self
            .conn()
            .prepare_cached(
                "SELECT items.id, items.run, items.ordinal, items.status,
                        json_extract(items.json, '$.started_at'), json_extract(items.json, '$.ended_at'),
                        json_extract(items.json, '$.parent')
                 FROM item_keys
                 JOIN items ON items.id = item_keys.item
                 WHERE item_keys.thread = ?1 AND item_keys.key = ?2",
            )?
            .query_row(params![thread.as_str(), key], |row| {
                Ok(Slot {
                    id: TurnItemId(row.get(0)?),
                    run: row.get::<_, Option<String>>(1)?.map(ftll_protocol::RunId),
                    ordinal: u64::try_from(row.get::<_, i64>(2)?).unwrap_or_default(),
                    open: row.get::<_, String>(3)? == "running",
                    started_at: row.get(4)?,
                    ended_at: row.get(5)?,
                    parent: row.get::<_, Option<String>>(6)?.map(TurnItemId),
                })
            })
            .optional()?;
        Ok(found)
    }

    pub(crate) fn has_running_items(&self, thread: &ThreadId) -> Result<bool> {
        Ok(self.conn().query_row(
            "SELECT EXISTS (SELECT 1 FROM items WHERE thread = ?1 AND status = 'running')",
            [thread.as_str()],
            |row| row.get(0),
        )?)
    }

    /// Every thread's backend session.
    pub fn sessions(&self) -> Result<Vec<(ThreadId, SessionId)>> {
        let mut statement = self.conn().prepare("SELECT thread, session FROM sessions")?;
        let rows = statement.query_map([], |row| Ok((ThreadId(row.get(0)?), SessionId(row.get(1)?))))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // S4
    /// Every backend session with how far its backend said it had told it, if it ever did.
    pub fn session_marks(&self) -> Result<Vec<(SessionId, Option<String>)>> {
        let mut statement = self.conn().prepare("SELECT session, mark FROM sessions")?;
        let rows = statement.query_map([], |row| Ok((SessionId(row.get(0)?), row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Threads with a backend session whose title is the user's, in id order.
    pub fn user_titled(&self) -> Result<Vec<ThreadId>> {
        let mut statement = self.conn().prepare(
            "SELECT s.thread FROM sessions s JOIN threads t ON t.id = s.thread
             WHERE json_extract(t.json, '$.sidebar.title_source') = 'user' ORDER BY s.thread",
        )?;
        let rows = statement.query_map([], |row| Ok(ThreadId(row.get(0)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn session(&self, thread: &ThreadId) -> Result<Option<SessionId>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT session FROM sessions WHERE thread = ?1",
                [thread.as_str()],
                |row| row.get(0).map(SessionId),
            )
            .optional()?)
    }
}

/// Deletes the satellite's rows for `thread`, before the log's projections drop its items.
fn forget_thread(tx: &rusqlite::Transaction<'_>, thread: &ThreadId) -> Result<()> {
    tx.execute(
        "DELETE FROM message_refs WHERE item IN (SELECT id FROM items WHERE thread = ?1)",
        [thread.as_str()],
    )?;
    for table in ["item_keys", "sessions"] {
        tx.execute(
            &format!("DELETE FROM {table} WHERE thread = ?1"),
            [thread.as_str()],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
