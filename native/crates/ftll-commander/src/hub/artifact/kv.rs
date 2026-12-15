//! An artifact's key-value store (unit H1): the live state its interactive HTML keeps through the
//! Artifact Studio's bridge, and agents through `project_artifact`'s `store_read` and
//! `store_write`. Kept per artifact (its slug, across versions) beside its versions in SQLite.
//!
//! - **One writer at a time.** A write runs under the core's lock: its bounds, the key count and
//!   the revision are read and written in one transaction.
//! - **Idempotent by content.** A write sets a key to a value or removes it. The same write again
//!   changes nothing and moves no revision, so a retry, a second client or a page echoing what it
//!   was sent never loops.
//! - **Bounded.** [`wire::MAX_KV_KEY`] bytes a key, [`wire::MAX_KV_VALUE`] a value as JSON,
//!   [`wire::MAX_KV_KEYS`] keys and [`wire::MAX_KV_BYTES`] of values per artifact.
//! - **Seen moving.** Each write that changes something moves the artifact's revision, and so the
//!   project's [`ftll_protocol::hub::artifact::Summary::kv`] on its hub, which tells every client
//!   showing that artifact to read the store again.

use std::collections::BTreeMap;

use ftll_protocol::ProjectId;
use ftll_protocol::hub::artifact::{self as wire, KvSet};
use rusqlite::{OptionalExtension, params};
use serde_json::Value;

use super::Refused;
use crate::core::Core;

/// The store as it is: its revision, and every key with its value.
pub type Store = (u64, BTreeMap<String, Value>);

fn revision(conn: &rusqlite::Connection, project: &ProjectId, slug: &str) -> crate::Result<u64> {
    let n: Option<i64> = conn
        .query_row(
            "SELECT revision FROM artifact_kv_changes WHERE project = ?1 AND slug = ?2",
            params![project.as_str(), slug],
            |r| r.get(0),
        )
        .optional()?;
    Ok(u64::try_from(n.unwrap_or_default()).unwrap_or_default())
}

/// The sum of the project's store revisions: it grows with every write to any of them.
pub fn project_revision(conn: &rusqlite::Connection, project: &ProjectId) -> crate::Result<u64> {
    let n: i64 = conn.query_row(
        "SELECT coalesce(sum(revision), 0) FROM artifact_kv_changes WHERE project = ?1",
        [project.as_str()],
        |r| r.get(0),
    )?;
    Ok(u64::try_from(n).unwrap_or_default())
}

/// `slug`'s store. An artifact that doesn't exist is refused.
pub fn read(conn: &rusqlite::Connection, project: &ProjectId, slug: &str) -> Result<Store, Refused> {
    wire::check_slug(slug).map_err(Refused::bad)?;
    if super::artifact(conn, project, slug)?.is_none() {
        return Err(Refused::missing(slug));
    }
    let mut statement = conn
        .prepare_cached("SELECT key, value FROM artifact_kv WHERE project = ?1 AND slug = ?2 ORDER BY key")?;
    let rows = statement.query_map(params![project.as_str(), slug], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    })?;
    let mut entries = BTreeMap::new();
    for row in rows {
        let (key, value) = row?;
        entries.insert(key, serde_json::from_str(&value)?);
    }
    Ok((revision(conn, project, slug)?, entries))
}

/// Writes `set` into `slug`'s store under the core's lock. Returns the store after it, and whether
/// the write changed it.
pub fn write(
    core: &Core,
    project: &ProjectId,
    slug: &str,
    set: KvSet,
    now: i64,
) -> Result<(Store, bool), Refused> {
    let conn = core.conn();
    wire::check_kv_key(&set.key).map_err(Refused::bad)?;
    let value = match set.value {
        // JSON's null is a removal too, as `undefined` is in the page.
        Some(Value::Null) | None => None,
        Some(value) => {
            let text = serde_json::to_string(&value)?;
            if text.len() > wire::MAX_KV_VALUE {
                return Err(Refused::bad(format!(
                    "A store value is at most {} KB as JSON; this one is {} KB.",
                    wire::MAX_KV_VALUE / 1024,
                    text.len().div_ceil(1024)
                )));
            }
            Some(text)
        }
    };
    let (_, before) = read(conn, project, slug)?;
    let old = before.get(&set.key).map(serde_json::to_string).transpose()?;
    if old == value {
        return Ok(((revision(conn, project, slug)?, before), false));
    }
    if let Some(value) = &value {
        let others: usize = before
            .iter()
            .filter(|(key, _)| **key != set.key)
            .map(|(_, v)| serde_json::to_string(v).map_or(0, |t| t.len()))
            .sum();
        if old.is_none() && before.len() >= wire::MAX_KV_KEYS {
            return Err(Refused::bad(format!(
                "An artifact's store holds at most {} keys; remove one first.",
                wire::MAX_KV_KEYS
            )));
        }
        if others + value.len() > wire::MAX_KV_BYTES {
            return Err(Refused::bad(format!(
                "An artifact's store holds at most {} KB of values.",
                wire::MAX_KV_BYTES / 1024
            )));
        }
    }
    let tx = conn.unchecked_transaction()?;
    match &value {
        Some(value) => tx.execute(
            "INSERT INTO artifact_kv (project, slug, key, value, at) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (project, slug, key) DO UPDATE SET value = excluded.value, at = excluded.at",
            params![project.as_str(), slug, set.key, value, now],
        )?,
        None => tx.execute(
            "DELETE FROM artifact_kv WHERE project = ?1 AND slug = ?2 AND key = ?3",
            params![project.as_str(), slug, set.key],
        )?,
    };
    tx.execute(
        "INSERT INTO artifact_kv_changes (project, slug, revision) VALUES (?1, ?2, 1)
         ON CONFLICT (project, slug) DO UPDATE SET revision = revision + 1",
        params![project.as_str(), slug],
    )?;
    tx.commit()?;
    Ok((read(conn, project, slug)?, true))
}
