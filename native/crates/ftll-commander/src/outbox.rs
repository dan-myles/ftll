//! The per-machine outbox: commands a client sent with `delivery: when_online` while their machine
//! was offline, kept in the commander's database until the machine is back or their time runs out.
//!
//! Every change is one transaction with its event in the commander's log
//! (`placement.queued`, `placement.delivered`, `placement.expired`), so the outbox and the log
//! never disagree, whatever stops the commander when.
//!
//! - A command waits under the client's own request id, so a client that sends it again (same
//!   id) is told it is queued, and after delivery gets the machine's answer.
//! - Delivery is in queue order, one at a time per machine ([`Core::outbox_next`]). An entry is
//!   marked sent, durably, before it goes; it is finished only by the machine's answer. A link that
//!   drops before the answer leaves it queued, and it goes again on the next link under the same id,
//!   which the satellite's receipts turn into the first attempt's answer: it runs once.
//! - Expiry ([`Core::outbox_expire`]) takes only entries never sent. One sent and not answered may
//!   have run, so it is sent again until it is answered, however late.

use ftll_protocol::placement::{self, Delivery, MAX_QUEUED, MAX_TTL};
use ftll_protocol::{Command, ErrorCode, Event, MachineId, Millis, Reply, RequestId, RpcError, ThreadId};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::core::Core;
use crate::{Error, Result};

/// Finished entries (delivered or expired) are kept this long for repeats, then dropped.
pub const KEEP_FINISHED: Millis = MAX_TTL as Millis;

/// A command's answer, as stored.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
enum Stored {
    Ok { reply: Box<Reply> },
    Err { error: RpcError },
}

/// Where a request id stands in the outbox.
#[derive(Debug, Clone, PartialEq)]
pub enum State {
    Queued {
        machine: MachineId,
        expires_at: Millis,
    },
    /// Boxed: a reply is large.
    Delivered(Box<Result<Reply, RpcError>>),
    Expired {
        machine: MachineId,
    },
}

impl State {
    /// What a client sending this request id is answered.
    pub fn answer(self) -> Result<Reply, RpcError> {
        match self {
            State::Queued { machine, expires_at } => Ok(Reply::Queued { machine, expires_at }),
            State::Delivered(outcome) => *outcome,
            State::Expired { machine } => Err(RpcError::new(
                ErrorCode::Unreachable,
                format!("{machine} was not back in time, so this was never sent"),
            )),
        }
    }
}

/// An entry on its way to its machine.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub request: RequestId,
    pub machine: MachineId,
    pub command: Command,
    /// How many times it was sent before this one.
    pub sent_before: u32,
}

/// Checks a `when_online` delivery's time to live and returns when it expires.
pub fn expiry(delivery: Delivery, now: Millis) -> Result<Millis, RpcError> {
    match delivery {
        Delivery::Now => Err(RpcError::new(ErrorCode::BadRequest, "not a queued delivery")),
        Delivery::WhenOnline { ttl } if ttl == 0 || ttl > MAX_TTL => Err(RpcError::new(
            ErrorCode::BadRequest,
            format!("a queued command's ttl is 1 to {MAX_TTL} ms, not {ttl}"),
        )),
        Delivery::WhenOnline { ttl } => Ok(now.saturating_add(ttl as Millis)),
    }
}

fn thread_of(command: &Command) -> Option<ThreadId> {
    match command.target() {
        placement::Target::Thread(thread) => Some(thread.clone()),
        _ => None,
    }
}

impl Core {
    /// Where `request` stands, if it was ever queued.
    pub fn outbox_state(&self, request: &RequestId) -> Result<Option<State>> {
        let row: Option<(String, String, Millis, Option<String>)> = self
            .conn()
            .query_row(
                "SELECT machine, state, expires_at, outcome FROM outbox WHERE request = ?1",
                [request.as_str()],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        let Some((machine, state, expires_at, outcome)) = row else {
            return Ok(None);
        };
        let machine = MachineId(machine);
        Ok(Some(match state.as_str() {
            "queued" => State::Queued { machine, expires_at },
            "expired" => State::Expired { machine },
            _ => {
                let stored: Stored = serde_json::from_str(outcome.as_deref().unwrap_or("null"))?;
                State::Delivered(Box::new(match stored {
                    Stored::Ok { reply } => Ok(*reply),
                    Stored::Err { error } => Err(error),
                }))
            }
        }))
    }

    /// Queues `command` for `machine` under `request` until `expires_at`. A request id already in
    /// the outbox is left as it is and its state returned, so a repeat never queues twice.
    pub fn outbox_queue(
        &mut self,
        request: &RequestId,
        machine: &MachineId,
        command: &Command,
        expires_at: Millis,
        now: Millis,
    ) -> Result<std::result::Result<State, RpcError>> {
        if let Some(state) = self.outbox_state(request)? {
            return Ok(Ok(state));
        }
        let waiting: i64 = self.conn().query_row(
            "SELECT COUNT(*) FROM outbox WHERE machine = ?1 AND state = 'queued'",
            [machine.as_str()],
            |row| row.get(0),
        )?;
        if waiting >= MAX_QUEUED as i64 {
            return Ok(Err(RpcError::new(
                ErrorCode::Conflict,
                format!("{machine} already has {MAX_QUEUED} commands waiting for it"),
            )));
        }
        let json = serde_json::to_string(command)?;
        let event = placement::Event::Queued {
            request: request.clone(),
            machine: machine.clone(),
            thread: thread_of(command),
            expires_at,
        };
        self.write(vec![Event::Placement(event)], |tx| {
            tx.execute(
                "INSERT INTO outbox (request, machine, command, queued_at, expires_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![request.as_str(), machine.as_str(), json, now, expires_at],
            )?;
            Ok(())
        })?;
        Ok(Ok(State::Queued {
            machine: machine.clone(),
            expires_at,
        }))
    }

    /// The next entry to send `machine`, in queue order, marked sent. Entries whose time ran out
    /// before they were ever sent are expired on the way. `None` when nothing waits.
    pub fn outbox_next(&mut self, machine: &MachineId, now: Millis) -> Result<Option<Entry>> {
        loop {
            let row: Option<(String, String, Millis, u32)> = self
                .conn()
                .query_row(
                    "SELECT request, command, expires_at, sent FROM outbox
                     WHERE machine = ?1 AND state = 'queued' ORDER BY id LIMIT 1",
                    [machine.as_str()],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
                )
                .optional()?;
            let Some((request, command, expires_at, sent)) = row else {
                return Ok(None);
            };
            let request = RequestId(request);
            if sent == 0 && expires_at <= now {
                self.expire(&request, machine, now)?;
                continue;
            }
            let command: Command = serde_json::from_str(&command)?;
            self.conn().execute(
                "UPDATE outbox SET sent = sent + 1 WHERE request = ?1",
                [request.as_str()],
            )?;
            return Ok(Some(Entry {
                request,
                machine: machine.clone(),
                command,
                sent_before: sent,
            }));
        }
    }

    /// `machine` answered queued `request` with `outcome`. Nothing if it was already finished.
    pub fn outbox_delivered(
        &mut self,
        request: &RequestId,
        outcome: &Result<Reply, RpcError>,
        now: Millis,
    ) -> Result<bool> {
        let Some(State::Queued { machine, .. }) = self.outbox_state(request)? else {
            return Ok(false);
        };
        let stored = match outcome {
            Ok(reply) => Stored::Ok {
                reply: Box::new(reply.clone()),
            },
            Err(error) => Stored::Err { error: error.clone() },
        };
        let json = serde_json::to_string(&stored)?;
        let event = placement::Event::Delivered {
            request: request.clone(),
            machine,
            error: outcome.as_ref().err().cloned(),
        };
        self.write(vec![Event::Placement(event)], |tx| {
            tx.execute(
                "UPDATE outbox SET state = 'delivered', outcome = ?2, finished_at = ?3 WHERE request = ?1",
                params![request.as_str(), json, now],
            )?;
            Ok(())
        })?;
        Ok(true)
    }

    fn expire(&mut self, request: &RequestId, machine: &MachineId, now: Millis) -> Result<()> {
        let event = placement::Event::Expired {
            request: request.clone(),
            machine: machine.clone(),
        };
        self.write(vec![Event::Placement(event)], |tx| {
            tx.execute(
                "UPDATE outbox SET state = 'expired', finished_at = ?2 WHERE request = ?1",
                params![request.as_str(), now],
            )?;
            Ok(())
        })?;
        Ok(())
    }

    /// Expires every entry whose time ran out before it was ever sent, and forgets finished
    /// entries older than [`KEEP_FINISHED`]. Returns the expired ones.
    pub fn outbox_expire(&mut self, now: Millis) -> Result<Vec<RequestId>> {
        let due: Vec<(String, String)> = {
            let mut statement = self.conn().prepare(
                "SELECT request, machine FROM outbox
                 WHERE state = 'queued' AND sent = 0 AND expires_at <= ?1 ORDER BY id",
            )?;
            let rows = statement.query_map([now], |row| Ok((row.get(0)?, row.get(1)?)))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let mut expired = Vec::new();
        for (request, machine) in due {
            let request = RequestId(request);
            self.expire(&request, &MachineId(machine), now)?;
            expired.push(request);
        }
        self.conn().execute(
            "DELETE FROM outbox WHERE state != 'queued' AND finished_at < ?1",
            [now.saturating_sub(KEEP_FINISHED)],
        )?;
        Ok(expired)
    }

    /// Machines with commands waiting.
    pub fn outbox_machines(&self) -> Result<Vec<MachineId>> {
        let mut statement = self
            .conn()
            .prepare("SELECT DISTINCT machine FROM outbox WHERE state = 'queued' ORDER BY machine")?;
        let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
        Ok(rows
            .collect::<rusqlite::Result<Vec<_>>>()?
            .into_iter()
            .map(MachineId)
            .collect())
    }

    /// How many commands wait for `machine`.
    pub fn outbox_waiting(&self, machine: &MachineId) -> Result<usize> {
        let count: i64 = self.conn().query_row(
            "SELECT COUNT(*) FROM outbox WHERE machine = ?1 AND state = 'queued'",
            [machine.as_str()],
            |row| row.get(0),
        )?;
        usize::try_from(count).map_err(|_| Error::Io(std::io::Error::other("negative count")))
    }
}
