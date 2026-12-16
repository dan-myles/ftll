//! What OpenCode is told about permissions, answering its requests, and reading back what waits.
//!
//! FTLL decides every permission itself (the satellite's `approvals`): every session it starts carries
//! one fixed rule that asks FTLL before any action, and subagent sessions copy it when they start.
//! OpenCode's own rules can't be kept equal to what FTLL shows (a child copies its parent's rules
//! before it is listed, and saved grants turn `ask` into `allow`). Autopilot temporarily restricts
//! the tools further in a disposable worktree. FTLL never
//! replies `always`, which would save a grant for every checkout of the repository; with OpenCode's
//! data in a directory of FTLL's own ([`crate::ServerConfig::home`]) no such grant exists.

use std::collections::HashSet;
use std::time::Duration;

use ftll_backend::{BackendError, Result, SessionId};
use ftll_protocol::{Answers, ApprovalDecision, ApprovalId};
use futures_util::StreamExt;
use reqwest::{Method, StatusCode};
use serde_json::{Map, Value, json};

use crate::http::{BoundedJson, Client};
use crate::requests::Pending;

/// A decline with a message lets the agent carry on without the action; without one, OpenCode
/// ends the whole run.
pub const DECLINED: &str =
    "The user declined this request. Do not retry it; continue without it, or ask the user how to proceed.";
pub const DISMISSED: &str = "The user dismissed this question. Continue without an answer.";

/// Sessions read under one thread before FTLL gives up rather than act on part of the tree.
const MAX_SESSIONS: usize = 10_000;
/// Sessions per page when listing a session's children.
const PAGE: &str = "200";
/// The longest reading one thread's subagent sessions may take.
const TREE_DEADLINE: Duration = Duration::from_secs(30);
/// Subagents stopped at once.
const STOPS_AT_ONCE: usize = 16;
/// Tries at stopping each subagent session, and the pause between them.
const STOP_ATTEMPTS: u32 = 5;
const STOP_RETRY: Duration = Duration::from_millis(200);

/// OpenCode tools that change state without ever raising a permission request, so FTLL can't
/// decide them: each is denied, which also hides it from the agent. `browser` is the permission
/// all 44 browser tools share. The audit behind this list is `docs/opencode-tools.md`.
pub const UNGUARDED_TOOLS: &[&str] = &[
    "opencode_worktree_create",
    "opencode_session_rename",
    "opencode_session_move",
    "opencode_session_interrupt",
    "opencode_artifact_create",
    "opencode_artifact_update",
    "opencode_artifact_delete",
    "automation_*",
    "cd",
    "cancel",
    "classify",
    "machine_unforward",
    "console_watch_*",
    "browser",
];

/// The rules every session FTLL starts carries: ask FTLL before any action, and never run a
/// tool that wouldn't ask. Later rules win, so the denies stand over the ask.
pub fn fixed_rules() -> Value {
    let mut rules = vec![json!({ "action": "*", "resource": "*", "effect": "ask" })];
    rules.extend(
        UNGUARDED_TOOLS
            .iter()
            .map(|tool| json!({ "action": tool, "resource": "*", "effect": "deny" })),
    );
    Value::Array(rules)
}

/// Deny unknown tools, including MCP, shell, subagents, network and outside directories.
/// The satellite still decides every read and edit under the thread's capped mode.
pub fn candidate_rules() -> Value {
    let mut rules = vec![json!({"action":"*", "resource":"*", "effect":"deny"})];
    for action in ["read", "glob", "grep", "edit", "write", "apply_patch"] {
        rules.push(json!({"action":action, "resource":"*", "effect":"ask"}));
    }
    for resource in [
        "*.git",
        "*.git/*",
        "*.opencode/*",
        "*opencode.json",
        "*opencode.jsonc",
    ] {
        rules.push(json!({"action":"edit", "resource":resource, "effect":"deny"}));
    }
    Value::Array(rules)
}

/// The environment that keeps `opencode serve` apart from the user's own OpenCode: its data,
/// config, state and cache under `home`, and any config or database the user named in their
/// environment replaced by FTLL's own, empty ones (`config.json` and `opencode.db` under `home`,
/// which the caller creates). Projects' own config is read, as OpenCode reads it; FTLL's session
/// rules stand above it.
pub fn isolation(home: &std::path::Path) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    let mut env: Vec<(std::ffi::OsString, std::ffi::OsString)> = vec![
        ("XDG_DATA_HOME".into(), home.join("data").into()),
        ("XDG_CONFIG_HOME".into(), home.join("config").into()),
        ("XDG_STATE_HOME".into(), home.join("state").into()),
        ("XDG_CACHE_HOME".into(), home.join("cache").into()),
    ];
    let replacements: [(&str, std::ffi::OsString); 5] = [
        ("OPENCODE_CONFIG", home.join("config.json").into()),
        ("OPENCODE_CONFIG_DIR", home.join("config").join("opencode").into()),
        ("OPENCODE_CONFIG_CONTENT", "{}".into()),
        ("OPENCODE_DB", home.join("opencode.db").into()),
        ("OPENCODE_TEST_HOME", home.into()),
    ];
    for (variable, value) in replacements {
        if std::env::var_os(variable).is_some() {
            env.push((variable.into(), value));
        }
    }
    env
}

/// [`isolation`] for the server that reads no project config (no project or ancestor config
/// discovery, so no project plugins), keeping its sessions in a database of its own under `home`
/// with managed API keys reconciled by the backend.
pub fn without_project_config(home: &std::path::Path) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    let mut env: Vec<_> = isolation(home)
        .into_iter()
        .filter(|(variable, _)| variable != "OPENCODE_DB")
        .collect();
    env.extend([
        ("OPENCODE_DISABLE_PROJECT_CONFIG".into(), "1".into()),
        ("OPENCODE_CONFIG_PROJECT_DISABLE".into(), "1".into()),
        (
            "OPENCODE_DB".into(),
            home.join("opencode-without-project-config.db").into(),
        ),
    ]);
    env
}

/// An answer to a form, shaped by its fields: a list for a multiselect, one string otherwise.
pub fn form_answer(form: &Value, answers: &Answers) -> Value {
    let fields = form
        .get("fields")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut answer = Map::new();
    for field in fields {
        let Some(key) = field.get("key").and_then(Value::as_str) else {
            continue;
        };
        let values: Vec<&str> = answers
            .get(key)
            .into_iter()
            .flatten()
            .map(|value| value.trim())
            .filter(|value| !value.is_empty())
            .collect();
        if field.get("type").and_then(Value::as_str) == Some("multiselect") {
            if answers.contains_key(key) {
                answer.insert(key.to_owned(), json!(values));
            }
        } else if !values.is_empty() {
            answer.insert(key.to_owned(), json!(values.join(", ")));
        }
    }
    Value::Object(answer)
}

impl Client {
    /// Gives `session` the fixed rule, for a session started before FTLL decided permissions.
    pub async fn prepare_session(&self, session: &SessionId) -> Result<()> {
        let path = format!("/api/session/{session}");
        let patch = self
            .request(Method::PATCH, &path)
            .json(&json!({ "permissions": fixed_rules() }));
        match self.send("session.update", patch).await {
            Ok(_) => Ok(()),
            // FTLL's own OpenCode data has no such session: it was started before FTLL kept one.
            Err(Failure::Status(StatusCode::NOT_FOUND, _)) => {
                Err(BackendError::UnknownSession(session.clone()))
            }
            Err(failure) => Err(failure.into_error()),
        }
    }

    /// Replaces the session's rules for a temporary worktree or a policy check.
    pub async fn replace_rules(&self, session: &SessionId, rules: Value) -> Result<()> {
        let path = format!("/api/session/{session}");
        let patch = self
            .request(Method::PATCH, &path)
            .json(&json!({ "permissions": rules }));
        self.send("session.update", patch)
            .await
            .map(drop)
            .map_err(Failure::into_error)
    }

    /// Attaches `value` to `session`'s instructions under `key`, replacing what was there; the
    /// model sees it from the next step.
    pub async fn put_instruction(&self, session: &SessionId, key: &str, value: Value) -> Result<()> {
        let path = format!("/api/experimental/session/{session}/instructions/entries/{key}");
        let put = self.request(Method::PUT, &path).json(&json!({ "value": value }));
        self.send("session.instructions.entry.put", put)
            .await
            .map(drop)
            .map_err(Failure::into_error)
    }

    /// The instruction entries attached to `session` through the API.
    pub async fn instruction_entries(&self, session: &SessionId) -> Result<Value> {
        let path = format!("/api/experimental/session/{session}/instructions/entries");
        self.json(
            "session.instructions.entry.list",
            self.request(Method::GET, &path),
        )
        .await
    }

    /// Takes instruction entry `key` off `session`.
    pub async fn remove_instruction(&self, session: &SessionId, key: &str) -> Result<()> {
        let path = format!("/api/experimental/session/{session}/instructions/entries/{key}");
        self.send(
            "session.instructions.entry.remove",
            self.request(Method::DELETE, &path),
        )
        .await
        .map(drop)
        .map_err(Failure::into_error)
    }

    /// The folder `session` works in, as OpenCode records it.
    pub async fn session_directory(&self, session: &SessionId) -> Result<Option<String>> {
        let path = format!("/api/session/{session}");
        let info = self.json("session.get", self.request(Method::GET, &path)).await?;
        Ok(info
            .pointer("/data/location/directory")
            .and_then(Value::as_str)
            .map(str::to_owned))
    }

    /// What OpenCode sends the model on `session`'s next turn, tool definitions and the Code Mode
    /// catalog included: for checking FTLL's tool denies against the live server.
    pub async fn model_context(&self, session: &SessionId) -> Result<Value> {
        let path = format!("/api/experimental/session/{session}/context/raw");
        let request = self
            .request(Method::GET, &path)
            .query(&[("includePrompt", "true")]);
        self.json("session.context", request).await
    }

    /// The rules OpenCode holds for `session`.
    pub async fn permissions(&self, session: &SessionId) -> Result<Value> {
        let path = format!("/api/session/{session}");
        let info: Value = self
            .send("session.get", self.request(Method::GET, &path))
            .await
            .map_err(Failure::into_error)?
            .bounded_json()
            .await
            .map_err(|e| BackendError::Other(format!("opencode session.get: {e}")))?;
        Ok(info.pointer("/data/permissions").cloned().unwrap_or(Value::Null))
    }

    /// Asks for permission the way a tool does, and returns the request's id and the effect
    /// OpenCode's rules gave it (`allow`, `ask` or `deny`). For checking rules against OpenCode.
    pub async fn ask_permission(
        &self,
        session: &SessionId,
        action: &str,
        resources: &[&str],
    ) -> Result<(ApprovalId, String)> {
        let path = format!("/api/session/{session}/permission");
        let request = self
            .request(Method::POST, &path)
            .json(&json!({ "action": action, "resources": resources, "save": resources }));
        let reply: Value = self
            .send("permission.create", request)
            .await
            .map_err(Failure::into_error)?
            .bounded_json()
            .await
            .map_err(|e| BackendError::Other(format!("opencode permission.create: {e}")))?;
        let field = |name: &str| reply.pointer(&format!("/data/{name}")).and_then(Value::as_str);
        match (field("id"), field("effect")) {
            (Some(id), Some(effect)) => Ok((ApprovalId(id.to_owned()), effect.to_owned())),
            _ => Err(BackendError::Other(
                "opencode permission.create returned no effect".into(),
            )),
        }
    }

    /// Raises a permission request as OpenCode 2.4.6's MCP tool wrapper does for a call of tool
    /// `action` (`<server>_<tool>`) with `input`: `*`, saved as `*`, the input in its metadata.
    /// Returns its id and the effect OpenCode's rules gave it.
    pub async fn ask_tool_permission(
        &self,
        session: &SessionId,
        action: &str,
        input: Value,
    ) -> Result<(ApprovalId, String)> {
        let path = format!("/api/session/{session}/permission");
        let request = self.request(Method::POST, &path).json(&json!({
            "action": action, "resources": ["*"], "save": ["*"], "metadata": { "input": input },
        }));
        let reply: Value = self
            .send("permission.create", request)
            .await
            .map_err(Failure::into_error)?
            .bounded_json()
            .await
            .map_err(|e| BackendError::Other(format!("opencode permission.create: {e}")))?;
        let field = |name: &str| reply.pointer(&format!("/data/{name}")).and_then(Value::as_str);
        match (field("id"), field("effect")) {
            (Some(id), Some(effect)) => Ok((ApprovalId(id.to_owned()), effect.to_owned())),
            _ => Err(BackendError::Other(
                "opencode permission.create returned no effect".into(),
            )),
        }
    }

    /// Replies `always` to a permission, saving a grant for the whole repository the way
    /// OpenCode's own clients do. FTLL never sends it; tests use it to seed such a grant.
    pub async fn always_allow(&self, session: &SessionId, approval: &ApprovalId) -> Result<()> {
        let path = format!("/api/session/{session}/permission/{approval}/reply");
        let request = self
            .request(Method::POST, &path)
            .json(&json!({ "decision": "always" }));
        self.answer("permission.reply", approval, request).await
    }

    /// A subagent session under `parent`, as OpenCode's subagent tool starts one.
    pub async fn create_child(&self, parent: &SessionId) -> Result<SessionId> {
        let request = self
            .request(Method::POST, "/api/session")
            .json(&json!({ "parentID": parent.0, "agent": "general" }));
        let reply: Value = self
            .send("session.create", request)
            .await
            .map_err(Failure::into_error)?
            .bounded_json()
            .await
            .map_err(|e| BackendError::Other(format!("opencode session.create: {e}")))?;
        reply
            .pointer("/data/id")
            .and_then(Value::as_str)
            .map(|id| SessionId(id.to_owned()))
            .ok_or_else(|| BackendError::Other("opencode session.create returned no id".into()))
    }

    /// The sessions directly under `session`, every page of them.
    async fn children(&self, session: &str, budget: &mut usize) -> Result<Vec<Child>> {
        let mut children = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut query = vec![("parentID", session.to_owned())];
            match &cursor {
                // A cursor carries its own page size; OpenCode rejects both together.
                Some(cursor) => query.push(("cursor", cursor.clone())),
                None => query.push(("limit", PAGE.to_owned())),
            }
            let request = self.request(Method::GET, "/api/session").query(&query);
            let page: Value = self
                .send("session.list", request)
                .await
                .map_err(Failure::into_error)?
                .bounded_json()
                .await
                .map_err(|e| BackendError::Other(format!("opencode session.list: {e}")))?;
            let list = page
                .get("data")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            for info in &list {
                let Some(id) = info.get("id").and_then(Value::as_str) else {
                    continue;
                };
                *budget = budget.checked_sub(1).ok_or_else(|| {
                    BackendError::Other(format!("more than {MAX_SESSIONS} sessions under one thread"))
                })?;
                let name = ["agent", "title"]
                    .iter()
                    .find_map(|key| info.get(*key).and_then(Value::as_str))
                    .unwrap_or("subagent");
                children.push(Child {
                    id: id.to_owned(),
                    parent: session.to_owned(),
                    name: name.to_owned(),
                });
            }
            cursor = page
                .pointer("/cursor/next")
                .and_then(Value::as_str)
                .map(str::to_owned);
            if list.is_empty() || cursor.is_none() {
                return Ok(children);
            }
        }
    }

    /// Every session under `root`, parents before children, or an error rather than part of it,
    /// within [`TREE_DEADLINE`] in all.
    async fn tree(&self, root: &SessionId) -> Result<Vec<Child>> {
        let walk = async {
            let mut budget = MAX_SESSIONS;
            let mut found: Vec<Child> = Vec::new();
            let mut next = vec![root.0.clone()];
            let mut seen = HashSet::new();
            while let Some(session) = next.pop() {
                if !seen.insert(session.clone()) {
                    continue;
                }
                for child in self.children(&session, &mut budget).await? {
                    next.push(child.id.clone());
                    found.push(child);
                }
            }
            Ok(found)
        };
        tokio::time::timeout(TREE_DEADLINE, walk)
            .await
            .unwrap_or_else(|_| {
                Err(BackendError::Other(
                    "reading the subagent sessions took too long".into(),
                ))
            })
    }

    /// The session under `root` (or `root` itself) where `kind` request `id` waits, found by
    /// reading the tree: for a request the thread's task never saw.
    pub async fn find_asker(&self, root: &SessionId, kind: &str, id: &ApprovalId) -> Result<SessionId> {
        let mut sessions = vec![root.0.clone()];
        sessions.extend(self.tree(root).await?.into_iter().map(|child| child.id));
        for session in sessions {
            let path = format!("/api/session/{session}/{kind}/{id}");
            match self.send("request.get", self.request(Method::GET, &path)).await {
                Ok(_) => return Ok(SessionId(session)),
                Err(Failure::Status(StatusCode::NOT_FOUND, _)) => {}
                Err(failure) => return Err(failure.into_error()),
            }
        }
        Err(BackendError::RequestGone(id.clone()))
    }

    /// Whether `kind` request `id` still waits in `asker`, the session that asked it.
    pub async fn request_waits(&self, asker: &SessionId, kind: &str, id: &ApprovalId) -> Result<bool> {
        let path = format!("/api/session/{asker}/{kind}/{id}");
        let response = match self.send("request.get", self.request(Method::GET, &path)).await {
            Err(Failure::Status(StatusCode::NOT_FOUND, _)) => return Ok(false),
            other => other.map_err(Failure::into_error)?,
        };
        if kind != "form" {
            return Ok(true);
        }
        let form: Value = response
            .bounded_json()
            .await
            .map_err(|e| BackendError::Other(format!("opencode form.get: {e}")))?;
        Ok(form.pointer("/data/state/status").and_then(Value::as_str) == Some("pending"))
    }

    /// Every subagent session under `root`, as OpenCode lists them now.
    pub async fn subagents(&self, root: &SessionId) -> Result<Vec<SessionId>> {
        Ok(self
            .tree(root)
            .await?
            .into_iter()
            .map(|child| SessionId(child.id))
            .collect())
    }

    /// Stops subagent sessions `children`, retrying each a few times. Tries them all, and fails
    /// naming how many it couldn't stop; the root's own run is stopped by its caller.
    pub async fn interrupt_children(&self, children: Vec<SessionId>) -> Result<()> {
        let mut left: Vec<String> = children.into_iter().map(|child| child.0).collect();
        for attempt in 0..STOP_ATTEMPTS {
            if attempt > 0 {
                tokio::time::sleep(STOP_RETRY).await;
            }
            let stops = left.into_iter().map(|child| async move {
                let path = format!("/api/session/{child}/interrupt");
                match self
                    .send("session.interrupt", self.request(Method::POST, &path))
                    .await
                {
                    Ok(_) => None,
                    Err(failure) => {
                        tracing::warn!(%child, error = %failure.into_error(), "could not stop a subagent; will retry");
                        Some(child)
                    }
                }
            });
            left = futures_util::stream::iter(stops)
                .buffer_unordered(STOPS_AT_ONCE)
                .filter_map(std::future::ready)
                .collect()
                .await;
            if left.is_empty() {
                return Ok(());
            }
        }
        Err(BackendError::Other(format!(
            "could not stop {} subagent session(s); stop again to retry",
            left.len()
        )))
    }

    /// Replies to permission `approval` in `asker`, the session that asked. `Always` lets this
    /// request through: FTLL keeps the grant itself.
    pub async fn reply_permission_at(
        &self,
        asker: &SessionId,
        approval: &ApprovalId,
        decision: ApprovalDecision,
    ) -> Result<()> {
        let body = match decision {
            ApprovalDecision::Once | ApprovalDecision::Always => json!({ "decision": "once" }),
            ApprovalDecision::Reject => json!({ "decision": "reject", "message": DECLINED }),
        };
        let path = format!("/api/session/{asker}/permission/{approval}/reply");
        let request = self.request(Method::POST, &path).json(&body);
        self.answer("permission.reply", approval, request).await
    }

    /// Answers permission `approval`, asked in `root` or a subagent under it.
    pub async fn answer_permission(
        &self,
        root: &SessionId,
        approval: &ApprovalId,
        decision: ApprovalDecision,
    ) -> Result<()> {
        let asker = self.find_asker(root, "permission", approval).await?;
        self.reply_permission_at(&asker, approval, decision).await
    }

    /// Replies to form `request` in `asker`, the session that asked, or cancels it when `answers`
    /// is `None`.
    pub async fn answer_form_at(
        &self,
        asker: &SessionId,
        request: &ApprovalId,
        answers: Option<Answers>,
    ) -> Result<()> {
        let path = format!("/api/session/{asker}/form/{request}");
        let Some(answers) = answers else {
            let cancel = self
                .request(Method::DELETE, &path)
                .query(&[("message", DISMISSED)]);
            return self.answer("form.cancel", request, cancel).await;
        };
        let response = self.send("form.get", self.request(Method::GET, &path)).await;
        let form = match response {
            Err(Failure::Status(StatusCode::NOT_FOUND, _)) => {
                return Err(BackendError::RequestGone(request.clone()));
            }
            other => other.map_err(Failure::into_error)?,
        };
        let form: Value = form
            .bounded_json()
            .await
            .map_err(|e| BackendError::Other(format!("opencode form.get: {e}")))?;
        if form.pointer("/data/state/status").and_then(Value::as_str) != Some("pending") {
            return Err(BackendError::RequestGone(request.clone()));
        }
        let answer = form_answer(form.get("data").unwrap_or(&Value::Null), &answers);
        let reply = self
            .request(Method::POST, &format!("{path}/reply"))
            .json(&json!({ "answer": answer }));
        self.answer("form.reply", request, reply).await
    }

    /// What waits on the user in `root` and every session under it, and which of those sessions
    /// are still working.
    pub async fn pending(&self, root: &SessionId) -> Result<Pending> {
        let children = self.tree(root).await?;
        let active = self.active_sessions().await?;
        let mut pending = Pending {
            children: children
                .iter()
                .map(|child| (child.id.clone(), child.parent.clone(), child.name.clone()))
                .collect(),
            busy: children
                .iter()
                .any(|child| active.contains(&SessionId(child.id.clone()))),
            working: children
                .iter()
                .filter(|child| active.contains(&SessionId(child.id.clone())))
                .map(|child| child.id.clone())
                .collect(),
            ..Pending::default()
        };
        let sessions = std::iter::once(root.0.clone()).chain(children.into_iter().map(|child| child.id));
        for session in sessions {
            for (kind, into) in [
                ("permission", &mut pending.permissions),
                ("form", &mut pending.forms),
            ] {
                let path = format!("/api/session/{session}/{kind}");
                let reply: Value = self
                    .send("request.list", self.request(Method::GET, &path))
                    .await
                    .map_err(Failure::into_error)?
                    .bounded_json()
                    .await
                    .map_err(|e| BackendError::Other(format!("opencode {kind}.list: {e}")))?;
                into.extend(
                    reply
                        .get("data")
                        .and_then(Value::as_array)
                        .cloned()
                        .unwrap_or_default(),
                );
            }
        }
        Ok(pending)
    }

    /// Sends an answer; OpenCode's "not found" and "already settled" mean nobody waits for it.
    async fn answer(
        &self,
        operation: &str,
        request: &ApprovalId,
        builder: reqwest::RequestBuilder,
    ) -> Result<()> {
        match self.send(operation, builder).await {
            Ok(_) => Ok(()),
            Err(Failure::Status(StatusCode::NOT_FOUND | StatusCode::CONFLICT, _)) => {
                Err(BackendError::RequestGone(request.clone()))
            }
            Err(failure) => Err(failure.into_error()),
        }
    }

    async fn send(
        &self,
        operation: &str,
        builder: reqwest::RequestBuilder,
    ) -> Result<reqwest::Response, Failure> {
        let response = builder
            .send()
            .await
            .map_err(|e| Failure::Other(format!("opencode {operation}: {}", e.without_url())))?;
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        let body: String = response
            .text()
            .await
            .unwrap_or_default()
            .chars()
            .take(400)
            .collect();
        Err(Failure::Status(
            status,
            format!("opencode {operation} returned HTTP {}: {body}", status.as_u16()),
        ))
    }
}

struct Child {
    id: String,
    parent: String,
    name: String,
}

enum Failure {
    Status(StatusCode, String),
    Other(String),
}

impl Failure {
    fn into_error(self) -> BackendError {
        match self {
            Failure::Status(_, message) | Failure::Other(message) => BackendError::Other(message),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_form_answer_lists_multiselects_and_joins_the_rest() {
        let form = json!({"fields": [
            {"key": "q0", "type": "string"},
            {"key": "q1", "type": "multiselect"},
            {"key": "q2", "type": "multiselect"},
            {"key": "q3", "type": "string"},
        ]});
        let answers = Answers::from([
            ("q0".to_owned(), vec!["Green".to_owned(), " teal ".to_owned()]),
            ("q1".to_owned(), vec!["Apple".to_owned(), "Plum".to_owned()]),
            ("q2".to_owned(), vec![]),
        ]);
        assert_eq!(
            form_answer(&form, &answers),
            json!({"q0": "Green, teal", "q1": ["Apple", "Plum"], "q2": []}),
            "an empty multiselect answers none; an unanswered field is left out"
        );
    }
}
