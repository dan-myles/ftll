//! A swarm's artifacts on the commander (unit H5, `docs/COMMANDER.md` §3.3). The shapes and rules
//! clients and agents see are in [`ftll_protocol::hub::artifact`].
//!
//! - **Bodies are blobs.** A version's body is a file in the commander's content-addressed blob
//!   store, put there before its row commits ([`prepare`] runs off the core's lock); a crash
//!   between leaves an unnamed blob, never a row naming a missing one. Uploads come from the
//!   caller's satellite on a blob lane (`artifact.blob`) before the tool call that names them.
//! - **SQLite is the truth.** Artifacts, versions and comments are rows; a version is never
//!   changed or removed, so every version stays readable.
//! - **One writer at a time.** Every change runs under the core's lock ([`apply`]): the next
//!   version number, the comment ids and the limits are read and written in one step.
//! - **A request id changes artifacts once.** A change's request id is kept with what it did
//!   (`artifact_receipts`) in the transaction that made it; the same id again gets that outcome.
//!   Publishing the same body, kind and title as the newest version makes no new version, so a
//!   retry under a new id doesn't either.
//! - **Anchors are quotes.** A comment on a passage keeps its quote; each read finds it in the
//!   version read ([`ftll_protocol::hub::artifact::locate`]) or marks it outdated.
//! - **The user in the loop.** A version another thread publishes, and every comment the user
//!   makes, become inbox events for the swarm's lead thread. An agent's comment `for_user` waits in
//!   the decision queue ([`queue_entries`], [`queue_answer`]) until the user answers or resolves
//!   it.
//!
//! [`tool`] is the `project_artifact` tool and the client's `artifact.*` commands; [`page`] the
//! HTML preview and the signed browser links.

// H1: the Artifact Studio's store.
pub mod kv;
pub mod page;
pub mod share;
pub mod tool;

use ftll_protocol::hub::InboxKind;
use ftll_protocol::hub::artifact::{
    self as wire, Anchor, Artifact, Comment, Kind, Reference, Summary, Version,
};
use ftll_protocol::hub::memory::Actor;
use ftll_protocol::lane::BlobId;
use ftll_protocol::queue::{Answer, Entry, Kind as EntryKind};
use ftll_protocol::{ErrorCode, MachineId, Millis, ProjectId, RpcError, ThreadId};
use ftll_store::Subject;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::blobs::Blobs;
use crate::core::Core;

/// Artifacts' tables. A step on main never changes.
pub const ARTIFACT: Subject = Subject {
    name: "artifact",
    steps: &[
        // 1: each artifact as it is now; every version, naming its body's blob; every comment
        // and reply, with its anchor; what each request id did; and a counter per project that
        // moves with every change, for clients to know when to read again.
        "
    CREATE TABLE artifacts (
        project TEXT NOT NULL,
        slug TEXT NOT NULL,
        title TEXT NOT NULL,
        kind TEXT NOT NULL,
        tags TEXT NOT NULL DEFAULT '[]',
        pinned INTEGER NOT NULL DEFAULT 0,
        archived INTEGER NOT NULL DEFAULT 0,
        latest INTEGER NOT NULL,
        created INTEGER NOT NULL,
        updated INTEGER NOT NULL,
        PRIMARY KEY (project, slug)
    );
    CREATE TABLE artifact_versions (
        project TEXT NOT NULL,
        slug TEXT NOT NULL,
        version INTEGER NOT NULL,
        title TEXT NOT NULL,
        kind TEXT NOT NULL,
        blob TEXT NOT NULL,
        size INTEGER NOT NULL,
        mime TEXT NOT NULL,
        note TEXT NOT NULL,
        actor TEXT NOT NULL,
        thread TEXT,
        machine TEXT,
        reference TEXT,
        at INTEGER NOT NULL,
        PRIMARY KEY (project, slug, version)
    );
    CREATE TABLE artifact_comments (
        project TEXT NOT NULL,
        id INTEGER NOT NULL,
        slug TEXT NOT NULL,
        parent INTEGER,
        version INTEGER NOT NULL,
        anchor TEXT NOT NULL,
        text TEXT NOT NULL,
        actor TEXT NOT NULL,
        thread TEXT,
        for_user INTEGER NOT NULL DEFAULT 0,
        resolved INTEGER NOT NULL DEFAULT 0,
        at INTEGER NOT NULL,
        PRIMARY KEY (project, id)
    );
    CREATE INDEX artifact_comments_by_slug ON artifact_comments (project, slug, id);
    CREATE INDEX artifact_comments_for_user ON artifact_comments (for_user, resolved) WHERE for_user = 1;
    CREATE TABLE artifact_receipts (
        request TEXT PRIMARY KEY,
        outcome TEXT NOT NULL,
        at INTEGER NOT NULL
    );
    CREATE INDEX artifact_receipts_by_age ON artifact_receipts (at);
    CREATE TABLE artifact_changes (project TEXT PRIMARY KEY, revision INTEGER NOT NULL);
    ",
        // 2 (H1): each artifact's key-value store, which its interactive HTML reads and writes
        // through the Artifact Studio, and a counter per artifact that moves with each write.
        "
    CREATE TABLE artifact_kv (
        project TEXT NOT NULL,
        slug TEXT NOT NULL,
        key TEXT NOT NULL,
        value TEXT NOT NULL,
        at INTEGER NOT NULL,
        PRIMARY KEY (project, slug, key)
    );
    CREATE TABLE artifact_kv_changes (
        project TEXT NOT NULL,
        slug TEXT NOT NULL,
        revision INTEGER NOT NULL,
        PRIMARY KEY (project, slug)
    );
    ",
    ],
    legacy: &[],
};

/// How long a request id's outcome is kept: far longer than any resend.
const KEEP_RECEIPTS: Millis = 7 * 24 * 60 * 60 * 1000;
/// The most characters of a comment an inbox event or the queue quotes.
const QUOTE: usize = 200;

/// Why a change or read was refused, as the agent or the client reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    pub code: ErrorCode,
    pub message: String,
}

impl Refused {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn bad(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::BadRequest, message)
    }

    fn missing(slug: &str) -> Self {
        Self::new(ErrorCode::NotFound, format!("There is no artifact `{slug}`."))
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

impl From<serde_json::Error> for Refused {
    fn from(error: serde_json::Error) -> Self {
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
    pub machine: Option<&'a MachineId>,
    pub request: &'a str,
    pub now: Millis,
}

/// A version's body, checked and in the blob store, ready to publish.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Body {
    pub slug: String,
    pub title: Option<String>,
    pub kind: Kind,
    pub blob: BlobId,
    pub size: u64,
    pub mime: String,
    pub note: String,
    pub tags: Option<Vec<String>>,
    pub reference: Option<Reference>,
}

/// One change to a project's artifacts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    Publish(Body),
    Pin {
        slug: String,
        pinned: bool,
    },
    Archive {
        slug: String,
        archived: bool,
    },
    Tag {
        slug: String,
        tags: Vec<String>,
    },
    Comment {
        slug: String,
        version: Option<u64>,
        anchor: Anchor,
        text: String,
        parent: Option<u64>,
        for_user: bool,
    },
    Resolve {
        slug: String,
        comment: u64,
        resolved: bool,
    },
}

impl Change {
    fn slug(&self) -> &str {
        match self {
            Change::Publish(body) => &body.slug,
            Change::Pin { slug, .. }
            | Change::Archive { slug, .. }
            | Change::Tag { slug, .. }
            | Change::Comment { slug, .. }
            | Change::Resolve { slug, .. } => slug,
        }
    }
}

/// What a change did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "did", rename_all = "snake_case")]
pub enum Outcome {
    /// `slug` is at `version`; `unchanged` when the body, kind and title were its newest
    /// version's already.
    Published {
        slug: String,
        version: u64,
        #[serde(default)]
        unchanged: bool,
    },
    Changed {
        slug: String,
    },
    Commented {
        slug: String,
        comment: u64,
    },
}

// What a body may be

/// What publishing `bytes` as `kind` needs: its media type, or why it can't be that kind.
pub fn check_body(kind: Kind, bytes: &[u8]) -> Result<String, Refused> {
    let size = bytes.len() as u64;
    if size > kind.max_size() {
        return Err(Refused::bad(format!(
            "The body is {size} bytes; a {} artifact is at most {} bytes.",
            kind.name(),
            kind.max_size()
        )));
    }
    if kind == Kind::Image {
        return wire::image_mime(bytes)
            .map(str::to_owned)
            .ok_or_else(|| Refused::bad("That file isn't a PNG, JPEG, GIF or WebP image."));
    }
    let text = std::str::from_utf8(bytes).map_err(|_| {
        Refused::bad(format!(
            "A {} artifact is UTF-8 text, and this isn't.",
            kind.name()
        ))
    })?;
    if text.trim().is_empty() && !matches!(kind, Kind::CodeRef | Kind::FileRef) {
        return Err(Refused::bad("The body is empty."));
    }
    Ok(match kind {
        Kind::Markdown => "text/markdown",
        Kind::Json => {
            serde_json::from_str::<serde_json::Value>(text)
                .map_err(|error| Refused::bad(format!("The body isn't JSON: {error}.")))?;
            "application/json"
        }
        Kind::Html => {
            // The visuals' sanitizer: what it refuses would never render or open.
            ftll_visual::sanitize(text)
                .map_err(|why| Refused::bad(format!("The HTML can't be shown: {why}.")))?;
            "text/html"
        }
        Kind::CodeRef | Kind::FileRef => "application/json",
        Kind::Image => unreachable!("handled above"),
    }
    .to_owned())
}

/// `title` trimmed and checked, when given.
fn check_title(title: Option<&str>) -> Result<Option<String>, Refused> {
    let Some(title) = title.map(str::trim) else {
        return Ok(None);
    };
    if title.is_empty() || title.chars().count() > wire::MAX_TITLE || title.contains(['\n', '\r']) {
        return Err(Refused::bad(format!(
            "A title is one line of 1 to {} characters.",
            wire::MAX_TITLE
        )));
    }
    Ok(Some(title.to_owned()))
}

/// Checks `bytes` as `kind` and stores them as a blob: the part of a publish that runs off the
/// core's lock. Blocking.
pub fn prepare(blobs: &Blobs, kind: Kind, bytes: &[u8]) -> Result<(BlobId, u64, String), Refused> {
    let mime = check_body(kind, bytes)?;
    let blob = blobs.store(bytes).map_err(|error| {
        Refused::new(
            ErrorCode::Internal,
            format!("FTLL could not store the body: {error}"),
        )
    })?;
    Ok((blob, bytes.len() as u64, mime))
}

// Reading

fn actor(text: &str) -> Actor {
    Actor::parse(text).unwrap_or(Actor::System)
}

fn kind(text: &str) -> Kind {
    Kind::parse(text).unwrap_or(Kind::Markdown)
}

fn count(n: i64) -> u32 {
    u32::try_from(n.max(0)).unwrap_or(u32::MAX)
}

const ARTIFACT_COLUMNS: &str =
    "a.slug, a.title, a.kind, a.tags, a.pinned, a.archived, a.latest, a.created, a.updated,
    v.size, v.actor, v.thread,
    (SELECT count(*) FROM artifact_comments c
      WHERE c.project = a.project AND c.slug = a.slug AND c.parent IS NULL AND c.resolved = 0)";

fn artifact_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Artifact> {
    Ok(Artifact {
        slug: r.get(0)?,
        title: r.get(1)?,
        kind: kind(&r.get::<_, String>(2)?),
        tags: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or_default(),
        pinned: r.get(4)?,
        archived: r.get(5)?,
        version: u64::try_from(r.get::<_, i64>(6)?).unwrap_or_default(),
        created: r.get(7)?,
        updated: r.get(8)?,
        size: u64::try_from(r.get::<_, i64>(9)?).unwrap_or_default(),
        actor: actor(&r.get::<_, String>(10)?),
        thread: r.get::<_, Option<String>>(11)?.map(ThreadId),
        open_comments: count(r.get(12)?),
    })
}

/// `project`'s artifacts, archived ones or the rest: pinned first, then the latest changed.
pub fn list(
    conn: &rusqlite::Connection,
    project: &ProjectId,
    archived: bool,
) -> crate::Result<Vec<Artifact>> {
    let mut statement = conn.prepare(&format!(
        "SELECT {ARTIFACT_COLUMNS} FROM artifacts a
           JOIN artifact_versions v ON v.project = a.project AND v.slug = a.slug AND v.version = a.latest
          WHERE a.project = ?1 AND a.archived = ?2
          ORDER BY a.pinned DESC, a.updated DESC, a.slug"
    ))?;
    let rows = statement.query_map(params![project.as_str(), archived], artifact_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// One artifact as it is now.
pub fn artifact(
    conn: &rusqlite::Connection,
    project: &ProjectId,
    slug: &str,
) -> crate::Result<Option<Artifact>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {ARTIFACT_COLUMNS} FROM artifacts a
                   JOIN artifact_versions v ON v.project = a.project AND v.slug = a.slug AND v.version = a.latest
                  WHERE a.project = ?1 AND a.slug = ?2"
            ),
            params![project.as_str(), slug],
            artifact_row,
        )
        .optional()?)
}

const VERSION_COLUMNS: &str =
    "version, title, kind, blob, size, mime, note, actor, thread, machine, reference, at";

fn version_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Version> {
    Ok(Version {
        version: u64::try_from(r.get::<_, i64>(0)?).unwrap_or_default(),
        title: r.get(1)?,
        kind: kind(&r.get::<_, String>(2)?),
        blob: BlobId::parse(&r.get::<_, String>(3)?).ok_or_else(|| {
            rusqlite::Error::FromSqlConversionFailure(3, rusqlite::types::Type::Text, "not a blob id".into())
        })?,
        size: u64::try_from(r.get::<_, i64>(4)?).unwrap_or_default(),
        mime: r.get(5)?,
        note: r.get(6)?,
        actor: actor(&r.get::<_, String>(7)?),
        thread: r.get::<_, Option<String>>(8)?.map(ThreadId),
        machine: r.get::<_, Option<String>>(9)?.map(MachineId),
        reference: r
            .get::<_, Option<String>>(10)?
            .and_then(|json| serde_json::from_str(&json).ok()),
        at: r.get(11)?,
    })
}

/// `slug`'s `version`, or its newest.
pub fn version(
    conn: &rusqlite::Connection,
    project: &ProjectId,
    slug: &str,
    version: Option<u64>,
) -> Result<Version, Refused> {
    let found = match version {
        Some(n) => conn
            .query_row(
                &format!(
                    "SELECT {VERSION_COLUMNS} FROM artifact_versions WHERE project = ?1 AND slug = ?2 AND version = ?3"
                ),
                params![project.as_str(), slug, n as i64],
                version_row,
            )
            .optional()?,
        None => conn
            .query_row(
                &format!(
                    "SELECT {VERSION_COLUMNS} FROM artifact_versions WHERE project = ?1 AND slug = ?2
                      ORDER BY version DESC LIMIT 1"
                ),
                params![project.as_str(), slug],
                version_row,
            )
            .optional()?,
    };
    found.ok_or_else(|| match version {
        Some(n) if artifact(conn, project, slug).ok().flatten().is_some() => {
            Refused::new(ErrorCode::NotFound, format!("`{slug}` has no version {n}."))
        }
        _ => Refused::missing(slug),
    })
}

/// `slug`'s versions, newest first.
pub fn history(
    conn: &rusqlite::Connection,
    project: &ProjectId,
    slug: &str,
) -> Result<Vec<Version>, Refused> {
    if artifact(conn, project, slug)?.is_none() {
        return Err(Refused::missing(slug));
    }
    let mut statement = conn.prepare(&format!(
        "SELECT {VERSION_COLUMNS} FROM artifact_versions WHERE project = ?1 AND slug = ?2
          ORDER BY version DESC LIMIT ?3"
    ))?;
    let rows = statement.query_map(params![project.as_str(), slug, wire::HISTORY as i64], version_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn comment_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Comment> {
    Ok(Comment {
        id: u64::try_from(r.get::<_, i64>(0)?).unwrap_or_default(),
        parent: r.get::<_, Option<i64>>(1)?.and_then(|n| u64::try_from(n).ok()),
        version: u64::try_from(r.get::<_, i64>(2)?).unwrap_or_default(),
        anchor: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or(Anchor::Document),
        text: r.get(4)?,
        actor: actor(&r.get::<_, String>(5)?),
        thread: r.get::<_, Option<String>>(6)?.map(ThreadId),
        for_user: r.get(7)?,
        resolved: r.get(8)?,
        at: r.get(9)?,
        range: None,
        outdated: false,
    })
}

const COMMENT_COLUMNS: &str = "id, parent, version, anchor, text, actor, thread, for_user, resolved, at";

/// `slug`'s comments and replies, oldest first, not yet anchored to a version ([`anchor`]).
pub fn comments(conn: &rusqlite::Connection, project: &ProjectId, slug: &str) -> crate::Result<Vec<Comment>> {
    let mut statement = conn.prepare(&format!(
        "SELECT {COMMENT_COLUMNS} FROM artifact_comments WHERE project = ?1 AND slug = ?2 ORDER BY id"
    ))?;
    let rows = statement.query_map(params![project.as_str(), slug], comment_row)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// `comments` anchored to a version of `kind` whose body is `text` (`None` for one that isn't
/// text): each passage's place there, or outdated when its quote is gone.
pub fn anchor(comments: &mut [Comment], kind: Kind, text: Option<&str>) {
    for comment in comments {
        comment.range = None;
        comment.outdated = false;
        if let Anchor::Text { quote, occurrence } = &comment.anchor {
            match text.and_then(|text| wire::locate(kind, text, quote, *occurrence)) {
                Some(range) => comment.range = Some((range.start as u32, range.end as u32)),
                None => comment.outdated = true,
            }
        }
    }
}

/// Whether any artifact version's body is `blob` (S5: a render with the same bytes stays).
pub fn names_blob(conn: &rusqlite::Connection, blob: &BlobId) -> crate::Result<bool> {
    Ok(conn
        .prepare_cached("SELECT 1 FROM artifact_versions WHERE blob = ?1 LIMIT 1")?
        .exists([blob.as_str()])?)
}

/// A version's body as text, from the blob store. Blocking.
pub fn body_text(blobs: &Blobs, version: &Version) -> Result<Option<String>, Refused> {
    if !version.kind.is_text() {
        return Ok(None);
    }
    let bytes = std::fs::read(blobs.path(&version.blob)).map_err(|error| {
        Refused::new(
            ErrorCode::Internal,
            format!("FTLL could not read version {}'s body: {error}", version.version),
        )
    })?;
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| Refused::new(ErrorCode::Internal, "the body isn't UTF-8 text"))
}

/// `project`'s artifacts in brief.
pub fn summary(conn: &rusqlite::Connection, project: &ProjectId) -> crate::Result<Summary> {
    let revision: Option<i64> = conn
        .query_row(
            "SELECT revision FROM artifact_changes WHERE project = ?1",
            [project.as_str()],
            |r| r.get(0),
        )
        .optional()?;
    let (artifacts, open): (i64, i64) = conn.query_row(
        "SELECT
            (SELECT count(*) FROM artifacts WHERE project = ?1 AND archived = 0),
            (SELECT count(*) FROM artifact_comments c JOIN artifacts a ON a.project = c.project AND a.slug = c.slug
              WHERE c.project = ?1 AND c.parent IS NULL AND c.resolved = 0 AND a.archived = 0)",
        [project.as_str()],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(Summary {
        revision: u64::try_from(revision.unwrap_or_default()).unwrap_or_default(),
        artifacts: count(artifacts),
        open_comments: count(open),
        // H1
        kv: kv::project_revision(conn, project)?,
    })
}

/// The swarm's artifacts for the context block: how many, and the pinned ones by name.
pub fn preview(conn: &rusqlite::Connection, project: &ProjectId) -> crate::Result<String> {
    let all = list(conn, project, false)?;
    if all.is_empty() {
        return Ok("Artifacts: none yet.\n".into());
    }
    let pinned: Vec<String> = all
        .iter()
        .filter(|a| a.pinned)
        .take(5)
        .map(|a| format!("`{}` ({})", a.slug, a.title))
        .collect();
    let mut line = format!("Artifacts: {} (project_artifact list).", all.len());
    if !pinned.is_empty() {
        line.push_str(&format!(" Pinned: {}.", pinned.join(", ")));
    }
    line.push('\n');
    Ok(line)
}

// Changing

fn bump(tx: &rusqlite::Connection, project: &ProjectId) -> crate::Result<()> {
    tx.execute(
        "INSERT INTO artifact_changes (project, revision) VALUES (?1, 1)
         ON CONFLICT (project) DO UPDATE SET revision = revision + 1",
        [project.as_str()],
    )?;
    Ok(())
}

fn finish(
    tx: &rusqlite::Connection,
    signed: &Signed<'_>,
    outcome: &Outcome,
    changed: bool,
) -> crate::Result<()> {
    tx.execute(
        "INSERT INTO artifact_receipts (request, outcome, at) VALUES (?1, ?2, ?3)",
        params![signed.request, serde_json::to_string(outcome)?, signed.now],
    )?;
    tx.execute(
        "DELETE FROM artifact_receipts WHERE at < ?1",
        [signed.now - KEEP_RECEIPTS],
    )?;
    if changed {
        bump(tx, signed.project)?;
    }
    Ok(())
}

fn cut(text: &str, chars: usize) -> String {
    let text = text.trim().replace('\n', " ");
    if text.chars().count() <= chars {
        return text;
    }
    let mut out: String = text.chars().take(chars).collect();
    out.push('…');
    out
}

/// Applies `change` as `signed`, under the core's lock. A request id applied before returns
/// what it did then.
pub fn apply(core: &Core, signed: &Signed<'_>, change: Change) -> Result<Outcome, Refused> {
    let conn = core.conn();
    let kept: Option<String> = conn
        .query_row(
            "SELECT outcome FROM artifact_receipts WHERE request = ?1",
            [signed.request],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(kept) = kept {
        return Ok(serde_json::from_str(&kept)?);
    }
    let project = signed.project;
    let slug = change.slug().to_owned();
    wire::check_slug(&slug).map_err(Refused::bad)?;
    let existing = artifact(conn, project, &slug)?;
    if !matches!(change, Change::Publish(_)) && existing.is_none() {
        return Err(Refused::missing(&slug));
    }
    let tx = conn.unchecked_transaction()?;
    let outcome = match change {
        Change::Publish(body) => publish(&tx, signed, existing.as_ref(), body)?,
        Change::Pin { pinned, .. } => {
            tx.execute(
                "UPDATE artifacts SET pinned = ?3 WHERE project = ?1 AND slug = ?2",
                params![project.as_str(), slug, pinned],
            )?;
            Outcome::Changed { slug }
        }
        Change::Archive { archived, .. } => {
            tx.execute(
                "UPDATE artifacts SET archived = ?3 WHERE project = ?1 AND slug = ?2",
                params![project.as_str(), slug, archived],
            )?;
            Outcome::Changed { slug }
        }
        Change::Tag { tags, .. } => {
            let tags = wire::check_tags(&tags).map_err(Refused::bad)?;
            tx.execute(
                "UPDATE artifacts SET tags = ?3 WHERE project = ?1 AND slug = ?2",
                params![project.as_str(), slug, serde_json::to_string(&tags)?],
            )?;
            Outcome::Changed { slug }
        }
        Change::Comment {
            version,
            anchor,
            text,
            parent,
            for_user,
            ..
        } => comment(&tx, core, signed, &slug, version, anchor, text, parent, for_user)?,
        Change::Resolve {
            comment, resolved, ..
        } => {
            let parent: Option<Option<i64>> = tx
                .query_row(
                    "SELECT parent FROM artifact_comments WHERE project = ?1 AND slug = ?2 AND id = ?3",
                    params![project.as_str(), slug, comment as i64],
                    |r| r.get(0),
                )
                .optional()?;
            match parent {
                None => {
                    return Err(Refused::new(
                        ErrorCode::NotFound,
                        format!("`{slug}` has no comment {comment}."),
                    ));
                }
                Some(Some(root)) => {
                    return Err(Refused::bad(format!(
                        "Comment {comment} is a reply; resolve the comment it answers, {root}."
                    )));
                }
                Some(None) => {}
            }
            tx.execute(
                "UPDATE artifact_comments SET resolved = ?3 WHERE project = ?1 AND id = ?2",
                params![project.as_str(), comment as i64, resolved],
            )?;
            Outcome::Changed { slug }
        }
    };
    let changed = !matches!(outcome, Outcome::Published { unchanged: true, .. });
    finish(&tx, signed, &outcome, changed)?;
    tx.commit()?;
    Ok(outcome)
}

fn publish(
    tx: &rusqlite::Transaction<'_>,
    signed: &Signed<'_>,
    existing: Option<&Artifact>,
    body: Body,
) -> Result<Outcome, Refused> {
    let project = signed.project;
    let slug = body.slug;
    let title = match (check_title(body.title.as_deref())?, existing) {
        (Some(title), _) => title,
        (None, Some(existing)) => existing.title.clone(),
        (None, None) => return Err(Refused::bad(format!("`{slug}` is new: give it a `title`."))),
    };
    if body.note.len() > wire::MAX_NOTE {
        return Err(Refused::bad(format!(
            "A note is at most {} bytes.",
            wire::MAX_NOTE
        )));
    }
    let tags = body
        .tags
        .as_deref()
        .map(wire::check_tags)
        .transpose()
        .map_err(Refused::bad)?;
    let reference = body.reference.as_ref().map(serde_json::to_string).transpose()?;
    let next = match existing {
        Some(existing) => {
            let newest = version(tx, project, &slug, None)?;
            if newest.blob == body.blob
                && newest.kind == body.kind
                && newest.title == title
                && newest.reference == body.reference
            {
                return Ok(Outcome::Published {
                    slug,
                    version: newest.version,
                    unchanged: true,
                });
            }
            if existing.version >= wire::MAX_VERSIONS {
                return Err(Refused::bad(format!(
                    "`{slug}` has {} versions, the most one artifact keeps. Publish under a new slug.",
                    wire::MAX_VERSIONS
                )));
            }
            existing.version + 1
        }
        None => {
            let held: i64 = tx.query_row(
                "SELECT count(*) FROM artifacts WHERE project = ?1",
                [project.as_str()],
                |r| r.get(0),
            )?;
            if held as usize >= wire::MAX_ARTIFACTS {
                return Err(Refused::bad(format!(
                    "This project holds {} artifacts, the most it may. Publish a new version of one instead.",
                    wire::MAX_ARTIFACTS
                )));
            }
            1
        }
    };
    tx.execute(
        "INSERT INTO artifact_versions
            (project, slug, version, title, kind, blob, size, mime, note, actor, thread, machine, reference, at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            project.as_str(),
            slug,
            next as i64,
            title,
            body.kind.name(),
            body.blob.as_str(),
            body.size as i64,
            body.mime,
            body.note,
            signed.actor.as_str(),
            signed.thread.map(ThreadId::as_str),
            signed.machine.map(MachineId::as_str),
            reference,
            signed.now
        ],
    )?;
    let tags = serde_json::to_string(
        &tags
            .or_else(|| existing.map(|a| a.tags.clone()))
            .unwrap_or_default(),
    )?;
    tx.execute(
        "INSERT INTO artifacts (project, slug, title, kind, tags, latest, created, updated)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)
         ON CONFLICT (project, slug) DO UPDATE SET
            title = excluded.title, kind = excluded.kind, tags = excluded.tags,
            latest = excluded.latest, updated = excluded.updated, archived = 0",
        params![
            project.as_str(),
            slug,
            title,
            body.kind.name(),
            tags,
            next as i64,
            signed.now
        ],
    )?;
    // The lead thread hears of work others publish.
    if !matches!(signed.actor, Actor::Pm | Actor::User) {
        let verb = if next == 1 { "published" } else { "updated" };
        let summary = format!(
            "{verb} artifact `{slug}` (version {next}): {}",
            cut(&title, QUOTE)
        );
        let detail = if body.note.is_empty() {
            "Read it with project_artifact read.".to_owned()
        } else {
            format!("What changed: {}", cut(&body.note, QUOTE))
        };
        crate::hub::inbox::insert(
            tx,
            project,
            InboxKind::ArtifactPublished,
            signed.thread,
            signed.machine,
            &summary,
            &detail,
            &format!("artifact:{slug}:{next}"),
            signed.now,
        )?;
    }
    Ok(Outcome::Published {
        slug,
        version: next,
        unchanged: false,
    })
}

#[expect(
    clippy::too_many_arguments,
    reason = "the comment's artifact, version, anchor, text and thread, written in one transaction"
)]
fn comment(
    tx: &rusqlite::Transaction<'_>,
    core: &Core,
    signed: &Signed<'_>,
    slug: &str,
    asked_version: Option<u64>,
    anchor: Anchor,
    text: String,
    parent: Option<u64>,
    for_user: bool,
) -> Result<Outcome, Refused> {
    let project = signed.project;
    let text = text.trim().to_owned();
    if text.is_empty() || text.len() > wire::MAX_COMMENT {
        return Err(Refused::bad(format!(
            "A comment is 1 to {} bytes.",
            wire::MAX_COMMENT
        )));
    }
    if for_user && signed.actor == Actor::User {
        return Err(Refused::bad("Only an agent's comment asks the user."));
    }
    let held: i64 = tx.query_row(
        "SELECT count(*) FROM artifact_comments WHERE project = ?1 AND slug = ?2",
        params![project.as_str(), slug],
        |r| r.get(0),
    )?;
    if held as usize >= wire::MAX_COMMENTS {
        return Err(Refused::bad(format!(
            "`{slug}` has {} comments, the most one artifact keeps.",
            wire::MAX_COMMENTS
        )));
    }
    let shown = version(tx, project, slug, asked_version)?;
    let (anchor, version, root) = match parent {
        Some(parent) => {
            let root: Option<(Option<i64>, String)> = tx
                .query_row(
                    "SELECT parent, text FROM artifact_comments WHERE project = ?1 AND slug = ?2 AND id = ?3",
                    params![project.as_str(), slug, parent as i64],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            match root {
                None => {
                    return Err(Refused::new(
                        ErrorCode::NotFound,
                        format!("`{slug}` has no comment {parent}."),
                    ));
                }
                Some((Some(root), _)) => {
                    return Err(Refused::bad(format!(
                        "Comment {parent} is a reply; answer the comment it replies to, {root}."
                    )));
                }
                Some((None, root_text)) => (Anchor::Document, shown.version, Some(root_text)),
            }
        }
        None => {
            if let Anchor::Text { quote, occurrence } = &anchor {
                if quote.trim().is_empty() || quote.len() > wire::MAX_QUOTE {
                    return Err(Refused::bad(format!(
                        "A quote is 1 to {} bytes.",
                        wire::MAX_QUOTE
                    )));
                }
                let body = body_text(
                    &crate::blobs::Blobs::new(core.dir().join(crate::blobs::FOLDER)),
                    &shown,
                )?;
                let found = body
                    .as_deref()
                    .and_then(|body| wire::locate(shown.kind, body, quote, *occurrence));
                if found.is_none() {
                    return Err(Refused::bad(format!(
                        "That quote isn't in `{slug}` version {}. Quote the passage as it reads, or comment on the \
                         whole document.",
                        shown.version
                    )));
                }
            }
            (anchor, shown.version, None)
        }
    };
    let id: i64 = tx.query_row(
        "SELECT coalesce(max(id), 0) + 1 FROM artifact_comments WHERE project = ?1",
        [project.as_str()],
        |r| r.get(0),
    )?;
    tx.execute(
        "INSERT INTO artifact_comments
            (project, id, slug, parent, version, anchor, text, actor, thread, for_user, resolved, at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 0, ?11)",
        params![
            project.as_str(),
            id,
            slug,
            parent.map(|p| p as i64),
            version as i64,
            serde_json::to_string(&anchor)?,
            text,
            signed.actor.as_str(),
            signed.thread.map(ThreadId::as_str),
            for_user,
            signed.now
        ],
    )?;
    // A reply reopens what it answers: the conversation goes on.
    if let Some(parent) = parent {
        tx.execute(
            "UPDATE artifact_comments SET resolved = 0 WHERE project = ?1 AND id = ?2",
            params![project.as_str(), parent as i64],
        )?;
    }
    // The agents hear what the user says.
    if signed.actor == Actor::User {
        let about = match (&anchor, &root) {
            (_, Some(root)) => format!(" in reply to \"{}\"", cut(root, 80)),
            (Anchor::Text { quote, .. }, None) => format!(" on \"{}\"", cut(quote, 80)),
            (Anchor::Document, None) => String::new(),
        };
        let summary = format!(
            "the user commented on artifact `{slug}` version {version}{about}: {}",
            cut(&text, QUOTE)
        );
        let reply_to = parent.unwrap_or(id as u64);
        crate::hub::inbox::insert(
            tx,
            project,
            InboxKind::ArtifactComment,
            None,
            None,
            &summary,
            &format!("Answer with project_artifact comment, reply_to {reply_to}."),
            &format!("artifact-comment:{id}"),
            signed.now,
        )?;
    }
    Ok(Outcome::Commented {
        slug: slug.to_owned(),
        comment: id as u64,
    })
}

// The decision queue

/// Agents' comments asking the user, not yet answered or resolved: one queue entry each,
/// `artifact:<project>:<comment>`.
pub fn queue_entries(core: &Core) -> crate::Result<Vec<Entry>> {
    let mut statement = core.conn().prepare(
        "SELECT c.project, c.id, c.slug, c.text, c.anchor, c.thread, c.at, a.title FROM artifact_comments c
           JOIN artifacts a ON a.project = c.project AND a.slug = c.slug
          WHERE c.for_user = 1 AND c.resolved = 0 AND c.parent IS NULL AND a.archived = 0
            AND NOT EXISTS (SELECT 1 FROM artifact_comments r
                             WHERE r.project = c.project AND r.parent = c.id AND r.actor = 'user')
          ORDER BY c.at LIMIT 200",
    )?;
    let rows = statement.query_map([], |r| {
        Ok((
            ProjectId(r.get(0)?),
            r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, Option<String>>(5)?,
            r.get::<_, Millis>(6)?,
            r.get::<_, String>(7)?,
        ))
    })?;
    let mut entries = Vec::new();
    for row in rows {
        let (project, id, _slug, text, anchor, thread, at, title) = row?;
        let quote = match serde_json::from_str::<Anchor>(&anchor) {
            Ok(Anchor::Text { quote, .. }) => format!("On \"{}\" in ", cut(&quote, 120)),
            _ => "On ".to_owned(),
        };
        entries.push(Entry {
            key: format!("artifact:{project}:{id}"),
            kind: EntryKind::Question,
            urgent: false,
            at,
            title: cut(&text, QUOTE),
            detail: format!("{quote}{title}."),
            project: Some(project),
            thread: thread.map(ThreadId),
            machine: None,
            swarm: true,
            options: Vec::new(),
            recommended: None,
            other: true,
            in_thread: false,
            decision_card: None,
            push_hooks: None,
            secret_name: None,
            approval: None,
            notify: false,
            failed: None,
            item: None,
        });
    }
    Ok(entries)
}

/// Answers queue entry `artifact:<rest>`: words become the user's reply, a dismissal resolves
/// the comment. Returns the entry's title for the record.
pub fn queue_answer(
    core: &Core,
    key: &str,
    rest: &str,
    answer: &Answer,
    now: Millis,
) -> Result<String, RpcError> {
    let bad = || RpcError::new(ErrorCode::NotFound, "no such entry");
    let (project, id) = rest.rsplit_once(':').ok_or_else(bad)?;
    let (project, id) = (
        ProjectId(project.to_owned()),
        id.parse::<u64>().map_err(|_| bad())?,
    );
    let (slug, text): (String, String) = core
        .conn()
        .query_row(
            "SELECT slug, text FROM artifact_comments WHERE project = ?1 AND id = ?2 AND for_user = 1",
            params![project.as_str(), id as i64],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .map_err(|e| RpcError::new(ErrorCode::Internal, e.to_string()))?
        .ok_or_else(bad)?;
    let request = format!("queue/{key}");
    let signed = Signed {
        project: &project,
        actor: Actor::User,
        thread: None,
        machine: None,
        request: &request,
        now,
    };
    let change = match answer {
        Answer::Text { text } => Change::Comment {
            slug,
            version: None,
            anchor: Anchor::Document,
            text: text.clone(),
            parent: Some(id),
            for_user: false,
        },
        Answer::Dismiss => Change::Resolve {
            slug,
            comment: id,
            resolved: true,
        },
        _ => {
            return Err(RpcError::new(
                ErrorCode::BadRequest,
                "an agent's comment takes words",
            ));
        }
    };
    apply(core, &signed, change)?;
    Ok(cut(&text, QUOTE))
}

/// For tests: the kinds of every inbox event `project`'s hub ever had, delivered or not, in order.
#[doc(hidden)]
pub fn inbox_kinds(core: &Core, project: &ProjectId) -> crate::Result<Vec<String>> {
    let mut statement = core
        .conn()
        .prepare("SELECT kind FROM hub_inbox WHERE project = ?1 ORDER BY id")?;
    let rows = statement.query_map([project.as_str()], |r| r.get::<_, String>(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}
