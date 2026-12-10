//! What a session task asks of OpenCode. [`Client`] is the real one; a simulation can stand in a
//! deterministic one. Calls take owned arguments and return futures that own what they need, so a
//! task can spawn them.

use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;

use ftll_backend::{BackendError, Prompt, Result, SessionId};
use ftll_protocol::{Answers, ApprovalDecision, ApprovalId};
use serde_json::Value;

use crate::http::Client;
use crate::requests::Pending;
use crate::routes::Lookup;

pub type Call<T> = Pin<Box<dyn Future<Output = Result<T>> + Send + 'static>>;

pub trait Api: Send + Sync + 'static {
    fn create_session(&self, directory: String, model: Option<String>) -> Call<SessionId>;
    /// Sends a prompt under `id`, the message id FTLL chose for it, which OpenCode keeps as its
    /// inbox id and user message id; answers once OpenCode admitted it.
    fn prompt(&self, session: SessionId, id: String, prompt: Prompt) -> Call<()>;
    /// A new message id in OpenCode's own format, for a prompt FTLL names before sending it.
    fn message_id(&self) -> String {
        crate::ids::ascending_id("msg")
    }
    /// Runs slash command `name`.
    fn command(&self, session: SessionId, name: String, arguments: String) -> Call<()> {
        let _ = (session, name, arguments);
        Box::pin(async { Err(BackendError::Other("slash commands aren't available here".into())) })
    }
    /// Summarizes the session's history.
    fn compact(&self, session: SessionId) -> Call<()> {
        let _ = session;
        Box::pin(async { Err(BackendError::Other("compacting isn't available here".into())) })
    }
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
    /// Recovery: the time now on the server's clock, as its messages' `time.created` count it
    /// (milliseconds since the epoch: OpenCode runs on this machine).
    fn clock(&self) -> f64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0.0, |since| since.as_millis() as f64)
    }
    /// Recovery: as [`Api::messages_back_to`], and whether the read got there, rather than
    /// stopping at its bounds (pages, bytes).
    fn history_back_to(&self, session: SessionId, stop: Option<String>) -> Call<(Vec<Value>, bool)> {
        let messages = self.messages_back_to(session, stop);
        Box::pin(async move { Ok((messages.await?, true)) })
    }
    fn pending_permissions(&self, session: SessionId) -> Call<Vec<Value>>;
    /// Prompts admitted but not yet taken into the session's work.
    fn pending_prompts(&self, session: SessionId) -> Call<Vec<String>>;
    /// The session's title.
    fn session_title(&self, session: SessionId) -> Call<Option<String>>;
    // Sidebar & thread management
    fn set_title(&self, session: SessionId, title: String) -> Call<()>;
    // Transcript
    /// Whether `session` is a child session, and of which parent.
    fn session_parent(&self, session: String) -> Call<Lookup>;
    /// A session's whole history, newest first, and whether it is whole; `None` if it is gone.
    fn messages_all(&self, session: SessionId) -> Call<Option<(Vec<Value>, bool)>>;
    /// A running shell's output from byte `cursor`, and where the next read starts.
    fn shell_output(&self, shell: String, directory: Option<String>, cursor: u64) -> Call<(String, u64)>;

    // Approvals. Each has a default for a stand-in with no subagents, questions or instructions.

    /// What waits on the user under `root`: its subagent sessions, their permission requests and
    /// questions, and whether any of them is working.
    fn pending_requests(&self, root: SessionId) -> Call<Pending> {
        let pending = self.pending_permissions(root);
        Box::pin(async move {
            Ok(Pending {
                permissions: pending.await?,
                ..Pending::default()
            })
        })
    }

    /// The session under `root` (or `root`) where `kind` request `id` waits.
    fn find_asker(&self, root: SessionId, _kind: &'static str, _id: ApprovalId) -> Call<SessionId> {
        Box::pin(async move { Ok(root) })
    }

    /// Replies to permission `approval` in `asker`, the session that asked it.
    fn reply_permission_at(
        &self,
        asker: SessionId,
        approval: ApprovalId,
        decision: ApprovalDecision,
    ) -> Call<()> {
        self.reply_permission(asker, approval, decision)
    }

    /// Whether `kind` request `id` still waits in `asker`, the session that asked it.
    fn request_waits(&self, asker: SessionId, kind: &'static str, id: ApprovalId) -> Call<bool> {
        let pending = self.pending_permissions(asker);
        Box::pin(async move {
            if kind != "permission" {
                return Ok(true);
            }
            Ok(pending.await?.iter().any(|p| p["id"] == id.as_str()))
        })
    }

    /// Answers question form `request` in `asker`, or dismisses it with `None`.
    fn answer_form_at(&self, _asker: SessionId, request: ApprovalId, _answers: Option<Answers>) -> Call<()> {
        Box::pin(async move { Err(BackendError::RequestGone(request)) })
    }

    /// Every subagent session under `root`.
    fn subagents(&self, _root: SessionId) -> Call<Vec<SessionId>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    /// Stops subagent sessions `children`; fails naming how many it couldn't.
    fn interrupt_children(&self, _children: Vec<SessionId>) -> Call<()> {
        Box::pin(async { Ok(()) })
    }

    /// Makes `session` carry FTLL's fixed rules.
    fn prepare_session(&self, _session: SessionId) -> Call<()> {
        Box::pin(async { Ok(()) })
    }

    /// The folder `session` works in.
    fn session_directory(&self, _session: SessionId) -> Call<Option<String>> {
        Box::pin(async { Ok(None) })
    }

    /// `session`'s instruction entries set through the API.
    fn instruction_entries(&self, _session: SessionId) -> Call<Value> {
        Box::pin(async { Ok(serde_json::json!({ "data": [] })) })
    }

    fn put_instruction(&self, _session: SessionId, _key: String, _value: Value) -> Call<()> {
        Box::pin(async { Ok(()) })
    }

    fn remove_instruction(&self, _session: SessionId, _key: String) -> Call<()> {
        Box::pin(async { Ok(()) })
    }

    // Hub core
    /// Replaces `session`'s own permission rules with `rules`.
    fn set_rules(&self, _session: SessionId, _rules: Value) -> Call<()> {
        Box::pin(async { Ok(()) })
    }
}

impl Api for Client {
    fn create_session(&self, directory: String, model: Option<String>) -> Call<SessionId> {
        let client = self.clone();
        let config = ftll_backend::SessionConfig {
            model,
            ..ftll_backend::SessionConfig::default()
        };
        Box::pin(async move { client.create_session(&directory, &config).await })
    }

    fn prompt(&self, session: SessionId, id: String, prompt: Prompt) -> Call<()> {
        let client = self.clone();
        Box::pin(async move { client.prompt(&session, &id, &prompt).await })
    }

    fn command(&self, session: SessionId, name: String, arguments: String) -> Call<()> {
        let client = self.clone();
        Box::pin(async move { client.command(&session, &name, &arguments).await })
    }

    fn compact(&self, session: SessionId) -> Call<()> {
        let client = self.clone();
        Box::pin(async move { client.compact(&session).await })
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
        Box::pin(async move { client.reply_permission_at(&session, &approval, decision).await })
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

    fn history_back_to(&self, session: SessionId, stop: Option<String>) -> Call<(Vec<Value>, bool)> {
        let client = self.clone();
        Box::pin(async move { client.history_back_to(&session, stop.as_deref()).await })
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

    fn session_parent(&self, session: String) -> Call<Lookup> {
        let client = self.clone();
        Box::pin(async move { client.session_parent(&session).await })
    }

    fn messages_all(&self, session: SessionId) -> Call<Option<(Vec<Value>, bool)>> {
        let client = self.clone();
        Box::pin(async move { client.messages_all(&session).await })
    }

    fn shell_output(&self, shell: String, directory: Option<String>, cursor: u64) -> Call<(String, u64)> {
        let client = self.clone();
        Box::pin(async move { client.shell_output(&shell, directory.as_deref(), cursor).await })
    }

    fn pending_requests(&self, root: SessionId) -> Call<Pending> {
        let client = self.clone();
        Box::pin(async move { client.pending(&root).await })
    }

    fn find_asker(&self, root: SessionId, kind: &'static str, id: ApprovalId) -> Call<SessionId> {
        let client = self.clone();
        Box::pin(async move { client.find_asker(&root, kind, &id).await })
    }

    fn request_waits(&self, asker: SessionId, kind: &'static str, id: ApprovalId) -> Call<bool> {
        let client = self.clone();
        Box::pin(async move { client.request_waits(&asker, kind, &id).await })
    }

    fn reply_permission_at(
        &self,
        asker: SessionId,
        approval: ApprovalId,
        decision: ApprovalDecision,
    ) -> Call<()> {
        let client = self.clone();
        Box::pin(async move { client.reply_permission_at(&asker, &approval, decision).await })
    }

    fn answer_form_at(&self, asker: SessionId, request: ApprovalId, answers: Option<Answers>) -> Call<()> {
        let client = self.clone();
        Box::pin(async move { client.answer_form_at(&asker, &request, answers).await })
    }

    fn subagents(&self, root: SessionId) -> Call<Vec<SessionId>> {
        let client = self.clone();
        Box::pin(async move { client.subagents(&root).await })
    }

    fn interrupt_children(&self, children: Vec<SessionId>) -> Call<()> {
        let client = self.clone();
        Box::pin(async move { client.interrupt_children(children).await })
    }

    fn prepare_session(&self, session: SessionId) -> Call<()> {
        let client = self.clone();
        Box::pin(async move { client.prepare_session(&session).await })
    }

    fn session_directory(&self, session: SessionId) -> Call<Option<String>> {
        let client = self.clone();
        Box::pin(async move { client.session_directory(&session).await })
    }

    fn instruction_entries(&self, session: SessionId) -> Call<Value> {
        let client = self.clone();
        Box::pin(async move { client.instruction_entries(&session).await })
    }

    fn put_instruction(&self, session: SessionId, key: String, value: Value) -> Call<()> {
        let client = self.clone();
        Box::pin(async move { client.put_instruction(&session, &key, value).await })
    }

    fn remove_instruction(&self, session: SessionId, key: String) -> Call<()> {
        let client = self.clone();
        Box::pin(async move { client.remove_instruction(&session, &key).await })
    }

    // Hub core
    fn set_rules(&self, session: SessionId, rules: Value) -> Call<()> {
        let client = self.clone();
        Box::pin(async move { client.replace_rules(&session, rules).await })
    }
}
