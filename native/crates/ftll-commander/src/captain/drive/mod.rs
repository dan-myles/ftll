//! A captain's Drive: `AGENTS.md`, `CREW.md`, `NOTES.md`, `skills/`, `reports/`, `handoffs/`,
//! revisioned exactly like a swarm's memory ([`crate::hub::memory`]).
//!
//! - **SQLite is the truth.** Every write is a row of `captain_drive` with its actor, thread and
//!   full text; a file's text is its newest row. Context blocks read rows, never the disk.
//! - **The disk follows** ([`disk`]): after its row commits, a write lands in
//!   `<commander>/captains/<id>/` (temp file, rename); every start writes the disk back to the rows,
//!   so a crash between the two loses nothing.
//! - **One writer at a time**, under the core's lock: of two writers from the same revision the
//!   second is refused with a conflict.
//! - **A request id changes the Drive once** (`captain_receipts`), whoever sends it.
//! - **Who may do what.** The captain and the user: everything. A crew thread: read `CREW.md` and
//!   `skills/`, nothing else ([`tool`]).

pub mod disk;
pub mod tool;

use std::sync::Arc;

use ftll_protocol::captain::{
    self as wire, CaptainId, DriveFile, DriveRevision, DriveSummary, HISTORY, MAX_FILE, MAX_FILES,
};
use ftll_protocol::hub::memory::Actor;
use ftll_protocol::{ErrorCode, Millis, Reply, RequestId, RpcError, ThreadId};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::core::Core;
use crate::server::Commander;

/// Revisions kept per file.
const KEPT_REVISIONS: i64 = 200;
/// How long a request id's outcome is kept.
const KEEP_RECEIPTS: Millis = 7 * 24 * 60 * 60 * 1000;

fn actor(text: &str) -> Actor {
    Actor::parse(text).unwrap_or(Actor::System)
}

fn bytes(text: &str) -> u64 {
    u64::try_from(text.len()).unwrap_or(u64::MAX)
}

/// Every file of `captain`'s Drive now, by path.
pub fn files(conn: &rusqlite::Connection, captain: &CaptainId) -> crate::Result<Vec<DriveFile>> {
    let mut statement = conn.prepare(
        "SELECT d.path, d.revision, d.actor, d.at, length(CAST(d.text AS BLOB)) FROM captain_drive d
          WHERE d.captain = ?1 AND d.revision = (
            SELECT max(revision) FROM captain_drive e WHERE e.captain = d.captain AND e.path = d.path)
          ORDER BY d.path",
    )?;
    let rows = statement.query_map([captain.as_str()], |r| {
        Ok(DriveFile {
            path: r.get(0)?,
            revision: u64::try_from(r.get::<_, i64>(1)?).unwrap_or_default(),
            actor: actor(&r.get::<_, String>(2)?),
            at: r.get(3)?,
            bytes: u64::try_from(r.get::<_, i64>(4)?).unwrap_or_default(),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// The Drive in brief.
pub fn summary(conn: &rusqlite::Connection, captain: &CaptainId) -> crate::Result<DriveSummary> {
    let (files, revision): (i64, Option<i64>) = conn.query_row(
        "SELECT count(DISTINCT path), max(id) FROM captain_drive WHERE captain = ?1",
        [captain.as_str()],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(DriveSummary {
        files: super::count(files),
        revision: revision.and_then(|r| u64::try_from(r).ok()).unwrap_or_default(),
    })
}

/// `path`'s current revision and text, if it has any.
pub fn current(
    conn: &rusqlite::Connection,
    captain: &CaptainId,
    path: &str,
) -> crate::Result<Option<(u64, String)>> {
    Ok(conn
        .query_row(
            "SELECT revision, text FROM captain_drive WHERE captain = ?1 AND path = ?2
              ORDER BY revision DESC LIMIT 1",
            params![captain.as_str(), path],
            |r| Ok((u64::try_from(r.get::<_, i64>(0)?).unwrap_or_default(), r.get(1)?)),
        )
        .optional()?)
}

/// `path` at `revision` (its current one when `None`): `(0, "")` for a file never written.
pub fn read(
    conn: &rusqlite::Connection,
    captain: &CaptainId,
    path: &str,
    revision: Option<u64>,
) -> Result<(u64, String), RpcError> {
    wire::check_path(path).map_err(|e| RpcError::new(ErrorCode::BadRequest, e))?;
    let internal = |e: rusqlite::Error| RpcError::new(ErrorCode::Internal, e.to_string());
    match revision {
        None => Ok(current(conn, captain, path)
            .map_err(|e| RpcError::new(ErrorCode::Internal, e.to_string()))?
            .unwrap_or_default()),
        Some(revision) => conn
            .query_row(
                "SELECT text FROM captain_drive WHERE captain = ?1 AND path = ?2 AND revision = ?3",
                params![captain.as_str(), path, revision as i64],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .map_err(internal)?
            .map(|text| (revision, text))
            .ok_or_else(|| RpcError::new(ErrorCode::NotFound, format!("{path} has no revision {revision}"))),
    }
}

/// `path`'s revisions, newest first.
pub fn history(
    conn: &rusqlite::Connection,
    captain: &CaptainId,
    path: &str,
) -> crate::Result<Vec<DriveRevision>> {
    let mut statement = conn.prepare(
        "SELECT revision, actor, thread, at, length(CAST(text AS BLOB)) FROM captain_drive
          WHERE captain = ?1 AND path = ?2 ORDER BY revision DESC LIMIT ?3",
    )?;
    let rows = statement.query_map(params![captain.as_str(), path, HISTORY as i64], |r| {
        Ok(DriveRevision {
            revision: u64::try_from(r.get::<_, i64>(0)?).unwrap_or_default(),
            actor: actor(&r.get::<_, String>(1)?),
            thread: r.get::<_, Option<String>>(2)?.map(ThreadId),
            at: r.get(3)?,
            bytes: u64::try_from(r.get::<_, i64>(4)?).unwrap_or_default(),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// How a write's text is made from the file's current text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Change {
    /// The whole new text.
    Write(String),
    /// Added to the end, on a line of its own.
    Append(String),
}

/// Who writes, under which request id.
pub struct Signed {
    pub captain: CaptainId,
    pub actor: Actor,
    pub thread: Option<ThreadId>,
    pub request: RequestId,
}

/// What a request id's write came to, kept as its receipt.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
enum Receipt {
    Written { path: String, revision: u64 },
    Refused { code: ErrorCode, message: String },
}

/// Writes `path` as `signed` says, unless it moved past `expected` (`None`: whatever it is now,
/// for an append). Returns the new revision. Runs under the core's lock; the same request id
/// again answers what it answered first.
pub fn write(
    core: &mut Core,
    signed: &Signed,
    path: &str,
    change: Change,
    expected: Option<u64>,
) -> Result<u64, RpcError> {
    write_with(core, signed, path, change, expected, |_| Ok(()))
}

/// Commit the caller's associated decision only with a successful revision.
pub(crate) fn write_with(
    core: &mut Core,
    signed: &Signed,
    path: &str,
    change: Change,
    expected: Option<u64>,
    record: impl FnOnce(&rusqlite::Connection) -> crate::Result<()>,
) -> Result<u64, RpcError> {
    let internal = |e: crate::Error| RpcError::new(ErrorCode::Internal, e.to_string());
    let receipt: Option<String> = core
        .conn()
        .query_row(
            "SELECT outcome FROM captain_receipts WHERE request = ?1",
            [signed.request.as_str()],
            |r| r.get(0),
        )
        .optional()
        .map_err(|e| internal(e.into()))?;
    if let Some(receipt) = receipt.and_then(|text| serde_json::from_str::<Receipt>(&text).ok()) {
        return match receipt {
            Receipt::Written { revision, .. } => Ok(revision),
            Receipt::Refused { code, message } => Err(RpcError::new(code, message)),
        };
    }
    let decided = decide(core, signed, path, change, expected);
    let receipt = match &decided {
        Ok((revision, _)) => Receipt::Written {
            path: path.to_owned(),
            revision: *revision,
        },
        Err(error) => Receipt::Refused {
            code: error.code,
            message: error.message.clone(),
        },
    };
    let receipt = serde_json::to_string(&receipt).map_err(|e| internal(e.into()))?;
    let now = core.now();
    let request = signed.request.clone();
    let (events, row) = match &decided {
        Ok((revision, text)) => (
            vec![ftll_protocol::Event::Captain(wire::Event::DriveWritten {
                captain: signed.captain.clone(),
                path: path.to_owned(),
                revision: *revision,
                actor: signed.actor,
            })],
            Some((*revision, text.clone())),
        ),
        Err(_) => (Vec::new(), None),
    };
    let (captain, actor, thread, file) = (
        signed.captain.clone(),
        signed.actor,
        signed.thread.clone(),
        path.to_owned(),
    );
    let written = row.clone();
    core.write(events, move |tx| {
        if let Some((revision, text)) = written {
            record(tx)?;
            tx.execute(
                "INSERT INTO captain_drive (captain, path, revision, actor, thread, text, at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    captain.as_str(),
                    file,
                    revision as i64,
                    actor.as_str(),
                    thread.as_ref().map(ThreadId::as_str),
                    text,
                    now
                ],
            )?;
            tx.execute(
                "DELETE FROM captain_drive WHERE captain = ?1 AND path = ?2 AND revision <= ?3",
                params![captain.as_str(), file, revision as i64 - KEPT_REVISIONS],
            )?;
        }
        tx.execute(
            "INSERT INTO captain_receipts (request, outcome, at) VALUES (?1, ?2, ?3)",
            params![request.as_str(), receipt, now],
        )?;
        tx.execute(
            "DELETE FROM captain_receipts WHERE at < ?1",
            [now - KEEP_RECEIPTS],
        )?;
        Ok(())
    })
    .map_err(internal)?;
    if let Some((_, text)) = &row
        && let Err(error) = disk::write(core.dir(), &signed.captain, path, text)
    {
        tracing::warn!(captain = %signed.captain, path, %error, "could not copy a Drive file to disk; the next start does");
    }
    core.hub_signal().bump();
    decided.map(|(revision, _)| revision)
}

fn decide(
    core: &Core,
    signed: &Signed,
    path: &str,
    change: Change,
    expected: Option<u64>,
) -> Result<(u64, String), RpcError> {
    let bad = |m: String| RpcError::new(ErrorCode::BadRequest, m);
    let internal = |e: crate::Error| RpcError::new(ErrorCode::Internal, e.to_string());
    wire::check_path(path).map_err(bad)?;
    let chief = signed.captain.as_str() == crate::chief::ID;
    if (path == ftll_protocol::chief::PROFILE && (!chief || signed.actor != Actor::User))
        || (chief && path == wire::AGENTS && !matches!(signed.actor, Actor::System | Actor::User))
    {
        return Err(RpcError::new(
            ErrorCode::Forbidden,
            "Only you can edit Construct’s profile and standing orders.",
        ));
    }
    if path.starts_with("errands/")
        && (signed.actor != Actor::Errand || signed.captain.as_str() != crate::chief::ID)
    {
        return Err(bad("Only Construct can record an errand result.".into()));
    }
    let conn = core.conn();
    if super::load(conn, &signed.captain).map_err(internal)?.is_none() {
        return Err(RpcError::new(
            ErrorCode::NotFound,
            format!("no such swarm {}", signed.captain),
        ));
    }
    let (revision, text) = current(conn, &signed.captain, path)
        .map_err(internal)?
        .unwrap_or_default();
    if let Some(expected) = expected
        && expected != revision
    {
        return Err(RpcError::new(
            ErrorCode::Conflict,
            format!("{path} is at revision {revision}, not {expected}: read it again, then change it"),
        ));
    }
    if revision == 0 {
        let held = files(conn, &signed.captain).map_err(internal)?.len();
        if held >= MAX_FILES {
            return Err(bad(format!("a Drive holds at most {MAX_FILES} files")));
        }
    }
    let next = match change {
        Change::Write(text) => text,
        Change::Append(more) => {
            let mut joined = text;
            if !joined.is_empty() && !joined.ends_with('\n') {
                joined.push('\n');
            }
            joined.push_str(&more);
            if !joined.ends_with('\n') {
                joined.push('\n');
            }
            joined
        }
    };
    if next.len() > MAX_FILE {
        return Err(bad(format!(
            "{path} would be {} bytes; a Drive file is at most {MAX_FILE}",
            bytes(&next)
        )));
    }
    Ok((revision + 1, next))
}

/// Startup: every Drive file's current text back on disk, and folders of captains gone removed.
pub fn reconcile(core: &Core) -> crate::Result<()> {
    let conn = core.conn();
    let captains: Vec<CaptainId> = super::rows(conn)?.into_iter().map(|row| row.id).collect();
    disk::sweep(core.dir(), &captains);
    for captain in &captains {
        for file in files(conn, captain)? {
            let Some((_, text)) = current(conn, captain, &file.path)? else {
                continue;
            };
            if disk::read(core.dir(), captain, &file.path).as_deref() == Some(text.as_str()) {
                continue;
            }
            if let Err(error) = disk::write(core.dir(), captain, &file.path, &text) {
                tracing::warn!(%captain, path = %file.path, %error, "could not write a Drive file back to disk");
            }
        }
    }
    Ok(())
}

/// Answers a client's Drive command, as the user.
pub async fn command(
    commander: &Arc<Commander>,
    id: RequestId,
    command: wire::Command,
) -> Result<Reply, RpcError> {
    let internal = |e: crate::Error| RpcError::new(ErrorCode::Internal, e.to_string());
    commander
        .with(move |inner| {
            let core = &mut inner.core;
            let captain = command.captain().clone();
            if super::load(core.conn(), &captain).map_err(internal)?.is_none() {
                return Err(RpcError::new(
                    ErrorCode::NotFound,
                    format!("no such swarm {captain}"),
                ));
            }
            let reply = match command {
                wire::Command::DriveList { .. } => wire::Reply::Drive {
                    summary: summary(core.conn(), &captain).map_err(internal)?,
                    files: files(core.conn(), &captain).map_err(internal)?,
                    captain,
                },
                wire::Command::DriveRead { path, revision, .. } => {
                    let (revision, text) = read(core.conn(), &captain, &path, revision)?;
                    wire::Reply::File {
                        captain,
                        path,
                        revision,
                        text,
                    }
                }
                wire::Command::DriveHistory { path, .. } => {
                    wire::check_path(&path).map_err(|e| RpcError::new(ErrorCode::BadRequest, e))?;
                    wire::Reply::History {
                        revisions: history(core.conn(), &captain, &path).map_err(internal)?,
                        captain,
                        path,
                    }
                }
                wire::Command::DriveWrite {
                    path,
                    text,
                    expected_revision,
                    ..
                } => {
                    let signed = Signed {
                        captain: captain.clone(),
                        actor: Actor::User,
                        thread: None,
                        request: id,
                    };
                    let revision = write(core, &signed, &path, Change::Write(text), Some(expected_revision))?;
                    wire::Reply::Written {
                        captain,
                        path,
                        revision,
                    }
                }
                _ => return Err(RpcError::new(ErrorCode::BadRequest, "not a Drive command")),
            };
            Ok(Reply::Captain(reply))
        })
        .await
}
