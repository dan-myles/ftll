//! What a session task asks of OpenCode. [`Client`] is the real one; a simulation can stand in a
//! deterministic one. Calls take owned arguments and return futures that own what they need, so a
//! task can spawn them.

use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;

use ftll_backend::{Result, SessionId};
use ftll_protocol::{ApprovalDecision, ApprovalId};
use serde_json::Value;

use crate::http::Client;

pub type Call<T> = Pin<Box<dyn Future<Output = Result<T>> + Send + 'static>>;

pub trait Api: Send + Sync + 'static {
    fn create_session(&self, directory: String, model: Option<String>) -> Call<SessionId>;
    /// Sends a prompt under the client-chosen message id `id`; answers once OpenCode admitted it.
    fn prompt(&self, session: SessionId, id: String, text: String) -> Call<()>;
    /// Whether a running execution was stopped.
    fn interrupt(&self, session: SessionId) -> Call<bool>;
    /// Withdraws a prompt OpenCode hasn't taken into its work yet.
    fn cancel_prompt(&self, session: SessionId, id: String) -> Call<()>;
    fn reply_permission(
        &self,
        session: SessionId,
        approval: ApprovalId,
        decision: ApprovalDecision,
    ) -> Call<()>;
    /// Sessions OpenCode is running right now.
    fn active_sessions(&self) -> Call<HashSet<SessionId>>;
    /// The session's current durable event sequence number.
    fn session_seq(&self, session: SessionId) -> Call<Option<u64>>;
    /// Messages newest first, back to and including `stop` (the newest idle marker when `None`).
    fn messages_back_to(&self, session: SessionId, stop: Option<String>) -> Call<Vec<Value>>;
    fn pending_permissions(&self, session: SessionId) -> Call<Vec<Value>>;
    /// Prompts admitted but not yet taken into the session's work.
    fn pending_prompts(&self, session: SessionId) -> Call<Vec<String>>;
    /// The session's title.
    fn session_title(&self, session: SessionId) -> Call<Option<String>>;
    // Sidebar & thread management
    fn set_title(&self, session: SessionId, title: String) -> Call<()>;
}

impl Api for Client {
    fn create_session(&self, directory: String, model: Option<String>) -> Call<SessionId> {
        let client = self.clone();
        Box::pin(async move { client.create_session(&directory, model.as_deref()).await })
    }

    fn prompt(&self, session: SessionId, id: String, text: String) -> Call<()> {
        let client = self.clone();
        Box::pin(async move { client.prompt(&session, &id, &text).await })
    }

    fn interrupt(&self, session: SessionId) -> Call<bool> {
        let client = self.clone();
        Box::pin(async move { client.interrupt(&session).await })
    }

    fn cancel_prompt(&self, session: SessionId, id: String) -> Call<()> {
        let client = self.clone();
        Box::pin(async move { client.cancel_prompt(&session, &id).await })
    }

    fn reply_permission(
        &self,
        session: SessionId,
        approval: ApprovalId,
        decision: ApprovalDecision,
    ) -> Call<()> {
        let client = self.clone();
        Box::pin(async move { client.reply_permission(&session, &approval, decision).await })
    }

    fn active_sessions(&self) -> Call<HashSet<SessionId>> {
        let client = self.clone();
        Box::pin(async move { client.active_sessions().await })
    }

    fn session_seq(&self, session: SessionId) -> Call<Option<u64>> {
        let client = self.clone();
        Box::pin(async move { client.session_seq(&session).await })
    }

    fn messages_back_to(&self, session: SessionId, stop: Option<String>) -> Call<Vec<Value>> {
        let client = self.clone();
        Box::pin(async move { client.messages_back_to(&session, stop.as_deref()).await })
    }

    fn pending_permissions(&self, session: SessionId) -> Call<Vec<Value>> {
        let client = self.clone();
        Box::pin(async move { client.pending_permissions(&session).await })
    }

    fn pending_prompts(&self, session: SessionId) -> Call<Vec<String>> {
        let client = self.clone();
        Box::pin(async move { client.pending_prompts(&session).await })
    }

    fn session_title(&self, session: SessionId) -> Call<Option<String>> {
        let client = self.clone();
        Box::pin(async move { client.session_title(&session).await })
    }

    fn set_title(&self, session: SessionId, title: String) -> Call<()> {
        let client = self.clone();
        Box::pin(async move { client.set_title(&session, &title).await })
    }
}
