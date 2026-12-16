//! A swarm's memory on the commander (unit H2, `docs/COMMANDER.md` §3.3). The shapes and rules
//! clients and agents see are in [`ftll_protocol::hub::memory`].
//!
//! - **SQLite is the truth.** Every write is a row of `memory_revisions` with its actor, thread
//!   and full text; the file's current text is its newest row. The context block every hub
//!   thread gets ([`preview`]) reads rows, never the disk, so a half-written file is never shown.
//! - **The disk follows** ([`disk`]): each write lands in the project's memory folder (temp file,
//!   rename) before its row commits, and every start puts the disk back to the rows.
//! - **One writer at a time.** Every change runs under the core's lock, so the
//!   `expected_revision` check and the write are one step: of two writers from the same revision,
//!   the second is refused with a conflict.
//! - **A request id changes memory once.** A change's request id is kept with what it did
//!   (`memory_receipts`), in the transaction that made it; the same id again gets that outcome.
//! - **Who may write what.** `INSTRUCTIONS.md` only by the user (and, while it has never been
//!   written, by a swarm's bootstrap: [`super::bootstrap`]). `MEMORY.md`'s open requests
//!   only by the commander ([`Actor::System`]): any other edit that drops an open request's line
//!   is refused. Habits are proposed by anyone, kept or dismissed by the orchestrator or the user,
//!   and promoted only by the user, into `INSTRUCTIONS.md`, as the user's revision.
//!
//! [`tool`] is the `project_memory` tool and the client's `memory.*` commands.

pub mod diff;
pub mod disk;
pub mod tool;

use std::sync::{Mutex, PoisonError};

use ftll_protocol::hub::memory::{
    self as wire, Actor, File, Habit, HabitAction, HabitState, Revision, Summary, UserRequest,
};
use ftll_protocol::{ErrorCode, Millis, ProjectId, RpcError, ThreadId};
use ftll_store::Subject;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::core::Core;

/// Memory's tables. A step on main never changes.
pub const MEMORY: Subject = Subject {
    name: "memory",
    steps: &[
        // 1: every revision of every memory file, with its full text; what each request id did;
        // the open and closed user requests; the habits; and a counter per project that moves
        // with every change, for clients to know when to read again.
        "
    CREATE TABLE memory_revisions (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        project TEXT NOT NULL,
        path TEXT NOT NULL,
        revision INTEGER NOT NULL,
        actor TEXT NOT NULL,
        thread TEXT,
        note TEXT NOT NULL,
        text TEXT NOT NULL,
        at INTEGER NOT NULL,
        UNIQUE (project, path, revision)
    );
    CREATE TABLE memory_receipts (
        request TEXT PRIMARY KEY,
        outcome TEXT NOT NULL,
        at INTEGER NOT NULL
    );
    CREATE INDEX memory_receipts_by_age ON memory_receipts (at);
    CREATE TABLE memory_requests (
        project TEXT NOT NULL,
        id INTEGER NOT NULL,
        text TEXT NOT NULL,
        open INTEGER NOT NULL,
        at INTEGER NOT NULL,
        PRIMARY KEY (project, id)
    );
    CREATE TABLE memory_habits (
        project TEXT NOT NULL,
        id INTEGER NOT NULL,
        text TEXT NOT NULL,
        state TEXT NOT NULL,
        actor TEXT NOT NULL,
        thread TEXT,
        at INTEGER NOT NULL,
        updated INTEGER NOT NULL,
        PRIMARY KEY (project, id)
    );
    CREATE TABLE memory_changes (project TEXT PRIMARY KEY, revision INTEGER NOT NULL);
    ",
    ],
    legacy: &[],
};

/// Revisions kept per file; older ones are dropped and can no longer be reverted to.
const KEPT_REVISIONS: i64 = 200;
/// How long a request id's outcome is kept: far longer than any resend.
const KEEP_RECEIPTS: Millis = 7 * 24 * 60 * 60 * 1000;

/// A test seam: the next write of this (project, path) stops after its file's rename, before its
/// row, as a crash there would.
#[doc(hidden)]
pub static CRASH_AFTER_RENAME: Mutex<Option<(ProjectId, String)>> = Mutex::new(None);

/// Why a change was refused, as the agent or the client reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub code: ErrorCode,
    pub message: String,
}

impl Refused {
    fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    fn bad(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::BadRequest, message)
    }
}

impl From<crate::Error> for Refused {
    fn from(error: crate::Error) -> Self {
        Self::new(ErrorCode::Internal, format!("FTLL's construct failed: {error}"))
    }
}

impl From<rusqlite::Error> for Refused {
    fn from(error: rusqlite::Error) -> Self {
        crate::Error::from(error).into()
    }
}

impl From<Refused> for RpcError {
    fn from(refused: Refused) -> Self {
        RpcError::new(refused.code, refused.message)
    }
}

/// Who asks for a change, and under which request id.
#[derive(Debug, Clone)]
pub struct Signed<'a> {
    pub project: &'a ProjectId,
    pub actor: Actor,
    pub thread: Option<&'a ThreadId>,
    pub request: &'a str,
    pub now: Millis,
}

/// One change to a project's memory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Append {
        path: String,
        text: String,
        expected: Option<u64>,
    },
    Edit {
        path: String,
        old: String,
        new: String,
        expected: u64,
    },
    Write {
        path: String,
        text: String,
        expected: u64,
    },
    Revert {
        path: String,
        revision: u64,
        expected: u64,
    },
    EditHabit {
        habit: u32,
        expected_text: String,
        text: String,
    },
    ProposeHabit {
        text: String,
    },
    Habit {
        habit: u32,
        action: HabitAction,
    },
    OpenRequest {
        text: String,
    },
    SetRequest {
        request: u32,
        open: bool,
    },
}

/// What a change did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "did", rename_all = "snake_case")]
pub enum Outcome {
    /// `path` is at `revision` (unchanged when the text was already that).
    Written {
        path: String,
        revision: u64,
    },
    Habit {
        habit: u32,
        state: HabitState,
    },
    Request {
        request: u32,
        open: bool,
    },
}

// Reading

/// `path`'s newest revision: its number, text, actor and time; `None` for a file never written.
fn current(
    conn: &rusqlite::Connection,
    project: &ProjectId,
    path: &str,
) -> crate::Result<Option<(u64, String, Actor, Millis)>> {
    Ok(conn
        .query_row(
            "SELECT revision, text, actor, at FROM memory_revisions
              WHERE project = ?1 AND path = ?2 ORDER BY revision DESC LIMIT 1",
            params![project.as_str(), path],
            |r| {
                Ok((
                    u64::try_from(r.get::<_, i64>(0)?).unwrap_or_default(),
                    r.get(1)?,
                    Actor::parse(&r.get::<_, String>(2)?).unwrap_or(Actor::System),
                    r.get(3)?,
                ))
            },
        )
        .optional()?)
}

/// `path`'s text now (revision 0 and empty for a file never written), or at `revision`.
pub fn read(
    conn: &rusqlite::Connection,
    project: &ProjectId,
    path: &str,
    revision: Option<u64>,
) -> Result<(u64, String), Refused> {
    wire::check_path(path).map_err(Refused::bad)?;
    match revision {
        None => Ok(current(conn, project, path)?.map_or((0, String::new()), |(n, text, ..)| (n, text))),
        Some(revision) => {
            let text: Option<String> = conn
                .query_row(
                    "SELECT text FROM memory_revisions WHERE project = ?1 AND path = ?2 AND revision = ?3",
                    params![project.as_str(), path, revision as i64],
                    |r| r.get(0),
                )
                .optional()?;
            text.map(|text| (revision, text)).ok_or_else(|| {
                Refused::new(
                    ErrorCode::NotFound,
                    format!("`{path}` has no revision {revision} kept."),
                )
            })
        }
    }
}

/// Every file of `project` as it is now, by path.
pub fn files(conn: &rusqlite::Connection, project: &ProjectId) -> crate::Result<Vec<File>> {
    let mut statement = conn.prepare(
        "SELECT r.path, r.revision, length(CAST(r.text AS BLOB)), r.actor, r.at FROM memory_revisions r
          WHERE r.project = ?1 AND r.revision =
                (SELECT MAX(revision) FROM memory_revisions m WHERE m.project = r.project AND m.path = r.path)
          ORDER BY r.path",
    )?;
    let rows = statement.query_map([project.as_str()], |r| {
        let path: String = r.get(0)?;
        Ok((
            path,
            r.get::<_, i64>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, String>(3)?,
            r.get(4)?,
        ))
    })?;
    let mut files = Vec::new();
    for row in rows {
        let (path, revision, size, actor, at) = row?;
        let Ok(section) = wire::check_path(&path) else {
            continue;
        };
        files.push(File {
            path,
            section,
            revision: u64::try_from(revision).unwrap_or_default(),
            size: u64::try_from(size).unwrap_or_default(),
            actor: Actor::parse(&actor).unwrap_or(Actor::System),
            at,
        });
    }
    Ok(files)
}

/// `path`'s kept revisions, newest first, at most [`wire::HISTORY`].
pub fn history(
    conn: &rusqlite::Connection,
    project: &ProjectId,
    path: &str,
) -> Result<Vec<Revision>, Refused> {
    wire::check_path(path).map_err(Refused::bad)?;
    let mut statement = conn.prepare(
        "SELECT revision, actor, thread, at, note, length(CAST(text AS BLOB)) FROM memory_revisions
          WHERE project = ?1 AND path = ?2 ORDER BY revision DESC LIMIT ?3",
    )?;
    let rows = statement.query_map(params![project.as_str(), path, wire::HISTORY as i64], |r| {
        Ok(Revision {
            revision: u64::try_from(r.get::<_, i64>(0)?).unwrap_or_default(),
            actor: Actor::parse(&r.get::<_, String>(1)?).unwrap_or(Actor::System),
            thread: r.get::<_, Option<String>>(2)?.map(ThreadId),
            at: r.get(3)?,
            note: r.get(4)?,
            size: u64::try_from(r.get::<_, i64>(5)?).unwrap_or_default(),
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// What `revision` of `path` changed from the one before it, as a unified diff.
pub fn diff(
    conn: &rusqlite::Connection,
    project: &ProjectId,
    path: &str,
    revision: u64,
) -> Result<String, Refused> {
    let (_, after) = read(conn, project, path, Some(revision))?;
    let before = match revision {
        0 | 1 => String::new(),
        n => read(conn, project, path, Some(n - 1)).map_or_else(|_| String::new(), |(_, text)| text),
    };
    Ok(diff::unified(&before, &after))
}

pub fn requests(conn: &rusqlite::Connection, project: &ProjectId) -> crate::Result<Vec<UserRequest>> {
    let mut statement =
        conn.prepare("SELECT id, text, open, at FROM memory_requests WHERE project = ?1 ORDER BY id")?;
    let rows = statement.query_map([project.as_str()], |r| {
        Ok(UserRequest {
            id: u32::try_from(r.get::<_, i64>(0)?).unwrap_or_default(),
            text: r.get(1)?,
            open: r.get::<_, i64>(2)? != 0,
            at: r.get(3)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn habit_state(text: &str) -> HabitState {
    match text {
        "kept" => HabitState::Kept,
        "dismissed" => HabitState::Dismissed,
        "promoted" => HabitState::Promoted,
        "pruned" => HabitState::Pruned,
        _ => HabitState::Probation,
    }
}

fn habit_word(state: HabitState) -> &'static str {
    match state {
        HabitState::Probation => "probation",
        HabitState::Kept => "kept",
        HabitState::Dismissed => "dismissed",
        HabitState::Promoted => "promoted",
        HabitState::Pruned => "pruned",
    }
}

pub fn habits(conn: &rusqlite::Connection, project: &ProjectId) -> crate::Result<Vec<Habit>> {
    let mut statement = conn.prepare(
        "SELECT id, text, state, actor, thread, at, updated FROM memory_habits WHERE project = ?1 ORDER BY id",
    )?;
    let rows = statement.query_map([project.as_str()], |r| {
        Ok(Habit {
            id: u32::try_from(r.get::<_, i64>(0)?).unwrap_or_default(),
            text: r.get(1)?,
            state: habit_state(&r.get::<_, String>(2)?),
            actor: Actor::parse(&r.get::<_, String>(3)?).unwrap_or(Actor::System),
            thread: r.get::<_, Option<String>>(4)?.map(ThreadId),
            at: r.get(5)?,
            updated: r.get(6)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// `project`'s memory in brief, for its hub's snapshot.
pub fn summary(conn: &rusqlite::Connection, project: &ProjectId) -> crate::Result<Summary> {
    let revision: Option<i64> = conn
        .query_row(
            "SELECT revision FROM memory_changes WHERE project = ?1",
            [project.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    let Some(revision) = revision else {
        return Ok(Summary::default());
    };
    let count = |sql: &str| -> crate::Result<u32> {
        let n: i64 = conn.query_row(sql, [project.as_str()], |r| r.get(0))?;
        Ok(u32::try_from(n).unwrap_or_default())
    };
    Ok(Summary {
        revision: u64::try_from(revision).unwrap_or_default(),
        files: count("SELECT count(DISTINCT path) FROM memory_revisions WHERE project = ?1")?,
        open_requests: count("SELECT count(*) FROM memory_requests WHERE project = ?1 AND open = 1")?,
        probation: count("SELECT count(*) FROM memory_habits WHERE project = ?1 AND state = 'probation'")?,
    })
}

/// One search hit.
pub type Hit = ftll_mcp::tools::memory::Hit;

/// Lines of `project`'s files holding `query`, case-insensitive, at most `limit`.
pub fn search(
    conn: &rusqlite::Connection,
    project: &ProjectId,
    query: &str,
    limit: usize,
) -> Result<Vec<Hit>, Refused> {
    let query = query.trim();
    if query.is_empty() || query.len() > wire::MAX_QUERY {
        return Err(Refused::bad(format!(
            "A search needs a query of 1 to {} bytes.",
            wire::MAX_QUERY
        )));
    }
    let needle = query.to_lowercase();
    let limit = limit.clamp(1, wire::MAX_HITS);
    let mut hits = Vec::new();
    for file in files(conn, project)? {
        let (_, text) = read(conn, project, &file.path, None)?;
        for (n, line) in text.lines().enumerate() {
            if line.to_lowercase().contains(&needle) {
                hits.push(Hit {
                    path: file.path.clone(),
                    line: u32::try_from(n + 1).unwrap_or(u32::MAX),
                    text: line.chars().take(400).collect(),
                });
                if hits.len() == limit {
                    return Ok(hits);
                }
            }
        }
    }
    Ok(hits)
}

/// Lines `offset..offset + limit` of `text`, as a read page.
pub fn page(path: &str, revision: u64, text: &str, offset: u32, limit: u32) -> ftll_mcp::tools::memory::Page {
    let limit = limit.clamp(1, wire::READ_MAX);
    let total = u32::try_from(text.lines().count()).unwrap_or(u32::MAX);
    let lines: Vec<&str> = text.lines().skip(offset as usize).take(limit as usize).collect();
    let shown = u32::try_from(lines.len()).unwrap_or_default();
    let next = offset.saturating_add(shown);
    ftll_mcp::tools::memory::Page {
        path: path.to_owned(),
        revision,
        offset,
        lines: shown,
        total_lines: total,
        next_offset: (next < total).then_some(next),
        text: lines.join("\n"),
    }
}

/// How much of a file the context block shows.
const PREVIEW_CHARS: usize = 900;
/// Habits the context block lists.
const PREVIEW_HABITS: usize = 5;

/// The memory part of a hub thread's context block: the rules and the notes as their current
/// revisions have them, each cut to [`PREVIEW_CHARS`] with the call that reads the rest, and the
/// kept and probation habits.
pub fn preview(conn: &rusqlite::Connection, project: &ProjectId) -> crate::Result<String> {
    let mut out = String::new();
    for (path, name) in [(wire::RULES, "Rules"), (wire::NOTES, "Notes")] {
        let Some((revision, text, ..)) = current(conn, project, path)? else {
            continue;
        };
        let text = text.trim();
        if text.is_empty() {
            continue;
        }
        out.push_str(&format!("{name} ({path}, revision {revision}):\n"));
        if text.chars().count() > PREVIEW_CHARS {
            out.extend(text.chars().take(PREVIEW_CHARS));
            out.push_str(&format!(
                "\n… cut: project_memory read path={path} for the rest.\n"
            ));
        } else {
            out.push_str(text);
            out.push('\n');
        }
    }
    let habits: Vec<Habit> = habits(conn, project)?
        .into_iter()
        .filter(|h| matches!(h.state, HabitState::Kept | HabitState::Probation))
        .collect();
    if !habits.is_empty() {
        out.push_str("Habits (proposed, not yet rules):\n");
        for habit in habits.iter().take(PREVIEW_HABITS) {
            let word = if habit.state == HabitState::Kept {
                "kept"
            } else {
                "on probation"
            };
            out.push_str(&format!("- {} ({word})\n", habit.text.trim()));
        }
        if habits.len() > PREVIEW_HABITS {
            out.push_str(&format!(
                "- and {} more: project_memory list.\n",
                habits.len() - PREVIEW_HABITS
            ));
        }
    }
    Ok(if out.is_empty() {
        "Memory: empty so far. Keep what the project should remember with project_memory.\n".to_owned()
    } else {
        format!("Memory (project_memory):\n{out}")
    })
}

// Changing

/// Habits on probation untouched for [`wire::STALE`] are pruned. Returns how many.
fn prune(tx: &rusqlite::Transaction<'_>, project: &ProjectId, now: Millis) -> crate::Result<usize> {
    Ok(tx.execute(
        "UPDATE memory_habits SET state = 'pruned', updated = ?2
          WHERE project = ?1 AND state = 'probation' AND updated < ?3",
        params![project.as_str(), now, now - wire::STALE],
    )?)
}

fn bump(tx: &rusqlite::Transaction<'_>, project: &ProjectId) -> crate::Result<()> {
    tx.execute(
        "INSERT INTO memory_changes (project, revision) VALUES (?1, 1)
         ON CONFLICT (project) DO UPDATE SET revision = revision + 1",
        [project.as_str()],
    )?;
    Ok(())
}

/// Prunes stale habits now, outside any change: a listing does it so what it shows is current.
pub fn prune_now(core: &Core, project: &ProjectId, now: Millis) -> crate::Result<()> {
    let tx = core.conn().unchecked_transaction()?;
    if prune(&tx, project, now)? > 0 {
        bump(&tx, project)?;
        tx.commit()?;
    }
    Ok(())
}

/// Rows written in a revision's transaction.
type Rows = Box<dyn FnOnce(&rusqlite::Transaction<'_>) -> crate::Result<()>>;

/// A file write about to happen: its new text, and the rows that go with it.
struct Pending {
    path: String,
    text: String,
    note: String,
    /// Run in the revision's transaction.
    with: Option<Rows>,
}

/// `text` with its open requests still in it, or the refusal naming the first it drops.
fn keeps_requests(
    conn: &rusqlite::Connection,
    project: &ProjectId,
    actor: Actor,
    old: &str,
    new: &str,
) -> Result<(), Refused> {
    for request in requests(conn, project)?.into_iter().filter(|r| r.open) {
        if wire::names_request(old, request.id) && !wire::names_request(new, request.id) {
            let id = request.id;
            let message = if actor == Actor::User {
                format!("This change drops the open request R-{id}. Close it first, then edit the notes.")
            } else {
                format!(
                    "This change drops the user's open request R-{id} from {}. Only the user closes a \
                     request; keep its line.",
                    wire::NOTES
                )
            };
            return Err(Refused::new(ErrorCode::Forbidden, message));
        }
    }
    Ok(())
}

/// `text` with `line` added at the end of the section under `heading`, which is made at the end
/// when missing.
fn add_to_section(text: &str, heading: &str, line: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let Some(at) = lines.iter().position(|l| l.trim() == heading) else {
        let mut out = text.trim_end().to_owned();
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(heading);
        out.push('\n');
        out.push_str(line);
        out.push('\n');
        return out;
    };
    // After the heading's last list line, or right under the heading.
    let mut end = at + 1;
    for (n, l) in lines.iter().enumerate().skip(at + 1) {
        if l.trim_start().starts_with("- ") {
            end = n + 1;
        } else if !l.trim().is_empty() {
            break;
        }
    }
    let mut out: Vec<&str> = lines[..end].to_vec();
    out.push(line);
    out.extend(&lines[end..]);
    let mut out = out.join("\n");
    out.push('\n');
    out
}

/// `text` without its list lines naming request `id`.
fn drop_request(text: &str, id: u32) -> String {
    let mut out: String = text
        .lines()
        .filter(|l| !(l.trim_start().starts_with("- ") && wire::names_request(l, id)))
        .collect::<Vec<_>>()
        .join("\n");
    out.push('\n');
    out
}

fn request_line(id: u32, text: &str) -> String {
    format!("- R-{id}: {}", text.trim().replace('\n', " "))
}

fn item_text(what: &str, text: &str) -> Result<String, Refused> {
    let text = text.trim();
    if text.is_empty() || text.len() > wire::MAX_ITEM {
        return Err(Refused::bad(format!(
            "A {what} is 1 to {} bytes of text.",
            wire::MAX_ITEM
        )));
    }
    Ok(text.to_owned())
}

/// Applies `change` to `signed.project`'s memory, under the core's lock. A request id seen before
/// gets its first outcome back and changes nothing.
pub fn apply(core: &Core, signed: &Signed<'_>, change: Change) -> Result<Outcome, Refused> {
    let conn = core.conn();
    let kept: Option<String> = conn
        .query_row(
            "SELECT outcome FROM memory_receipts WHERE request = ?1",
            [signed.request],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(kept) = kept {
        return serde_json::from_str(&kept).map_err(|e| crate::Error::from(e).into());
    }
    let project = signed.project;
    let orchestrating = matches!(signed.actor, Actor::User | Actor::Pm | Actor::Captain);
    match change {
        Change::Append { path, text, expected } => {
            let (revision, old) = file_for(core, signed, &path, expected)?;
            if text.trim().is_empty() {
                return Err(Refused::bad("`text` is empty."));
            }
            let mut new = old.clone();
            if !new.is_empty() && !new.ends_with('\n') {
                new.push('\n');
            }
            new.push_str(&text);
            if !new.ends_with('\n') {
                new.push('\n');
            }
            write_file(
                core,
                signed,
                revision,
                &old,
                Pending {
                    path,
                    text: new,
                    note: "append".into(),
                    with: None,
                },
            )
        }
        Change::Edit {
            path,
            old: find,
            new: replace,
            expected,
        } => {
            let (revision, old) = file_for(core, signed, &path, Some(expected))?;
            if find.is_empty() {
                return Err(Refused::bad("`old` is empty."));
            }
            match old.matches(&find).count() {
                1 => {}
                0 => {
                    return Err(Refused::bad(format!(
                        "`old` isn't in `{path}` at revision {revision}."
                    )));
                }
                n => {
                    return Err(Refused::bad(format!(
                        "`old` is in `{path}` {n} times; give more of it so it is found once."
                    )));
                }
            }
            let new = old.replacen(&find, &replace, 1);
            write_file(
                core,
                signed,
                revision,
                &old,
                Pending {
                    path,
                    text: new,
                    note: "edit".into(),
                    with: None,
                },
            )
        }
        Change::Write { path, text, expected } => {
            let (revision, old) = file_for(core, signed, &path, Some(expected))?;
            write_file(
                core,
                signed,
                revision,
                &old,
                Pending {
                    path,
                    text,
                    note: "write".into(),
                    with: None,
                },
            )
        }
        Change::Revert {
            path,
            revision: to,
            expected,
        } => {
            let (revision, old) = file_for(core, signed, &path, Some(expected))?;
            let (_, text) = read(conn, project, &path, Some(to))?;
            let note = format!("revert to {to}");
            write_file(
                core,
                signed,
                revision,
                &old,
                Pending {
                    path,
                    text,
                    note,
                    with: None,
                },
            )
        }
        Change::EditHabit {
            habit,
            expected_text,
            text,
        } => {
            if signed.actor != Actor::User {
                return Err(Refused::new(
                    ErrorCode::Forbidden,
                    "Only a person can edit a kept habit.",
                ));
            }
            let text = item_text("habit", &text)?;
            let tx = conn.unchecked_transaction()?;
            let changed = tx.execute(
                "UPDATE memory_habits SET text = ?3, updated = ?4, actor = 'user', thread = NULL
                 WHERE project = ?1 AND id = ?2 AND state = 'kept' AND text = ?5
                 AND NOT EXISTS (SELECT 1 FROM memory_habits
                     WHERE project = ?1 AND id != ?2 AND state IN ('probation', 'kept') AND text = ?3)",
                params![project.as_str(), habit, text, signed.now, expected_text],
            )?;
            if changed == 0 {
                return Err(Refused::new(
                    ErrorCode::Conflict,
                    "This habit changed or matches another habit. Review the list and try again.",
                ));
            }
            let outcome = Outcome::Habit {
                habit,
                state: HabitState::Kept,
            };
            finish(&tx, signed, &outcome)?;
            tx.commit()?;
            Ok(outcome)
        }
        Change::ProposeHabit { text } => {
            let text = item_text("habit", &text)?;
            let tx = conn.unchecked_transaction()?;
            prune(&tx, project, signed.now)?;
            let same: Option<(i64, String)> = tx
                .query_row(
                    "SELECT id, state FROM memory_habits WHERE project = ?1 AND text = ?2 AND state IN ('probation', 'kept')",
                    params![project.as_str(), text],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            let outcome = match same {
                Some((id, state)) => Outcome::Habit {
                    habit: u32::try_from(id).unwrap_or_default(),
                    state: habit_state(&state),
                },
                None => {
                    let waiting: i64 = tx.query_row(
                        "SELECT count(*) FROM memory_habits WHERE project = ?1 AND state = 'probation'",
                        [project.as_str()],
                        |r| r.get(0),
                    )?;
                    if waiting as usize >= wire::MAX_PROBATION {
                        return Err(Refused::new(
                            ErrorCode::Conflict,
                            format!(
                                "{} habits already wait on probation; the user keeps, dismisses or promotes them first.",
                                wire::MAX_PROBATION
                            ),
                        ));
                    }
                    let id: i64 = tx.query_row(
                        "SELECT coalesce(max(id), 0) + 1 FROM memory_habits WHERE project = ?1",
                        [project.as_str()],
                        |r| r.get(0),
                    )?;
                    tx.execute(
                        "INSERT INTO memory_habits (project, id, text, state, actor, thread, at, updated)
                         VALUES (?1, ?2, ?3, 'probation', ?4, ?5, ?6, ?6)",
                        params![
                            project.as_str(),
                            id,
                            text,
                            signed.actor.as_str(),
                            signed.thread.map(ThreadId::as_str),
                            signed.now
                        ],
                    )?;
                    Outcome::Habit {
                        habit: u32::try_from(id).unwrap_or_default(),
                        state: HabitState::Probation,
                    }
                }
            };
            finish(&tx, signed, &outcome)?;
            tx.commit()?;
            Ok(outcome)
        }
        Change::Habit { habit, action } => {
            let found = habits(conn, project)?.into_iter().find(|h| h.id == habit);
            let Some(found) = found else {
                return Err(Refused::new(
                    ErrorCode::NotFound,
                    format!("There is no habit {habit}."),
                ));
            };
            let open = matches!(found.state, HabitState::Probation | HabitState::Kept);
            if !open {
                return Err(Refused::new(
                    ErrorCode::Conflict,
                    format!("Habit {habit} is {} already.", habit_word(found.state)),
                ));
            }
            let state = match action {
                HabitAction::Keep if !orchestrating => {
                    return Err(Refused::new(
                        ErrorCode::Forbidden,
                        "Only the orchestrator or the user keeps a habit.",
                    ));
                }
                HabitAction::Dismiss if !orchestrating => {
                    return Err(Refused::new(
                        ErrorCode::Forbidden,
                        "Only the orchestrator or the user dismisses a habit.",
                    ));
                }
                HabitAction::Promote if signed.actor != Actor::User => {
                    return Err(Refused::new(
                        ErrorCode::Forbidden,
                        "Only the user promotes a habit into the rules.",
                    ));
                }
                HabitAction::Keep => HabitState::Kept,
                HabitAction::Dismiss => HabitState::Dismissed,
                HabitAction::Promote => HabitState::Promoted,
            };
            let mark = {
                let project = project.clone();
                let now = signed.now;
                move |tx: &rusqlite::Transaction<'_>| -> crate::Result<()> {
                    tx.execute(
                        "UPDATE memory_habits SET state = ?3, updated = ?4 WHERE project = ?1 AND id = ?2",
                        params![project.as_str(), habit as i64, habit_word(state), now],
                    )?;
                    Ok(())
                }
            };
            let outcome = Outcome::Habit { habit, state };
            if state == HabitState::Promoted {
                let (revision, old) = file_for(core, signed, wire::RULES, None)?;
                let text = add_to_section(&old, wire::HABITS_HEADING, &format!("- {}", found.text.trim()));
                let pending = Pending {
                    path: wire::RULES.into(),
                    text,
                    note: format!("promote habit {habit}"),
                    with: Some(Box::new(mark)),
                };
                write_file_as(core, signed, revision, &old, pending, outcome.clone())?;
                return Ok(outcome);
            }
            let tx = conn.unchecked_transaction()?;
            mark(&tx)?;
            finish(&tx, signed, &outcome)?;
            tx.commit()?;
            Ok(outcome)
        }
        Change::OpenRequest { text } => {
            if !orchestrating {
                return Err(Refused::new(
                    ErrorCode::Forbidden,
                    "Only the orchestrator records the user's requests.",
                ));
            }
            let text = item_text("request", &text)?;
            let id: i64 = conn.query_row(
                "SELECT coalesce(max(id), 0) + 1 FROM memory_requests WHERE project = ?1",
                [project.as_str()],
                |r| r.get(0),
            )?;
            let id = u32::try_from(id).unwrap_or_default();
            let system = Signed {
                actor: Actor::System,
                ..signed.clone()
            };
            let (revision, old) = file_for(core, &system, wire::NOTES, None)?;
            let new = add_to_section(&old, wire::REQUESTS_HEADING, &request_line(id, &text));
            let insert = {
                let project = project.clone();
                let now = signed.now;
                move |tx: &rusqlite::Transaction<'_>| -> crate::Result<()> {
                    tx.execute(
                        "INSERT INTO memory_requests (project, id, text, open, at) VALUES (?1, ?2, ?3, 1, ?4)",
                        params![project.as_str(), id as i64, text, now],
                    )?;
                    Ok(())
                }
            };
            let outcome = Outcome::Request {
                request: id,
                open: true,
            };
            let pending = Pending {
                path: wire::NOTES.into(),
                text: new,
                note: format!("open R-{id}"),
                with: Some(Box::new(insert)),
            };
            write_file_as(core, &system, revision, &old, pending, outcome.clone())?;
            Ok(outcome)
        }
        Change::SetRequest { request, open } => {
            if signed.actor != Actor::User {
                return Err(Refused::new(
                    ErrorCode::Forbidden,
                    "Only the user closes or reopens a request, from the swarm's Memory.",
                ));
            }
            let Some(found) = requests(conn, project)?.into_iter().find(|r| r.id == request) else {
                return Err(Refused::new(
                    ErrorCode::NotFound,
                    format!("There is no request R-{request}."),
                ));
            };
            let outcome = Outcome::Request { request, open };
            if found.open == open {
                return Ok(outcome);
            }
            let system = Signed {
                actor: Actor::System,
                ..signed.clone()
            };
            let (revision, old) = file_for(core, &system, wire::NOTES, None)?;
            let new = if open {
                add_to_section(&old, wire::REQUESTS_HEADING, &request_line(request, &found.text))
            } else {
                drop_request(&old, request)
            };
            let set = {
                let project = project.clone();
                move |tx: &rusqlite::Transaction<'_>| -> crate::Result<()> {
                    tx.execute(
                        "UPDATE memory_requests SET open = ?3 WHERE project = ?1 AND id = ?2",
                        params![project.as_str(), request as i64, open as i64],
                    )?;
                    Ok(())
                }
            };
            let pending = Pending {
                path: wire::NOTES.into(),
                text: new,
                note: format!("{} R-{request}", if open { "reopen" } else { "close" }),
                with: Some(Box::new(set)),
            };
            write_file_as(core, &system, revision, &old, pending, outcome.clone())?;
            Ok(outcome)
        }
    }
}

// Dreaming (H8)
/// Makes `path` what it was at revision `to` (empty for 0: a file that didn't exist then), from
/// `expected`, as a new revision noted `note`: a dream's revert. A request id seen before gets its
/// first outcome back.
pub fn put_back(
    core: &Core,
    signed: &Signed<'_>,
    path: &str,
    to: u64,
    expected: u64,
    note: String,
) -> Result<Outcome, Refused> {
    let conn = core.conn();
    let kept: Option<String> = conn
        .query_row(
            "SELECT outcome FROM memory_receipts WHERE request = ?1",
            [signed.request],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(kept) = kept {
        return serde_json::from_str(&kept).map_err(|e| crate::Error::from(e).into());
    }
    let (revision, old) = file_for(core, signed, path, Some(expected))?;
    let text = if to == 0 {
        String::new()
    } else {
        read(conn, signed.project, path, Some(to))?.1
    };
    write_file(
        core,
        signed,
        revision,
        &old,
        Pending {
            path: path.to_owned(),
            text,
            note,
            with: None,
        },
    )
}

/// `path`'s current revision and text, once `signed` may write it and `expected` (if given) still
/// holds.
fn file_for(
    core: &Core,
    signed: &Signed<'_>,
    path: &str,
    expected: Option<u64>,
) -> Result<(u64, String), Refused> {
    let section = wire::check_path(path).map_err(Refused::bad)?;
    // Hub finish (H11): a bootstrap (the commander) seeds the rules of a project that has none
    // yet, at revision 1; from then on they are the user's alone.
    let seeding = signed.actor == Actor::System
        && expected == Some(0)
        && current(core.conn(), signed.project, path)?.is_none();
    if section == wire::Section::Rules && signed.actor != Actor::User && !seeding {
        return Err(Refused::new(
            ErrorCode::Forbidden,
            format!(
                "{} holds the user's rules, and only the user changes it. Propose a habit \
                 (propose_habit) and the user may promote it into the rules.",
                wire::RULES
            ),
        ));
    }
    let now = current(core.conn(), signed.project, path)?;
    let (revision, text, actor) = now.map_or((0, String::new(), None), |(n, text, actor, _)| {
        (n, text, Some(actor))
    });
    if let Some(expected) = expected
        && expected != revision
    {
        let by = actor.map(|a| format!(", by {}", a.as_str())).unwrap_or_default();
        return Err(Refused::new(
            ErrorCode::Conflict,
            format!(
                "`{path}` is at revision {revision}{by}, not {expected}: it changed since you read it. \
                 Read it again, then retry with expected_revision {revision}."
            ),
        ));
    }
    Ok((revision, text))
}

fn write_file(
    core: &Core,
    signed: &Signed<'_>,
    revision: u64,
    old: &str,
    pending: Pending,
) -> Result<Outcome, Refused> {
    let outcome = Outcome::Written {
        path: pending.path.clone(),
        revision: revision + 1,
    };
    let unchanged = revision > 0 && pending.text == old && pending.with.is_none();
    if unchanged {
        return Ok(Outcome::Written {
            path: pending.path,
            revision,
        });
    }
    write_file_as(core, signed, revision, old, pending, outcome.clone())?;
    Ok(outcome)
}

/// Writes `pending` as revision `revision + 1`: the checks, the file on disk, then the row (with
/// `pending.with` and the receipt) in one transaction.
fn write_file_as(
    core: &Core,
    signed: &Signed<'_>,
    revision: u64,
    old: &str,
    pending: Pending,
    outcome: Outcome,
) -> Result<(), Refused> {
    let conn = core.conn();
    let project = signed.project;
    if pending.text.len() > wire::MAX_FILE {
        return Err(Refused::bad(format!(
            "`{}` would be {} bytes; a memory file is at most {}. Split it across facts/ or topics/.",
            pending.path,
            pending.text.len(),
            wire::MAX_FILE
        )));
    }
    if revision == 0 {
        let count: i64 = conn.query_row(
            "SELECT count(DISTINCT path) FROM memory_revisions WHERE project = ?1",
            [project.as_str()],
            |r| r.get(0),
        )?;
        if count as usize >= wire::MAX_FILES {
            return Err(Refused::bad(format!(
                "This project's memory holds {} files already, the most it may.",
                wire::MAX_FILES
            )));
        }
    }
    if pending.path == wire::NOTES && signed.actor != Actor::System {
        keeps_requests(conn, project, signed.actor, old, &pending.text)?;
    }
    let crash = {
        let mut seam = CRASH_AFTER_RENAME.lock().unwrap_or_else(PoisonError::into_inner);
        let hit = seam
            .as_ref()
            .is_some_and(|(p, path)| p == project && *path == pending.path);
        if hit {
            seam.take();
        }
        hit
    };
    if let Err(error) = disk::write(core.dir(), project, &pending.path, &pending.text, crash) {
        if crash {
            return Err(Refused::new(ErrorCode::Internal, error.to_string()));
        }
        // Whatever reached the disk is put back to the committed revision.
        restore(core, project, &pending.path, old, revision);
        return Err(match error {
            disk::DiskError::Symlink(at) => {
                tracing::warn!(at = %at.display(), "refused to write memory through a symbolic link");
                Refused::new(
                    ErrorCode::Forbidden,
                    format!(
                        "FTLL refused to write `{}`: its place in the memory folder is a symbolic link.",
                        pending.path
                    ),
                )
            }
            disk::DiskError::Io(error) => Refused::new(
                ErrorCode::Internal,
                format!("FTLL could not write `{}`: {error}", pending.path),
            ),
        });
    }
    let committed = (|| -> crate::Result<()> {
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO memory_revisions (project, path, revision, actor, thread, note, text, at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                project.as_str(),
                pending.path,
                (revision + 1) as i64,
                signed.actor.as_str(),
                signed.thread.map(ThreadId::as_str),
                pending.note,
                pending.text,
                signed.now
            ],
        )?;
        tx.execute(
            "DELETE FROM memory_revisions WHERE project = ?1 AND path = ?2 AND revision <= ?3",
            params![
                project.as_str(),
                pending.path,
                (revision + 1) as i64 - KEPT_REVISIONS
            ],
        )?;
        if let Some(with) = pending.with {
            with(&tx)?;
        }
        finish(&tx, signed, &outcome)?;
        tx.commit()?;
        Ok(())
    })();
    if let Err(error) = committed {
        restore(core, project, &pending.path, old, revision);
        return Err(error.into());
    }
    Ok(())
}

/// The receipt, stale habits and the change counter, in a change's transaction.
fn finish(tx: &rusqlite::Transaction<'_>, signed: &Signed<'_>, outcome: &Outcome) -> crate::Result<()> {
    tx.execute(
        "INSERT INTO memory_receipts (request, outcome, at) VALUES (?1, ?2, ?3)",
        params![signed.request, serde_json::to_string(outcome)?, signed.now],
    )?;
    tx.execute(
        "DELETE FROM memory_receipts WHERE at < ?1",
        [signed.now - KEEP_RECEIPTS],
    )?;
    prune(tx, signed.project, signed.now)?;
    bump(tx, signed.project)
}

/// Puts `path` back on disk as its committed revision after a write that didn't commit.
fn restore(core: &Core, project: &ProjectId, path: &str, old: &str, revision: u64) {
    if revision == 0 {
        let _ = std::fs::remove_file(disk::root(core.dir(), project).join(path));
    } else if let Err(error) = disk::write(core.dir(), project, path, old, false) {
        tracing::warn!(%project, path, %error, "could not put a memory file back; the next start does");
    }
}

/// Puts every memory file on disk back to its committed revision, removes files no revision
/// committed, and sweeps temp files: what a crash between a file's rename and its row left. Run
/// as the commander opens.
pub fn reconcile(core: &Core) -> crate::Result<()> {
    let projects: Vec<String> = {
        let mut statement = core
            .conn()
            .prepare("SELECT DISTINCT project FROM memory_revisions ORDER BY project")?;
        let rows = statement.query_map([], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    let projects: Vec<ProjectId> = projects.into_iter().map(ProjectId).collect();
    for project in &projects {
        let files = files(core.conn(), project)?;
        for file in &files {
            let Some((revision, text, ..)) = current(core.conn(), project, &file.path)? else {
                continue;
            };
            if disk::read(core.dir(), project, &file.path).as_deref() == Some(text.as_str()) {
                continue;
            }
            tracing::info!(%project, path = file.path, revision, "putting a memory file back to its revision");
            if let Err(error) = disk::write(core.dir(), project, &file.path, &text, false) {
                tracing::warn!(%project, path = file.path, %error, "could not put a memory file back");
            }
        }
        let known: Vec<&str> = files.iter().map(|f| f.path.as_str()).collect();
        disk::sweep(&disk::root(core.dir(), project), &known);
    }
    // Projects whose first write never committed have a folder and no rows.
    let committed: Vec<std::path::PathBuf> = projects.iter().map(|p| disk::root(core.dir(), p)).collect();
    for root in disk::roots(core.dir()) {
        if !committed.contains(&root) {
            disk::sweep(&root, &[]);
        }
    }
    Ok(())
}
