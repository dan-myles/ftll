//! Approval and question items, thread statuses and runtime modes in the projections.

use ftll_protocol::{ApprovalId, Event, Millis, Project, RuntimeMode, ThreadId, TurnItem};
use rusqlite::{OptionalExtension, Transaction, params};

use super::{Result, Store, projections};

const DEFAULT_MODE: &str = "default_runtime_mode";

impl Store {
    /// The approval or question item for request `id` in `thread`.
    pub fn request_item(&self, thread: &ThreadId, id: &ApprovalId) -> Result<Option<TurnItem>> {
        self.one(
            "SELECT json FROM items WHERE thread = ?1
             AND ?2 IN (json_extract(json, '$.body.approval'), json_extract(json, '$.body.request'))",
            params![thread.as_str(), id.as_str()],
        )
    }

    /// The approvals and questions `thread` still waits on.
    pub fn pending_requests(&self, thread: &ThreadId) -> Result<Vec<TurnItem>> {
        self.list(
            "SELECT json FROM items WHERE thread = ?1 AND status = 'running'
             AND json_extract(json, '$.body.type') IN ('approval_request', 'user_input_request')",
            [thread.as_str()],
        )
    }

    /// Every approval and question still waiting, in every thread.
    pub fn all_pending_requests(&self) -> Result<Vec<TurnItem>> {
        self.list(
            "SELECT json FROM items WHERE status = 'running'
             AND json_extract(json, '$.body.type') IN ('approval_request', 'user_input_request')",
            [],
        )
    }

    pub fn default_runtime_mode(&self) -> Result<RuntimeMode> {
        let text: Option<String> = self
            .conn
            .query_row("SELECT value FROM meta WHERE key = ?1", [DEFAULT_MODE], |row| {
                row.get(0)
            })
            .optional()?;
        Ok(text
            .map(|text| serde_json::from_str(&text))
            .transpose()?
            .unwrap_or_default())
    }
}

/// Applies the events this module adds to the projections.
pub(super) fn apply(tx: &Transaction<'_>, event: &Event, at: Millis) -> Result<()> {
    match event {
        Event::ThreadStatusChanged {
            thread,
            status,
            activity: None,
        } => {
            projections::update_thread(tx, thread.as_str(), at, |t| {
                t.status = *status;
                t.activity = None;
            })?;
        }
        Event::ThreadRuntimeModeSet { thread, mode } => {
            projections::update_thread(tx, thread.as_str(), at, |t| t.runtime_mode = *mode)?;
        }
        Event::ThreadPermissionsGranted { thread, grants } => {
            projections::update_thread(tx, thread.as_str(), at, |t| {
                t.grants.extend(grants.iter().cloned());
            })?;
        }
        Event::ThreadPermissionRevoked { thread, grant } => {
            projections::update_thread(tx, thread.as_str(), at, |t| {
                t.grants.retain(|held| held != grant);
            })?;
        }
        Event::ProjectTrustSet { project, trust } => {
            let mut stored: Project =
                projections::load(tx, "SELECT json FROM projects WHERE id = ?1", project.as_str())?;
            stored.trust = *trust;
            tx.execute(
                "UPDATE projects SET json = ?2 WHERE id = ?1",
                params![project.as_str(), serde_json::to_string(&stored)?],
            )?;
        }
        Event::DefaultRuntimeModeSet { mode } => {
            tx.execute(
                "INSERT INTO meta (key, value) VALUES (?1, ?2)
                 ON CONFLICT (key) DO UPDATE SET value = excluded.value",
                params![DEFAULT_MODE, serde_json::to_string(mode)?],
            )?;
        }
        _ => {}
    }
    Ok(())
}
