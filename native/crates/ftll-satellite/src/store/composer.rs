//! The composer's tables: each thread's queue and its attachments, context usage, the backend's id
//! for each user message, the outbox, and where each thread's backend session starts.

use ftll_backend::SessionId;
use ftll_protocol::{
    Attachment, AttachmentBytes, DeliveryState, Event, QueuedId, QueuedMessage, RunId, RunStatus, ThreadId,
    TurnItem, TurnItemId, Undelivered, Usage,
};
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};

use super::{Result, Store, StoreError};

fn json<T: serde::de::DeserializeOwned>(text: String) -> Result<T> {
    Ok(serde_json::from_str(&text)?)
}

fn list<T: serde::de::DeserializeOwned>(
    conn: &rusqlite::Connection,
    sql: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<T>> {
    let mut statement = conn.prepare_cached(sql)?;
    let rows = statement.query_map(params, |row| row.get::<_, String>(0))?;
    rows.map(|row| json(row?)).collect()
}

fn one<T: serde::de::DeserializeOwned>(
    conn: &rusqlite::Connection,
    sql: &str,
    params: impl rusqlite::Params,
) -> Result<Option<T>> {
    let text = conn
        .prepare_cached(sql)?
        .query_row(params, |row| row.get::<_, String>(0))
        .optional()?;
    text.map(json).transpose()
}

/// A message on its way to the backend: written in the transaction that admits it, deleted once
/// the backend has it, and sent again after a restart with the same `message` id, which the backend
/// takes only once.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outbound {
    pub login: Option<ftll_protocol::credential::Pin>,
    pub item: TurnItemId,
    pub thread: ThreadId,
    pub session: SessionId,
    pub message: String,
    pub prompt: OutboundPrompt,
}

/// What the backend gets: the text, and attachments already resolved on this machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutboundPrompt {
    pub text: String,
    pub attachments: Vec<Attachment>,
}

fn update_queued(tx: &Transaction<'_>, id: &QueuedId, change: impl FnOnce(&mut QueuedMessage)) -> Result<()> {
    let stored: Option<String> = tx
        .query_row("SELECT json FROM queue WHERE id = ?1", [id.as_str()], |row| {
            row.get(0)
        })
        .optional()?;
    if let Some(stored) = stored {
        let mut message: QueuedMessage = serde_json::from_str(&stored)?;
        change(&mut message);
        tx.execute(
            "UPDATE queue SET json = ?2 WHERE id = ?1",
            params![id.as_str(), serde_json::to_string(&message)?],
        )?;
    }
    Ok(())
}

/// How the composer's events change the satellite's tables. Runs inside [`Store::append`]'s
/// transaction, before the log's projections, which may delete items these rows refer to.
pub(super) fn apply(tx: &Transaction<'_>, event: &Event) -> Result<()> {
    match event {
        Event::ThreadUsage { thread, usage } => {
            tx.execute(
                "INSERT OR REPLACE INTO usage (thread, json) VALUES (?1, ?2)",
                params![thread.as_str(), serde_json::to_string(usage)?],
            )?;
        }
        Event::ItemsRemoved { thread, ordinal } => {
            let ordinal = i64::try_from(*ordinal).unwrap_or(i64::MAX);
            unlink_rewound(tx, thread, ordinal)?;
            // A rewound message goes nowhere, delivered or not.
            tx.execute(
                "DELETE FROM outbox WHERE item IN (SELECT id FROM items WHERE thread = ?1 AND ordinal >= ?2)",
                params![thread.as_str(), ordinal],
            )?;
            tx.execute(
                "DELETE FROM item_keys WHERE item IN (SELECT id FROM items WHERE thread = ?1 AND ordinal >= ?2)",
                params![thread.as_str(), ordinal],
            )?;
        }
        Event::QueueAdded { thread, message } => {
            tx.execute(
                "INSERT INTO queue (id, thread, position, json)
                 VALUES (?1, ?2, (SELECT COALESCE(MAX(position) + 1, 0) FROM queue WHERE thread = ?2), ?3)",
                params![
                    message.id.as_str(),
                    thread.as_str(),
                    serde_json::to_string(message)?
                ],
            )?;
        }
        Event::QueueUpdated { id, text, .. } => update_queued(tx, id, |m| {
            m.text.clone_from(text);
            m.error = None;
        })?,
        Event::QueueReturned { thread, message } => return_to_queue(tx, thread, message)?,
        Event::ItemWithdrawn { item, .. } => {
            // Its outbox row, backend id and bytes go with its item.
            tx.execute("DELETE FROM item_keys WHERE item = ?1", [item.as_str()])?;
        }
        Event::QueueWaiting { id, .. } => {
            tx.execute("INSERT INTO thread_slots (id) VALUES (?1)", [id.as_str()])?;
            update_queued(tx, id, |m| {
                m.waiting_for_slot = true;
                m.error = None;
            })?;
        }
        Event::QueueFailed { id, message, .. } => {
            tx.execute("DELETE FROM thread_slots WHERE id = ?1", [id.as_str()])?;
            update_queued(tx, id, |m| {
                m.waiting_for_slot = false;
                m.error = Some(message.clone());
            })?;
        }
        Event::ThreadSessionStarted { thread, ordinal } => {
            tx.execute(
                "INSERT OR REPLACE INTO session_starts (thread, ordinal) VALUES (?1, ?2)",
                params![thread.as_str(), i64::try_from(*ordinal).unwrap_or(i64::MAX)],
            )?;
            // The old session's message ids mean nothing to the new one, and what may not have
            // reached it won't be sent to the new one: it stays in the transcript as discarded.
            tx.execute(
                "DELETE FROM message_refs WHERE item IN (SELECT id FROM items WHERE thread = ?1)",
                [thread.as_str()],
            )?;
            tx.execute(
                // A message back in the queue goes to the new session when it's sent.
                "UPDATE outbox SET discarded = 1 WHERE thread = ?1 AND queued IS NULL",
                [thread.as_str()],
            )?;
        }
        Event::DeliveryFailed {
            item, error, refused, ..
        } => {
            tx.execute(
                "UPDATE outbox SET failed = ?2, refused = ?3, sent = 0 WHERE item = ?1",
                params![item.as_str(), error, refused],
            )?;
        }
        Event::DeliveryRetrying { item, .. } => {
            tx.execute(
                "UPDATE outbox SET failed = NULL, refused = 0, stopped = 0 WHERE item = ?1 AND discarded = 0",
                [item.as_str()],
            )?;
        }
        Event::DeliveryDiscarded { item, .. } => {
            tx.execute(
                "UPDATE outbox SET discarded = 1, queued = NULL WHERE item = ?1",
                [item.as_str()],
            )?;
            tx.execute("DELETE FROM message_refs WHERE item = ?1", [item.as_str()])?;
        }
        Event::DeliveryCleared { item, .. } => {
            tx.execute("DELETE FROM outbox WHERE item = ?1", [item.as_str()])?;
        }
        Event::QueueRemoved { id, .. } => {
            tx.execute("DELETE FROM queue WHERE id = ?1", [id.as_str()])?;
        }
        Event::QueueMoved { thread, id, to } => {
            let mut order: Vec<String> = {
                let mut statement =
                    tx.prepare_cached("SELECT id FROM queue WHERE thread = ?1 ORDER BY position")?;
                let rows = statement.query_map([thread.as_str()], |row| row.get(0))?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            if let Some(from) = order.iter().position(|queued| queued == id.as_str()) {
                let moved = order.remove(from);
                order.insert((*to as usize).min(order.len()), moved);
                for (position, queued) in order.iter().enumerate() {
                    tx.execute(
                        "UPDATE queue SET position = ?2 WHERE id = ?1",
                        params![queued, i64::try_from(position).unwrap_or(i64::MAX)],
                    )?;
                }
            }
        }
        _ => {}
    }
    Ok(())
}

/// A sent message the backend didn't take waits again at the head of the queue; its item, outbox
/// row and bytes stay where they are, linked to the entry. See [`Event::QueueReturned`].
fn return_to_queue(tx: &Transaction<'_>, thread: &ThreadId, message: &QueuedMessage) -> Result<()> {
    tx.execute(
        "UPDATE queue SET position = position + 1 WHERE thread = ?1",
        [thread.as_str()],
    )?;
    tx.execute(
        "INSERT INTO queue (id, thread, position, json) VALUES (?1, ?2, 0, ?3)",
        params![
            message.id.as_str(),
            thread.as_str(),
            serde_json::to_string(message)?
        ],
    )?;
    if let Some(item) = &message.item {
        tx.execute(
            "UPDATE outbox SET queued = ?2, failed = NULL, refused = 0 WHERE item = ?1",
            params![item.as_str(), message.id.as_str()],
        )?;
    }
    Ok(())
}

/// Queue entries linked to messages a rewind is about to remove become ordinary queued messages:
/// their bytes move to the entry and their folders come back as paths, so they still go whole.
/// The rewind took the message out of the backend's session too, so it goes as a new one.
fn unlink_rewound(tx: &Transaction<'_>, thread: &ThreadId, ordinal: i64) -> Result<()> {
    let entries: Vec<String> = {
        let mut statement = tx.prepare_cached("SELECT json FROM queue WHERE thread = ?1")?;
        let rows = statement.query_map([thread.as_str()], |row| row.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for entry in entries {
        let mut message: QueuedMessage = serde_json::from_str(&entry)?;
        let Some(item) = message.item.clone() else {
            continue;
        };
        let rewound: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM items WHERE id = ?1 AND ordinal >= ?2)",
            params![item.as_str(), ordinal],
            |row| row.get(0),
        )?;
        if !rewound {
            continue;
        }
        let prompt: Option<String> = tx
            .query_row(
                "SELECT json FROM outbox WHERE item = ?1",
                [item.as_str()],
                |row| row.get(0),
            )
            .optional()?;
        let mut stored = match prompt {
            Some(prompt) => serde_json::from_str::<StoredPrompt>(&prompt)?.attachments,
            None => Vec::new(),
        };
        stored.extend(
            message
                .attachments
                .iter()
                .filter(|meta| meta.kind == ftll_protocol::AttachmentKind::Path)
                .map(|meta| Stored::Path {
                    path: meta.name.trim_end_matches('/').to_owned(),
                }),
        );
        tx.execute(
            "UPDATE attachment_blobs SET owner = ?2 WHERE owner = ?1",
            params![item_owner(item.as_str()), format!("queue:{}", message.id)],
        )?;
        tx.execute(
            "INSERT OR REPLACE INTO queue_attachments (id, json) VALUES (?1, ?2)",
            params![message.id.as_str(), serde_json::to_string(&stored)?],
        )?;
        message.item = None;
        message.maybe_received = false;
        tx.execute(
            "UPDATE queue SET json = ?2 WHERE id = ?1",
            params![message.id.as_str(), serde_json::to_string(&message)?],
        )?;
    }
    Ok(())
}

/// A queued message, ready to admit.
#[derive(Debug, Clone, PartialEq)]
pub struct Queued {
    pub thread: ThreadId,
    pub message: QueuedMessage,
    /// Its own attachments, for a message never sent.
    pub attachments: Vec<Attachment>,
    /// For one that came back unsent: its transcript item and outbox row.
    pub linked: Option<(TurnItem, Outbound)>,
}

/// An attachment as stored: its bytes are in `attachment_blobs` at `position`.
#[derive(Serialize, Deserialize)]
#[serde(tag = "source", rename_all = "snake_case")]
enum Stored {
    Inline {
        name: String,
        mime: String,
        position: i64,
    },
    Path {
        path: String,
    },
    // `$` skills (U6)
    Skill {
        id: String,
        name: String,
    },
}

#[derive(Serialize, Deserialize)]
struct StoredPrompt {
    text: String,
    attachments: Vec<Stored>,
}

/// Writes each inline attachment's bytes as a blob of `owner`, straight into its place in the
/// database, and returns what to keep in the row's JSON.
fn save_blobs(tx: &Transaction<'_>, owner: &str, attachments: &[Attachment]) -> Result<Vec<Stored>> {
    use std::io::Write;
    let mut stored = Vec::with_capacity(attachments.len());
    for (position, attachment) in attachments.iter().enumerate() {
        match attachment {
            Attachment::Inline { name, mime, data } => {
                let position = i64::try_from(position).unwrap_or(i64::MAX);
                // A message back from the queue already has its bytes here.
                let kept: Option<i64> = tx
                    .query_row(
                        "SELECT 1 FROM attachment_blobs WHERE owner = ?1 AND position = ?2",
                        params![owner, position],
                        |row| row.get(0),
                    )
                    .optional()?;
                if kept.is_some() {
                    stored.push(Stored::Inline {
                        name: name.clone(),
                        mime: mime.clone(),
                        position,
                    });
                    continue;
                }
                tx.execute(
                    "INSERT INTO attachment_blobs (owner, position, name, mime, data)
                     VALUES (?1, ?2, ?3, ?4, zeroblob(?5))",
                    params![
                        owner,
                        position,
                        name,
                        mime,
                        i64::try_from(data.len()).unwrap_or(i64::MAX)
                    ],
                )?;
                let row = tx.last_insert_rowid();
                let mut blob = tx.blob_open(rusqlite::MAIN_DB, "attachment_blobs", "data", row, false)?;
                blob.write_all(data)
                    .map_err(|e| StoreError::Invalid(format!("writing an attachment: {e}")))?;
                stored.push(Stored::Inline {
                    name: name.clone(),
                    mime: mime.clone(),
                    position,
                });
            }
            Attachment::Path { path } => stored.push(Stored::Path { path: path.clone() }),
            Attachment::Skill { id, name } => stored.push(Stored::Skill {
                id: id.clone(),
                name: name.clone(),
            }),
        }
    }
    Ok(stored)
}

/// The attachments [`save_blobs`] kept for `owner`, bytes read back.
fn load_blobs(conn: &rusqlite::Connection, owner: &str, stored: Vec<Stored>) -> Result<Vec<Attachment>> {
    stored
        .into_iter()
        .map(|stored| match stored {
            Stored::Inline { name, mime, position } => {
                let data: Vec<u8> = conn
                    .prepare_cached("SELECT data FROM attachment_blobs WHERE owner = ?1 AND position = ?2")?
                    .query_row(params![owner, position], |row| row.get(0))?;
                Ok(Attachment::Inline {
                    name,
                    mime,
                    data: data.into(),
                })
            }
            Stored::Path { path } => Ok(Attachment::Path { path }),
            Stored::Skill { id, name } => Ok(Attachment::Skill { id, name }),
        })
        .collect()
}

/// Who a sent message's attachment bytes belong to: its item, so they outlive delivery for
/// previews and go when the item does.
fn item_owner(item: &str) -> String {
    format!("item:{item}")
}

/// Drops what the composer keeps for a thread being deleted: its queue (and the bytes queued
/// messages hold), its outbox, its context usage and where its session starts. Its items' bytes
/// go with its items.
pub(super) fn forget_thread(tx: &Transaction<'_>, thread: &ThreadId) -> Result<()> {
    for table in ["queue", "outbox", "usage", "session_starts"] {
        tx.execute(
            &format!("DELETE FROM {table} WHERE thread = ?1"),
            [thread.as_str()],
        )?;
    }
    Ok(())
}

pub(super) fn save_outbound(tx: &Transaction<'_>, outbound: &Outbound) -> Result<()> {
    let owner = item_owner(outbound.item.as_str());
    let stored = StoredPrompt {
        text: outbound.prompt.text.clone(),
        attachments: save_blobs(tx, &owner, &outbound.prompt.attachments)?,
    };
    // A message back from the queue replaces its own row.
    tx.execute(
        "INSERT OR REPLACE INTO outbox (item, thread, session, message, json, login)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            outbound.item.as_str(),
            outbound.thread.as_str(),
            outbound.session.0,
            outbound.message,
            serde_json::to_string(&stored)?,
            outbound.login.as_ref().map(serde_json::to_string).transpose()?
        ],
    )?;
    tx.execute(
        "INSERT OR REPLACE INTO message_refs (item, backend) VALUES (?1, ?2)",
        params![outbound.item.as_str(), outbound.message],
    )?;
    Ok(())
}

pub(super) fn save_queued_attachments(
    tx: &Transaction<'_>,
    id: &QueuedId,
    attachments: &[Attachment],
) -> Result<()> {
    let stored = save_blobs(tx, &format!("queue:{id}"), attachments)?;
    tx.execute(
        "INSERT INTO queue_attachments (id, json) VALUES (?1, ?2)",
        params![id.as_str(), serde_json::to_string(&stored)?],
    )?;
    Ok(())
}

impl Store {
    /// The thread's queued messages, first to send first.
    pub fn queue(&self, thread: &ThreadId) -> Result<Vec<QueuedMessage>> {
        list(
            self.conn(),
            "SELECT json FROM queue WHERE thread = ?1 ORDER BY position",
            [thread.as_str()],
        )
    }

    /// A queued message with its attachments, or for one back from the backend unsent, its item
    /// and outbox row.
    pub fn queued(&self, id: &QueuedId) -> Result<Option<Queued>> {
        let row = self
            .conn()
            .prepare_cached(
                "SELECT queue.thread, queue.json, queue_attachments.json FROM queue
                 LEFT JOIN queue_attachments ON queue_attachments.id = queue.id WHERE queue.id = ?1",
            )?
            .query_row([id.as_str()], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            })
            .optional()?;
        let Some((thread, message, attachments)) = row else {
            return Ok(None);
        };
        let message: QueuedMessage = json(message)?;
        let attachments = match attachments {
            Some(text) => load_blobs(self.conn(), &format!("queue:{id}"), json(text)?)?,
            None => Vec::new(),
        };
        let linked = match &message.item {
            Some(item) => {
                let outbound = self.outbound_rows(
                    "SELECT item, thread, session, message, json, login FROM outbox WHERE item = ?1",
                    item.as_str(),
                )?;
                self.item(item)?.zip(outbound.into_iter().next())
            }
            None => None,
        };
        Ok(Some(Queued {
            thread: ThreadId(thread),
            message,
            attachments,
            linked,
        }))
    }

    /// Threads with queued messages, by their oldest.
    pub fn queued_threads(&self) -> Result<Vec<ThreadId>> {
        let mut statement = self
            .conn()
            .prepare_cached("SELECT thread FROM queue GROUP BY thread ORDER BY MIN(rowid)")?;
        let rows = statement.query_map([], |row| row.get(0).map(ThreadId))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn run_login(&self, run: &RunId) -> Result<Option<ftll_protocol::credential::Pin>> {
        let login: Option<String> = self
            .conn()
            .query_row(
                "SELECT json_extract(json, '$.login') FROM runs WHERE id = ?1",
                [run.as_str()],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        login.map(json).transpose()
    }

    pub(crate) fn outbound_login(&self, item: &TurnItemId) -> Result<Option<ftll_protocol::credential::Pin>> {
        let login: Option<String> = self
            .conn()
            .query_row(
                "SELECT login FROM outbox WHERE item = ?1",
                [item.as_str()],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        login.map(json).transpose()
    }

    /// Threads with messages admitted that the backend may not have, not counting failed ones, by
    /// their oldest.
    pub fn outbox_threads(&self) -> Result<Vec<ThreadId>> {
        let mut statement = self.conn().prepare_cached(
            "SELECT thread FROM outbox WHERE failed IS NULL AND discarded = 0 AND queued IS NULL
             GROUP BY thread ORDER BY MIN(rowid)",
        )?;
        let rows = statement.query_map([], |row| row.get(0).map(ThreadId))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub(crate) fn published(&self, run: &RunId) -> Result<bool> {
        Ok(self.conn().query_row(
            "SELECT EXISTS (SELECT 1 FROM runs WHERE id = ?1)",
            [run.as_str()],
            |row| row.get(0),
        )?)
    }

    /// An interrupted run that showed backend output before this message was
    /// replayed. A user message alone only proves admission to the outbox.
    /// The prompt can have moved on an earlier replay. Its JSON records the
    /// current run, while items.run still names the first one.
    pub(crate) fn shown_run(&self, thread: &ThreadId, message: &str) -> Result<Option<RunId>> {
        Ok(self
            .conn()
            .prepare_cached(
                "SELECT r.id FROM outbox o JOIN items i ON i.id = o.item
                 JOIN runs r ON r.id = json_extract(i.json, '$.run')
             WHERE o.thread = ?1 AND o.message = ?2 AND r.status = 'interrupted'
               AND EXISTS (SELECT 1 FROM items shown JOIN item_keys k ON k.item = shown.id
                           WHERE k.thread = o.thread AND json_extract(shown.json, '$.run') = r.id
                             AND json_extract(shown.json, '$.parent') IS NULL
                             AND json_extract(shown.json, '$.body.type') != 'user_message')",
            )?
            .query_row(params![thread.as_str(), message], |row| row.get(0).map(RunId))
            .optional()?)
    }

    /// The interrupted owner of an item seen again while reading a dead period.
    pub(crate) fn interrupted_owner(&self, thread: &ThreadId, key: &str) -> Result<Option<RunId>> {
        Ok(self
            .conn()
            .prepare_cached(
                "SELECT r.id FROM item_keys k JOIN items i ON i.id = k.item
                 JOIN runs r ON r.id = json_extract(i.json, '$.run')
             WHERE k.thread = ?1 AND k.key = ?2 AND r.status = 'interrupted'",
            )?
            .query_row(params![thread.as_str(), key], |row| row.get(0).map(RunId))
            .optional()?)
    }

    /// The thread's messages waiting to reach the backend, in the order they were admitted.
    pub fn outbox(&self, thread: &ThreadId) -> Result<Vec<Outbound>> {
        self.outbound_rows(
            "SELECT item, thread, session, message, json, login FROM outbox
             WHERE thread = ?1 AND failed IS NULL AND discarded = 0 AND queued IS NULL AND stopped = 0
             ORDER BY rowid",
            thread.as_str(),
        )
    }

    /// One outbox row not given up on, failed or not.
    pub fn outbound(&self, item: &TurnItemId) -> Result<Option<(Outbound, Option<String>)>> {
        let failed: Option<Option<String>> = self
            .conn()
            .query_row(
                "SELECT failed FROM outbox WHERE item = ?1 AND discarded = 0 AND queued IS NULL",
                [item.as_str()],
                |row| row.get(0),
            )
            .optional()?;
        let Some(failed) = failed else {
            return Ok(None);
        };
        let row = self.outbound_rows(
            "SELECT item, thread, session, message, json, login FROM outbox WHERE item = ?1",
            item.as_str(),
        )?;
        Ok(row.into_iter().next().map(|row| (row, failed)))
    }

    /// Whether the backend refused the message for `item`, so it never had it.
    pub fn was_refused(&self, item: &TurnItemId) -> Result<bool> {
        let refused: Option<bool> = self
            .conn()
            .query_row(
                "SELECT refused FROM outbox WHERE item = ?1",
                [item.as_str()],
                |row| row.get(0),
            )
            .optional()?;
        Ok(refused.unwrap_or(false))
    }

    /// The thread's messages whose delivery failed or was given up on, oldest first.
    pub fn undelivered(&self, thread: &ThreadId) -> Result<Vec<Undelivered>> {
        let mut statement = self.conn().prepare_cached(
            "SELECT item, failed, refused, discarded FROM outbox
             WHERE thread = ?1 AND (failed IS NOT NULL OR discarded = 1) ORDER BY rowid",
        )?;
        let rows = statement.query_map([thread.as_str()], |row| {
            let refused: bool = row.get(2)?;
            let state = match (row.get::<_, bool>(3)?, refused) {
                (true, refused) => DeliveryState::Discarded {
                    maybe_received: !refused,
                },
                (false, true) => DeliveryState::Refused,
                (false, false) => DeliveryState::Unconfirmed,
            };
            Ok(Undelivered {
                item: TurnItemId(row.get(0)?),
                error: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                state,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Gives the message `to` its own copy of the attachment bytes `from` keeps, so its previews
    /// work and each copy goes with its own message. For forks: an item copied to a new id
    /// doesn't bring its blobs along otherwise, since they belong to the item by id.
    pub fn copy_item_blobs(&self, from: &TurnItemId, to: &TurnItemId) -> Result<usize> {
        let copied = self.conn().execute(
            "INSERT INTO attachment_blobs (owner, position, name, mime, data)
             SELECT ?2, position, name, mime, data FROM attachment_blobs WHERE owner = ?1",
            params![item_owner(from.as_str()), item_owner(to.as_str())],
        )?;
        Ok(copied)
    }

    /// The bytes of a sent message's attachment at `position`, if it has them.
    pub fn attachment(&self, item: &TurnItemId, position: u32) -> Result<Option<AttachmentBytes>> {
        let row = self
            .conn()
            .prepare_cached(
                "SELECT name, mime, data FROM attachment_blobs WHERE owner = ?1 AND position = ?2",
            )?
            .query_row(params![item_owner(item.as_str()), position], |row| {
                Ok(AttachmentBytes {
                    name: row.get(0)?,
                    mime: row.get(1)?,
                    data: row.get::<_, Vec<u8>>(2)?.into(),
                })
            })
            .optional()?;
        Ok(row)
    }

    fn outbound_rows(&self, sql: &str, key: &str) -> Result<Vec<Outbound>> {
        let mut statement = self.conn().prepare_cached(sql)?;
        let rows = statement.query_map([key], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, Option<String>>(5)?,
            ))
        })?;
        let rows: Vec<_> = rows.collect::<rusqlite::Result<_>>()?;
        rows.into_iter()
            .map(|(item, thread, session, message, prompt, login)| {
                let stored: StoredPrompt = json(prompt)?;
                let attachments = load_blobs(self.conn(), &item_owner(&item), stored.attachments)?;
                Ok(Outbound {
                    login: login.map(json).transpose()?,
                    item: TurnItemId(item),
                    thread: ThreadId(thread),
                    session: SessionId(session),
                    message,
                    prompt: OutboundPrompt {
                        text: stored.text,
                        attachments,
                    },
                })
            })
            .collect()
    }

    /// The backend has the message for `item`.
    pub fn delivered(&self, item: &TurnItemId) -> Result<()> {
        self.conn()
            .execute("DELETE FROM outbox WHERE item = ?1", [item.as_str()])?;
        Ok(())
    }

    /// Keeps the row of a message the backend admitted until the run it went in ends: the backend
    /// may yet not take it ([`ftll_backend::BackendEventKind::NotTaken`]), and if the satellite stops
    /// first, it is sent again, with its id, to find where it went.
    pub fn sent(&self, item: &TurnItemId) -> Result<()> {
        self.conn()
            .execute("UPDATE outbox SET sent = 1 WHERE item = ?1", [item.as_str()])?;
        Ok(())
    }

    /// The thread's message the backend knows as `message`, waiting on the run it went in (or on
    /// the answer to sending it).
    pub fn sent_item(&self, thread: &ThreadId, message: &str) -> Result<Option<TurnItemId>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT item FROM outbox
                 WHERE thread = ?1 AND message = ?2 AND failed IS NULL AND discarded = 0 AND queued IS NULL",
                params![thread.as_str(), message],
                |row| row.get(0).map(TurnItemId),
            )
            .optional()?)
    }

    /// The user stopped `run`: a restart before its end shows its messages still waiting on it as
    /// undelivered rather than sending them again.
    ///
    /// S4: `active`, the thread's run going: so are its messages still on their way whose own run
    /// has ended (sent again after a restart, joining it, and moved into it only once they go in).
    pub fn stopped(&self, run: &RunId, active: Option<&ThreadId>) -> Result<()> {
        self.conn().execute(
            "UPDATE outbox SET stopped = 1 WHERE item IN (SELECT id FROM items WHERE run = ?1)",
            [run.as_str()],
        )?;
        if let Some(thread) = active {
            self.conn().execute(
                "UPDATE outbox SET stopped = 1
                 WHERE thread = ?1 AND failed IS NULL AND discarded = 0 AND queued IS NULL
                   AND item IN (SELECT i.id FROM items i JOIN runs r ON r.id = i.run
                                WHERE i.thread = ?1 AND r.status != 'running')",
                [thread.as_str()],
            )?;
        }
        Ok(())
    }

    /// The thread's messages from before a restart whose run the user stopped, oldest first.
    pub fn stopped_outbox(&self, thread: &ThreadId) -> Result<Vec<Outbound>> {
        self.outbound_rows(
            "SELECT item, thread, session, message, json, login FROM outbox
             WHERE thread = ?1 AND failed IS NULL AND discarded = 0 AND queued IS NULL AND stopped = 1
             ORDER BY rowid",
            thread.as_str(),
        )
    }

    /// Messages that may have reached the backend but aren't on their way: undelivered or given
    /// up on, and not refused, or back in the queue. A restart forgot whether the backend still
    /// holds them, and whether taking them back was asked.
    pub fn doubtful_outbox(&self) -> Result<Vec<(SessionId, String)>> {
        let mut statement = self.conn().prepare_cached(
            "SELECT session, message FROM outbox
             WHERE ((failed IS NOT NULL OR discarded = 1) AND refused = 0) OR queued IS NOT NULL
             ORDER BY rowid",
        )?;
        let rows = statement.query_map([], |row| Ok((SessionId(row.get(0)?), row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// A suppressed replay has no published run to clear by. A steer
    /// rejected or returned to the queue must keep its delivery state.
    pub(crate) fn clear_sent_item(&self, item: &TurnItemId) -> Result<()> {
        self.conn().execute(
            "DELETE FROM outbox WHERE item = ?1 AND sent = 1 AND queued IS NULL AND failed IS NULL AND discarded = 0",
            [item.as_str()],
        )?;
        Ok(())
    }

    /// Run `run` ended: the messages sent in it reached the backend's agent.
    pub fn clear_sent(&self, run: &RunId) -> Result<()> {
        self.conn().execute(
            "DELETE FROM outbox WHERE sent = 1 AND EXISTS (
                 SELECT 1 FROM items WHERE id = outbox.item AND json_extract(json, '$.run') = ?1)",
            [run.as_str()],
        )?;
        Ok(())
    }

    /// How the thread's latest run ended, or that it's still going, not counting runs that stood in
    /// for the backend's own work.
    pub fn last_run_status(&self, thread: &ThreadId) -> Result<Option<RunStatus>> {
        let status: Option<String> = self
            .conn()
            .query_row(
                // A run that stood in for the backend's own work isn't work of its own.
                "SELECT status FROM runs WHERE thread = ?1 AND instr(json, ?2) = 0
                 ORDER BY rowid DESC LIMIT 1",
                params![thread.as_str(), crate::queue::STOOD_IN],
                |row| row.get(0),
            )
            .optional()?;
        Ok(status.and_then(|s| serde_json::from_value(serde_json::Value::String(s)).ok()))
    }

    /// Check for pending input without decoding attachments or the whole queue.
    pub(crate) fn has_pending_input(&self, thread: &ThreadId) -> Result<bool> {
        Ok(self.conn().query_row(
            "SELECT EXISTS(SELECT 1 FROM queue WHERE thread = ?1)
                OR EXISTS(SELECT 1 FROM outbox WHERE thread = ?1 AND discarded = 0)",
            [thread.as_str()],
            |row| row.get(0),
        )?)
    }

    /// Only the most recent completed turn can request a suggestion or idle summary.
    pub fn latest_completed(&self, thread: &ThreadId, run: &RunId) -> Result<bool> {
        Ok(self.conn().query_row(
            "SELECT id = ?2 AND status = 'completed' FROM runs WHERE thread = ?1 ORDER BY rowid DESC LIMIT 1",
            params![thread.as_str(), run.as_str()],
            |row| row.get(0),
        ).optional()?.unwrap_or(false))
    }

    pub fn session_from(&self, thread: &ThreadId) -> Result<Option<u64>> {
        let ordinal: Option<i64> = self
            .conn()
            .query_row(
                "SELECT ordinal FROM session_starts WHERE thread = ?1",
                [thread.as_str()],
                |row| row.get(0),
            )
            .optional()?;
        Ok(ordinal.and_then(|o| u64::try_from(o).ok()))
    }

    pub fn usage(&self, thread: &ThreadId) -> Result<Option<Usage>> {
        one(
            self.conn(),
            "SELECT json FROM usage WHERE thread = ?1",
            [thread.as_str()],
        )
    }

    /// Remembers the backend's id for the user message `item`.
    pub fn set_message_ref(&self, item: &TurnItemId, backend: &str) -> Result<()> {
        self.conn().execute(
            "INSERT OR REPLACE INTO message_refs (item, backend) VALUES (?1, ?2)",
            params![item.as_str(), backend],
        )?;
        Ok(())
    }

    pub fn message_ref(&self, item: &TurnItemId) -> Result<Option<String>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT backend FROM message_refs WHERE item = ?1",
                [item.as_str()],
                |row| row.get(0),
            )
            .optional()?)
    }
}

#[cfg(test)]
mod tests {
    use ftll_protocol::{Project, Thread, ThreadStatus};

    use super::*;
    use crate::store::Batch;

    fn store_with_thread() -> (Store, ThreadId) {
        let mut store = Store::open_in_memory().unwrap();
        let thread = Thread {
            group: None,
            id: "t1".into(),
            project: "p1".into(),
            title: "T".into(),
            backend: "scripted".into(),
            model: None,
            variant: None,
            status: ThreadStatus::Idle,
            created_at: 0,
            updated_at: 0,
            sidebar: Default::default(),
            workspace: Default::default(),
            machine: Default::default(),
            grants: Default::default(),
            project_config: Default::default(),
            runtime_mode: Default::default(),
            pr: Default::default(),
            issue: None,
            resume_at: None,
            login: Default::default(),
            activity: None,
            forked_from: None,
        };
        let project = Project {
            id: "p1".into(),
            name: "p".into(),
            path: "/p".into(),
            created_at: 0,
            sidebar: Default::default(),
            checkouts: Default::default(),
            trust: Default::default(),
            git: None,
            remote: None,
            repo: None,
        };
        store
            .append(Batch {
                events: vec![Event::ProjectAdded { project }, Event::ThreadCreated { thread }],
                ..Batch::default()
            })
            .unwrap();
        (store, "t1".into())
    }

    fn queued(id: &str) -> QueuedMessage {
        QueuedMessage {
            login: None,
            waiting_for_slot: false,
            command: None,
            error: None,
            returned: false,
            maybe_received: false,
            item: None,
            id: id.into(),
            text: id.to_uppercase(),
            attachments: Vec::new(),
        }
    }

    #[test]
    fn the_queue_keeps_order_moves_and_attachments() {
        let (mut store, thread) = store_with_thread();
        let file = Attachment::Inline {
            name: "a.txt".into(),
            mime: "text/plain".into(),
            data: b"bytes".to_vec().into(),
        };
        for id in ["a", "b", "c"] {
            store
                .append(Batch {
                    events: vec![Event::QueueAdded {
                        thread: thread.clone(),
                        message: queued(id),
                    }],
                    queued: Some((id.into(), vec![file.clone()])),
                    ..Batch::default()
                })
                .unwrap();
        }
        let ids = |store: &Store| -> Vec<String> {
            store
                .queue(&thread)
                .unwrap()
                .into_iter()
                .map(|m| m.id.0)
                .collect()
        };
        assert_eq!(ids(&store), ["a", "b", "c"]);

        let events = vec![
            Event::QueueMoved {
                thread: thread.clone(),
                id: "c".into(),
                to: 0,
            },
            Event::QueueUpdated {
                thread: thread.clone(),
                id: "a".into(),
                text: "edited".into(),
            },
            Event::QueueRemoved {
                thread: thread.clone(),
                id: "b".into(),
            },
        ];
        store
            .append(Batch {
                events,
                ..Batch::default()
            })
            .unwrap();
        assert_eq!(ids(&store), ["c", "a"]);
        let queued = store.queued(&"a".into()).unwrap().unwrap();
        assert_eq!(
            (queued.thread, queued.message.text.as_str()),
            (thread.clone(), "edited")
        );
        assert_eq!(queued.attachments, [file]);
        assert!(
            store.queued(&"b".into()).unwrap().is_none(),
            "removed with its attachments"
        );
        let snapshot = store.thread_snapshot(&thread).unwrap().unwrap();
        assert_eq!(snapshot.queue.len(), 2);
    }

    #[test]
    fn attachment_bytes_live_as_blobs_and_go_with_their_message() {
        let (mut store, thread) = store_with_thread();
        let file = Attachment::Inline {
            name: "a.bin".into(),
            mime: "application/octet-stream".into(),
            data: vec![7u8; 300_000].into(),
        };
        let outbound = Outbound {
            login: None,
            item: "i1".into(),
            thread: thread.clone(),
            session: SessionId("s".into()),
            message: "msg_1".into(),
            prompt: OutboundPrompt {
                text: "x".into(),
                attachments: vec![file.clone()],
            },
        };
        let item = ftll_protocol::TurnItem {
            id: "i1".into(),
            thread: thread.clone(),
            run: None,
            ordinal: 0,
            status: ftll_protocol::ItemStatus::Completed,
            body: ftll_protocol::TurnItemBody::UserMessage {
                text: "x".into(),
                attachments: Vec::new(),
            },
            parent: None,
            started_at: None,
            ended_at: None,
        };
        store
            .append(Batch {
                events: vec![Event::ItemUpserted { item }],
                outbound: Some(outbound.clone()),
                ..Batch::default()
            })
            .unwrap();
        let json: String = store
            .conn()
            .query_row("SELECT json FROM outbox", [], |row| row.get(0))
            .unwrap();
        assert!(json.len() < 200, "no bytes in the JSON: {json}");
        assert_eq!(store.outbox(&thread).unwrap(), [outbound]);
        store.delivered(&"i1".into()).unwrap();
        let blobs = |store: &Store| -> i64 {
            store
                .conn()
                .query_row("SELECT COUNT(*) FROM attachment_blobs", [], |row| row.get(0))
                .unwrap()
        };
        assert_eq!(blobs(&store), 1, "delivered, the bytes stay for previews");
        let read = store.attachment(&"i1".into(), 0).unwrap().unwrap();
        assert_eq!((read.name.as_str(), read.data.len()), ("a.bin", 300_000));
        assert!(store.attachment(&"i1".into(), 1).unwrap().is_none());
        store
            .append(Batch {
                events: vec![Event::ItemsRemoved {
                    thread: thread.clone(),
                    ordinal: 0,
                }],
                ..Batch::default()
            })
            .unwrap();
        assert_eq!(blobs(&store), 0, "the blobs went with their message");
    }

    /// A message back in the queue stays linked to its item and outbox row,
    /// which recovery leaves to the queue. Removed, it is kept discarded with its bytes if it may
    /// have arrived, or goes entirely if it never did.
    #[test]
    fn a_returned_message_stays_linked_to_its_item_and_row() {
        let (mut store, thread) = store_with_thread();
        let file = Attachment::Inline {
            name: "shot.png".into(),
            mime: "image/png".into(),
            data: vec![9, 8, 7].into(),
        };
        let blobs = |store: &Store| -> i64 {
            store
                .conn()
                .query_row("SELECT COUNT(*) FROM attachment_blobs", [], |row| row.get(0))
                .unwrap()
        };
        for (n, id) in ["i1", "i2"].into_iter().enumerate() {
            let item = ftll_protocol::TurnItem {
                id: id.into(),
                thread: thread.clone(),
                run: None,
                ordinal: n as u64,
                status: ftll_protocol::ItemStatus::Completed,
                body: ftll_protocol::TurnItemBody::UserMessage {
                    text: "look".into(),
                    attachments: Vec::new(),
                },
                parent: None,
                started_at: None,
                ended_at: None,
            };
            let outbound = Outbound {
                login: None,
                item: id.into(),
                thread: thread.clone(),
                session: SessionId("s".into()),
                message: format!("msg_{id}"),
                prompt: OutboundPrompt {
                    text: "look".into(),
                    attachments: vec![file.clone()],
                },
            };
            let mut message = queued(&format!("q{id}"));
            message.returned = true;
            message.maybe_received = id == "i1";
            message.item = Some(id.into());
            store
                .append(Batch {
                    events: vec![Event::ItemUpserted { item }],
                    outbound: Some(outbound),
                    ..Batch::default()
                })
                .unwrap();
            store
                .append(Batch {
                    events: vec![Event::QueueReturned {
                        thread: thread.clone(),
                        message,
                    }],
                    ..Batch::default()
                })
                .unwrap();
        }
        let back = store.queued(&"qi1".into()).unwrap().unwrap();
        let (item, outbound) = back.linked.expect("linked to its item and row");
        assert_eq!(item.id.as_str(), "i1");
        assert_eq!(
            (outbound.message.as_str(), outbound.prompt.attachments.clone()),
            ("msg_i1", vec![file])
        );
        assert!(
            store.outbox(&thread).unwrap().is_empty(),
            "the queue sends it, not recovery"
        );
        assert!(store.outbox_threads().unwrap().is_empty());
        assert_eq!(blobs(&store), 2);

        store
            .append(Batch {
                events: vec![
                    Event::DeliveryDiscarded {
                        thread: thread.clone(),
                        item: "i1".into(),
                    },
                    Event::QueueRemoved {
                        thread: thread.clone(),
                        id: "qi1".into(),
                    },
                ],
                ..Batch::default()
            })
            .unwrap();
        assert_eq!(
            store
                .undelivered(&thread)
                .unwrap()
                .iter()
                .map(|u| u.state)
                .collect::<Vec<_>>(),
            [DeliveryState::Discarded { maybe_received: true }]
        );
        assert!(
            store.attachment(&"i1".into(), 0).unwrap().is_some(),
            "kept with its message"
        );

        store
            .append(Batch {
                events: vec![
                    Event::QueueRemoved {
                        thread: thread.clone(),
                        id: "qi2".into(),
                    },
                    Event::ItemWithdrawn {
                        thread: thread.clone(),
                        item: "i2".into(),
                    },
                ],
                ..Batch::default()
            })
            .unwrap();
        assert!(store.item(&"i2".into()).unwrap().is_none());
        assert_eq!(blobs(&store), 1, "never sent, its bytes go with it");
    }

    /// For the sidebar's forks: a copied item gets its own blobs, which outlive the original's.
    #[test]
    fn a_forked_message_gets_its_own_copy_of_the_attachment_bytes() {
        let (mut store, thread) = store_with_thread();
        let item = |id: &str, ordinal| ftll_protocol::TurnItem {
            id: id.into(),
            thread: thread.clone(),
            run: None,
            ordinal,
            status: ftll_protocol::ItemStatus::Completed,
            body: ftll_protocol::TurnItemBody::UserMessage {
                text: "x".into(),
                attachments: Vec::new(),
            },
            parent: None,
            started_at: None,
            ended_at: None,
        };
        let outbound = Outbound {
            login: None,
            item: "i1".into(),
            thread: thread.clone(),
            session: SessionId("s".into()),
            message: "msg_1".into(),
            prompt: OutboundPrompt {
                text: "x".into(),
                attachments: vec![Attachment::Inline {
                    name: "shot.png".into(),
                    mime: "image/png".into(),
                    data: vec![1, 2, 3].into(),
                }],
            },
        };
        store
            .append(Batch {
                events: vec![Event::ItemUpserted { item: item("i1", 1) }],
                outbound: Some(outbound),
                ..Batch::default()
            })
            .unwrap();
        store
            .append(Batch {
                events: vec![Event::ItemUpserted { item: item("i2", 0) }],
                ..Batch::default()
            })
            .unwrap();
        assert_eq!(store.copy_item_blobs(&"i1".into(), &"i2".into()).unwrap(), 1);
        store
            .append(Batch {
                events: vec![Event::ItemsRemoved {
                    thread: thread.clone(),
                    ordinal: 1,
                }],
                ..Batch::default()
            })
            .unwrap();
        assert!(
            store.attachment(&"i1".into(), 0).unwrap().is_none(),
            "the original went"
        );
        let kept = store
            .attachment(&"i2".into(), 0)
            .unwrap()
            .expect("the copy stays");
        assert_eq!(
            (kept.name.as_str(), kept.data.as_ref()),
            ("shot.png", &[1u8, 2, 3][..])
        );
    }

    #[test]
    fn configuring_a_thread_keeps_its_place_in_the_sidebar() {
        let (mut store, thread) = store_with_thread();
        store
            .append(Batch {
                events: vec![Event::ThreadConfigured {
                    thread: thread.clone(),
                    model: Some("opencode/flash".into()),
                    variant: Some("high".into()),
                }],
                ..Batch::default()
            })
            .unwrap();
        let stored = store.thread(&thread).unwrap().unwrap();
        assert_eq!(stored.model.as_deref(), Some("opencode/flash"));
        assert_eq!(stored.variant.as_deref(), Some("high"));
        assert_eq!(stored.updated_at, 0);
    }
}
