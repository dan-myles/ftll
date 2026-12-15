//! Thread transfer (H9): a session moving to another machine's `opencode serve`.
//!
//! - **Export** is `GET /api/experimental/session/{id}/export`: the session's info and every
//!   message, as OpenCode projects them (`SessionTransfer.Data`). FTLL carries the JSON as it came.
//! - **Import** is `POST /api/experimental/session/import` with that info and those messages, at
//!   the destination's folder (`location.directory`). OpenCode keeps the session's and messages'
//!   ids, so the thread's message ids (rewind, forks) stay good. A session already imported is a
//!   409, and importing it again is then the same session.
//! - **The fallback** is a fresh session whose agent gets a brief of the conversation as a session
//!   instruction entry ([`HANDOFF`]): read as a system part from its first step, never shown in the
//!   transcript. It is used when there is no export (another harness wrote it) or the import fails,
//!   and the reason travels back to the thread.
//!
//! Both endpoints are experimental in 2.4.6, so the import is the upgrade and the brief is the path
//! that always works.

use ftll_backend::{BackendError, ImportSession, ImportedSession, Result, SessionId};
use ftll_protocol::transfer::Carried;
use reqwest::Method;
use serde_json::{Value, json};

use crate::http::Client;

/// The instruction entry a fresh session's handoff brief lives in.
pub const HANDOFF: &str = "ftll-handoff";

impl Client {
    /// The session whole, as OpenCode exports it.
    pub async fn export_session(&self, session: &SessionId) -> Result<Vec<u8>> {
        let path = format!("/api/experimental/session/{session}/export");
        let exported = self
            .json("session.export", self.request(Method::GET, &path))
            .await?;
        let data = exported
            .get("data")
            .ok_or_else(|| BackendError::Other("opencode session.export returned no data".into()))?;
        serde_json::to_vec(data).map_err(|e| BackendError::Other(format!("opencode session.export: {e}")))
    }

    /// Imports `export` at `directory`, returning its session id: the exported one.
    pub async fn import_session(&self, export: &[u8], directory: &str) -> Result<SessionId> {
        let body = import_body(export, directory)?;
        let id = body
            .pointer("/info/id")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| BackendError::Other("the exported session has no id".into()))?;
        let imported = self
            .json(
                "session.import",
                self.request(Method::POST, "/api/experimental/session/import")
                    .json(&body),
            )
            .await;
        match imported {
            Ok(reply) => Ok(SessionId(
                reply
                    .pointer("/data/id")
                    .and_then(Value::as_str)
                    .map_or(id, str::to_owned),
            )),
            // Already here: an import tried again after its answer was lost.
            Err(BackendError::Refused(message)) if message.contains("HTTP 409") => Ok(SessionId(id)),
            Err(error) => Err(error),
        }
    }
}

/// The import request for `export`, at `directory` on this machine.
fn import_body(export: &[u8], directory: &str) -> Result<Value> {
    let data: Value = serde_json::from_slice(export)
        .map_err(|e| BackendError::Other(format!("the exported session can't be read: {e}")))?;
    let (Some(info), Some(messages)) = (data.get("info"), data.get("messages")) else {
        return Err(BackendError::Other(
            "the exported session has no info or messages".into(),
        ));
    };
    let mut info = info.clone();
    // The session works where the thread does on this machine, not where it did.
    if let Some(info) = info.as_object_mut() {
        info.insert("location".into(), json!({ "directory": directory }));
        // A subpath belongs to the folder the other machine had.
        info.remove("subpath");
    }
    Ok(json!({
        "info": info,
        "messages": messages,
        "location": { "directory": directory },
    }))
}

/// The brief as the instruction entry's value.
pub fn handoff_entry(brief: &str) -> Value {
    Value::String(format!(
        "This conversation moved here from another machine. Its earlier turns aren't in this \
session's history; this brief of them is. Go on from it as if you had been there.\n\n{brief}"
    ))
}

impl crate::OpenCode {
    /// See [`ftll_backend::Backend::import_session`].
    pub(crate) async fn import(&self, request: ImportSession) -> Result<ImportedSession> {
        let ImportSession {
            directory,
            config,
            project_config,
            export,
            brief,
        } = request;
        let note = match &export {
            Some(export) => match self.import_on(export, &directory, project_config).await {
                Ok(session) => {
                    let kept_ids = self.kept_ids(&session, export).await;
                    return Ok(ImportedSession {
                        session,
                        carried: Carried::Session,
                        note: None,
                        kept_ids,
                    });
                }
                Err(error) => {
                    tracing::warn!(%error, "the session couldn't be imported; starting afresh with a brief");
                    format!("OpenCode couldn't import the session ({error})")
                }
            },
            None => "the session came from another harness".to_owned(),
        };
        let session = ftll_backend::Backend::start_session(
            self,
            ftll_backend::StartSession {
                directory,
                config,
                project_config,
            },
        )
        .await?;
        let (instance, id) = self.route(&session).await?;
        instance
            .running()?
            .put_instruction(&id, HANDOFF, handoff_entry(&brief))
            .await?;
        Ok(ImportedSession {
            session,
            carried: Carried::Brief,
            note: Some(note),
            kept_ids: false,
        })
    }

    /// Whether every user message of the imported `session` has an id the export had.
    async fn kept_ids(&self, session: &SessionId, export: &[u8]) -> bool {
        let Ok(data) = serde_json::from_slice::<Value>(export) else {
            return false;
        };
        let exported: std::collections::HashSet<&str> = data
            .get("messages")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|m| {
                m.get("id")
                    .or_else(|| m.pointer("/info/id"))
                    .and_then(Value::as_str)
            })
            .collect();
        let Ok((instance, id)) = self.route(session).await else {
            return false;
        };
        let Ok(client) = instance.running() else {
            return false;
        };
        match client.user_messages(&id).await {
            Ok(ids) => {
                let kept = ids.iter().all(|id| exported.contains(id.as_str()));
                tracing::info!(%session, kept, messages = ids.len(), "imported a session");
                kept
            }
            Err(error) => {
                tracing::warn!(%session, %error, "couldn't read an imported session's messages");
                false
            }
        }
    }

    async fn import_on(&self, export: &[u8], directory: &str, project_config: bool) -> Result<SessionId> {
        if project_config {
            return self.native.running()?.import_session(export, directory).await;
        }
        let instance = self.restricted().await?;
        let session = instance.running()?.import_session(export, directory).await?;
        // Approvals: the project's own instructions, which this server doesn't read.
        if let Err(error) = crate::instructions::attach(&instance.shared, &session, directory).await {
            tracing::warn!(%session, %error, "could not attach the project's instructions yet");
        }
        Ok(SessionId(format!("{}{session}", crate::RESTRICTED)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_import_works_where_the_thread_does_here() {
        let export = json!({
            "info": { "id": "ses_1", "subpath": "a/b", "location": { "directory": "/there" } },
            "messages": [{ "id": "msg_1" }],
        });
        let body = import_body(&serde_json::to_vec(&export).unwrap(), "/here").unwrap();
        assert_eq!(body["location"]["directory"], "/here");
        assert_eq!(body["info"]["location"]["directory"], "/here");
        assert!(body["info"].get("subpath").is_none());
        assert_eq!(body["messages"][0]["id"], "msg_1");
        assert!(import_body(b"{}", "/here").is_err());
    }
}
