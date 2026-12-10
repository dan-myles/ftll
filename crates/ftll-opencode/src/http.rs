//! The slice of OpenCode 2's HTTP API that FTLL uses. The full spec for the pinned version is in
//! `openapi/`.

use base64::Engine;
use ftll_backend::{BackendError, Result, SessionId};
use std::collections::HashSet;
use std::time::Duration;

use reqwest::{Method, RequestBuilder, Response};
use serde_json::{Value, json};

/// OpenCode 2 accepts only HTTP Basic auth, always with this user name.
const USER: &str = "opencode";

/// The most of an error response's body FTLL reads, for the error message.
const ERROR_BODY_LIMIT: usize = 4096;
/// Messages per page when reading a run back.
const MESSAGE_PAGE: u32 = 50;
/// Pages read back at most, so a run with no prompt in reach can't page forever.
pub const MESSAGE_PAGES: usize = 100;
/// Recovery: bytes one paged read takes in all, at most; past it, the read stops as at the page
/// limit.
pub const HISTORY_BYTES: usize = 128 * 1024 * 1024;
/// Recovery: bytes one response body may have, at most.
pub const RESPONSE_BYTES: usize = 64 * 1024 * 1024;
/// Recovery: bytes a sequence-number read may have (it is one marker), at most.
const LOG_BYTES: usize = 1024 * 1024;

/// The one OpenCode version FTLL drives.
pub const OPENCODE_VERSION: &str = "2.4.6";

/// A free model on OpenCode's built-in provider that needs no credentials.
pub const FALLBACK_MODEL: &str = "opencode/big-pickle";

/// How long FTLL waits on OpenCode. Nothing waits forever: a stuck server becomes an error.
#[derive(Debug, Clone, Copy)]
pub struct Deadlines {
    pub connect: Duration,
    /// A whole ordinary request, body included.
    pub request: Duration,
    /// Until the event stream's response headers arrive.
    pub subscribe: Duration,
}

impl Default for Deadlines {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(5),
            request: Duration::from_secs(30),
            subscribe: Duration::from_secs(10),
        }
    }
}

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base: String,
    authorization: String,
    deadlines: Deadlines,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

fn http_error(operation: &str, error: reqwest::Error) -> BackendError {
    BackendError::Other(format!("opencode {operation}: {}", error.without_url()))
}

/// Recovery: `response`'s body, refused once it passes `limit` bytes (a body that claims more is
/// refused before it is read).
pub(crate) async fn bounded_body(operation: &str, mut response: Response, limit: usize) -> Result<Vec<u8>> {
    let too_large = || {
        BackendError::Other(format!(
            "opencode {operation}: the answer is larger than {limit} bytes"
        ))
    };
    if response
        .content_length()
        .is_some_and(|length| length > limit as u64)
    {
        return Err(too_large());
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| http_error(operation, e))? {
        if body.len() + chunk.len() > limit {
            return Err(too_large());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// Recovery: reads a response's JSON body within [`RESPONSE_BYTES`].
pub(crate) trait BoundedJson {
    async fn bounded_json<T: serde::de::DeserializeOwned>(self) -> std::result::Result<T, String>;
}

impl BoundedJson for Response {
    async fn bounded_json<T: serde::de::DeserializeOwned>(self) -> std::result::Result<T, String> {
        let body = bounded_body("response", self, RESPONSE_BYTES)
            .await
            .map_err(|error| error.to_string())?;
        serde_json::from_slice(&body).map_err(|error| error.to_string())
    }
}

/// Splits `provider/model` into OpenCode's `Model.Ref`.
pub fn model_ref(model: &str) -> Result<Value> {
    match model.split_once('/') {
        Some((provider, id)) if !provider.is_empty() && !id.is_empty() => {
            Ok(json!({ "providerID": provider, "id": id }))
        }
        _ => Err(BackendError::Other(format!(
            "model {model:?} is not in provider/model form"
        ))),
    }
}

impl Client {
    pub fn new(base: String, password: &str) -> Self {
        Self::with_deadlines(base, password, Deadlines::default())
    }

    pub fn with_deadlines(base: String, password: &str, deadlines: Deadlines) -> Self {
        // UTF-8, as OpenCode requires; the password is generated ASCII anyway.
        let token = base64::engine::general_purpose::STANDARD.encode(format!("{USER}:{password}"));
        Self {
            http: reqwest::Client::builder()
                .no_proxy()
                .connect_timeout(deadlines.connect)
                .build()
                .expect("an HTTP client with no TLS builds"),
            base,
            authorization: format!("Basic {token}"),
            deadlines,
        }
    }

    /// The server's address, for logs.
    pub fn base(&self) -> &str {
        &self.base
    }

    pub fn deadlines(&self) -> Deadlines {
        self.deadlines
    }

    /// An ordinary request, bounded by [`Deadlines::request`].
    pub(crate) fn request(&self, method: Method, path: &str) -> RequestBuilder {
        self.unbounded(method, path).timeout(self.deadlines.request)
    }

    /// A request with no overall deadline, for the event stream.
    fn unbounded(&self, method: Method, path: &str) -> RequestBuilder {
        self.http
            .request(method, format!("{}{path}", self.base))
            .header(reqwest::header::AUTHORIZATION, &self.authorization)
    }

    /// Passes a successful response through; turns any other into an error quoting the start of
    /// its body. The body read stops at [`ERROR_BODY_LIMIT`] bytes and never outlasts
    /// [`Deadlines::request`], so a server that sends headers and then stalls can't hold FTLL up.
    async fn check(&self, operation: &str, mut response: Response) -> Result<Response> {
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        let mut body = Vec::new();
        let read = async {
            while body.len() < ERROR_BODY_LIMIT {
                match response.chunk().await {
                    Ok(Some(chunk)) => body.extend_from_slice(&chunk),
                    _ => break,
                }
            }
        };
        let _ = tokio::time::timeout(self.deadlines.request, read).await;
        body.truncate(ERROR_BODY_LIMIT);
        let body = String::from_utf8_lossy(&body);
        Err(BackendError::Other(format!(
            "opencode {operation} returned HTTP {}: {}",
            status.as_u16(),
            body.trim()
        )))
    }

    /// Like [`Self::json`], but `None` when OpenCode answers 404: what was asked about is gone.
    pub(crate) async fn json_or_gone(
        &self,
        operation: &str,
        request: RequestBuilder,
    ) -> Result<Option<Value>> {
        Ok(self
            .sized_json_or_gone(operation, request)
            .await?
            .map(|(value, _)| value))
    }

    /// As [`Self::json_or_gone`], with the body's size.
    async fn sized_json_or_gone(
        &self,
        operation: &str,
        request: RequestBuilder,
    ) -> Result<Option<(Value, usize)>> {
        let response = request.send().await.map_err(|e| http_error(operation, e))?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let response = self.check(operation, response).await?;
        let body = bounded_body(operation, response, RESPONSE_BYTES).await?;
        let value = serde_json::from_slice(&body)
            .map_err(|e| BackendError::Other(format!("opencode {operation}: {e}")))?;
        Ok(Some((value, body.len())))
    }

    pub(crate) async fn json(&self, operation: &str, request: RequestBuilder) -> Result<Value> {
        let response = request.send().await.map_err(|e| http_error(operation, e))?;
        let response = self.check(operation, response).await?;
        let body = bounded_body(operation, response, RESPONSE_BYTES).await?;
        serde_json::from_slice(&body).map_err(|e| BackendError::Other(format!("opencode {operation}: {e}")))
    }

    // Settings and providers
    /// Sends a request whose answer has no body: `false` when OpenCode answers 404.
    pub(crate) async fn no_content(&self, operation: &str, request: RequestBuilder) -> Result<bool> {
        let response = request.send().await.map_err(|e| http_error(operation, e))?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(false);
        }
        self.check(operation, response).await.map(|_| true)
    }

    /// The server's version. Fails unless it is an OpenCode 2 server that accepts our password.
    pub async fn version(&self) -> Result<String> {
        let info = self
            .json("server.info", self.request(Method::GET, "/api/info"))
            .await?;
        let version = info.get("version").and_then(Value::as_str).unwrap_or_default();
        // Recovery depends on this version's events and status exactly: nothing else is accepted.
        if version != OPENCODE_VERSION {
            return Err(BackendError::Other(format!(
                "FTLL needs OpenCode {OPENCODE_VERSION}, found version {version:?}"
            )));
        }
        Ok(version.to_owned())
    }

    /// OpenCode's configured default model for `directory`, if it has one.
    pub async fn default_model(&self, directory: &str) -> Result<Option<Value>> {
        let request = self
            .request(Method::GET, "/api/model/default")
            .query(&[("location[directory]", directory)]);
        let reply = self.json("model.default", request).await?;
        Ok(reply.get("data").filter(|data| !data.is_null()).cloned())
    }

    /// Creates a session on `model`; with none, on OpenCode's default, or [`FALLBACK_MODEL`] when
    /// OpenCode has no default (a fresh install), since a session without a model can't run.
    pub async fn create_session(&self, directory: &str, model: Option<&str>) -> Result<SessionId> {
        // Approvals: every session asks FTLL before acting, and its subagents copy that.
        let mut body = json!({
            "location": { "directory": directory },
            "permissions": crate::approvals::fixed_rules(),
        });
        match model {
            Some(model) => body["model"] = model_ref(model)?,
            None if self.default_model(directory).await?.is_none() => {
                body["model"] = model_ref(FALLBACK_MODEL)?;
            }
            None => {}
        }
        let created = self
            .json(
                "session.create",
                self.request(Method::POST, "/api/session").json(&body),
            )
            .await?;
        let id = created
            .pointer("/data/id")
            .and_then(Value::as_str)
            .ok_or_else(|| BackendError::Other("opencode session.create returned no id".into()))?;
        Ok(SessionId(id.to_owned()))
    }

    /// Sends `text` under the client-chosen message id `id`, which OpenCode keeps as the prompt's
    /// inbox id and user message id. A retry with the same id is answered with the first
    /// admission, never a second prompt, and wakes the session.
    ///
    /// Like every request whose effect can land after FTLL stops waiting (an interrupt, a
    /// withdrawal), it has no overall deadline: its answer comes, or its connection (or its
    /// server) dies.
    pub async fn prompt(&self, session: &SessionId, id: &str, text: &str) -> Result<()> {
        let path = format!("/api/session/{session}/prompt");
        self.json(
            "session.prompt",
            self.unbounded(Method::POST, &path)
                .json(&json!({ "id": id, "text": text })),
        )
        .await
        .map(drop)
    }

    /// The session's current durable event sequence number, from the `log.synced` marker of its
    /// event log (which stock `opencode serve` doesn't otherwise fill). `None` before any event.
    pub async fn session_seq(&self, session: &SessionId) -> Result<Option<u64>> {
        let path = format!("/api/experimental/session/{session}/log");
        let request = self
            .request(Method::GET, &path)
            .query(&[("after", "9007199254740991"), ("follow", "false")])
            .header(reqwest::header::ACCEPT, "text/event-stream");
        let response = request.send().await.map_err(|e| http_error("session.log", e))?;
        let response = self.check("session.log", response).await?;
        let body = bounded_body("session.log", response, LOG_BYTES).await?;
        let body = String::from_utf8_lossy(&body);
        for line in body.lines() {
            let Some(data) = line.strip_prefix("data:") else {
                continue;
            };
            let Ok(item) = serde_json::from_str::<Value>(data.trim()) else {
                continue;
            };
            if item.get("type").and_then(Value::as_str) == Some("log.synced") {
                return Ok(item.get("seq").and_then(Value::as_u64));
            }
        }
        Err(BackendError::Other(
            "opencode session.log ended without log.synced".into(),
        ))
    }

    /// Whether a running execution was stopped. Prompts others steered into it still go on
    /// (`resume`); only what is running stops. No overall deadline (see [`Client::prompt`]).
    ///
    /// Recovery: [`BackendError::InDoubt`] when the request went out and its answer was lost, so
    /// OpenCode may still act on it. Any other error is settled: the request never reached
    /// OpenCode (it couldn't connect), or OpenCode answered it.
    pub async fn interrupt(&self, session: &SessionId) -> Result<bool> {
        const OPERATION: &str = "session.interrupt";
        let path = format!("/api/session/{session}/interrupt");
        let request = self.unbounded(Method::POST, &path).query(&[("resume", "true")]);
        let in_doubt = |error: reqwest::Error| {
            if error.is_connect() {
                return http_error(OPERATION, error);
            }
            tracing::warn!(%session, error = %error.without_url(), "an interrupt went out and its answer was lost");
            BackendError::InDoubt
        };
        let response = request.send().await.map_err(in_doubt)?;
        let response = self.check(OPERATION, response).await?;
        // Answered, so its effect is done; a body that can't be read only hides what it was.
        let reply: Value = response.json().await.map_err(|e| http_error(OPERATION, e))?;
        Ok(reply.get("interrupted").and_then(Value::as_bool).unwrap_or(false))
    }

    /// Withdraws prompt `id` if OpenCode hasn't taken it into its work yet. Whether it was shows
    /// in the session's events: `session.inbox.cancelled` or `session.inbox.delivered`. No overall
    /// deadline (see [`Client::prompt`]).
    pub async fn cancel_prompt(&self, session: &SessionId, id: &str) -> Result<()> {
        let path = format!("/api/session/{session}/inbox/{id}");
        let response = self
            .unbounded(Method::DELETE, &path)
            .send()
            .await
            .map_err(|e| http_error("session.inbox.cancel", e))?;
        self.check("session.inbox.cancel", response).await.map(drop)
    }

    // Sidebar & thread management

    pub async fn delete_session(&self, session: &SessionId) -> Result<()> {
        let path = format!("/api/session/{session}");
        let response = self
            .request(Method::DELETE, &path)
            .send()
            .await
            .map_err(|e| http_error("session.remove", e))?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            // Already gone is what deleting wanted.
            return Ok(());
        }
        self.check("session.remove", response).await.map(drop)
    }

    /// The ids of the session's user messages, oldest first.
    pub async fn user_messages(&self, session: &SessionId) -> Result<Vec<String>> {
        let path = format!("/api/session/{session}/message");
        let mut ids = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let mut request = self
                .request(Method::GET, &path)
                .query(&[("type", "user"), ("limit", "200")]);
            request = match &cursor {
                Some(cursor) => request.query(&[("cursor", cursor)]),
                None => request.query(&[("order", "asc")]),
            };
            let page = self.json("session.message.list", request).await?;
            let data = page.get("data").and_then(Value::as_array);
            ids.extend(
                data.into_iter()
                    .flatten()
                    .filter_map(|message| message.get("id").and_then(Value::as_str))
                    .map(str::to_owned),
            );
            match page.pointer("/cursor/next").and_then(Value::as_str) {
                Some(next) if data.is_some_and(|d| !d.is_empty()) => cursor = Some(next.to_owned()),
                _ => return Ok(ids),
            }
        }
    }

    /// A child session with the history before message `before`, or all of it.
    pub async fn fork_session(&self, session: &SessionId, before: Option<&str>) -> Result<SessionId> {
        let path = format!("/api/session/{session}/fork");
        let forked = self
            .json(
                "session.fork",
                self.request(Method::POST, &path)
                    .json(&json!({ "before": before })),
            )
            .await?;
        let id = forked
            .pointer("/data/id")
            .and_then(Value::as_str)
            .ok_or_else(|| BackendError::Other("opencode session.fork returned no id".into()))?;
        Ok(SessionId(id.to_owned()))
    }

    pub async fn set_title(&self, session: &SessionId, title: &str) -> Result<()> {
        let path = format!("/api/session/{session}");
        let response = self
            .request(Method::PATCH, &path)
            .json(&json!({ "title": title }))
            .send()
            .await
            .map_err(|e| http_error("session.update", e))?;
        self.check("session.update", response).await.map(drop)
    }

    /// Text from the session's model with its context, without adding to its history.
    pub async fn generate(&self, session: &SessionId, prompt: &str) -> Result<String> {
        let path = format!("/api/session/{session}/generate");
        let reply = self
            .json(
                "session.generate",
                self.request(Method::POST, &path)
                    .json(&json!({ "prompt": prompt })),
            )
            .await?;
        reply
            .pointer("/data/text")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| BackendError::Other("opencode session.generate returned no text".into()))
    }

    /// Opens the event stream. OpenCode doesn't replay it, so open it before prompting. Only
    /// opening is bounded ([`Deadlines::subscribe`]); the stream itself runs until it ends.
    /// A running shell's output from byte `cursor`, and the cursor to read from next.
    pub async fn shell_output(
        &self,
        shell: &str,
        directory: Option<&str>,
        cursor: u64,
    ) -> Result<(String, u64)> {
        let mut request = self
            .request(Method::GET, &format!("/api/shell/{shell}/output"))
            .query(&[("cursor", cursor.to_string())]);
        if let Some(directory) = directory {
            request = request.query(&[("location[directory]", directory)]);
        }
        let reply = self.json("shell.output", request).await?;
        let output = reply
            .pointer("/data/output")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let next = reply
            .pointer("/data/cursor")
            .and_then(Value::as_u64)
            .unwrap_or(cursor);
        Ok((output.to_owned(), next))
    }

    /// Opens the event stream. OpenCode doesn't replay it, so open it before prompting. Opening,
    /// including reading an error response, is bounded by [`Deadlines::subscribe`]; the stream
    /// itself runs until it ends.
    pub async fn events(&self) -> Result<Response> {
        let request = self
            .unbounded(Method::GET, "/api/event")
            .header(reqwest::header::ACCEPT, "text/event-stream");
        let open = async {
            let response = request
                .send()
                .await
                .map_err(|e| http_error("event.subscribe", e))?;
            self.check("event.subscribe", response).await
        };
        tokio::time::timeout(self.deadlines.subscribe, open)
            .await
            .map_err(|_| BackendError::Other("opencode event.subscribe timed out".into()))?
    }

    /// Sessions OpenCode is running right now.
    pub async fn active_sessions(&self) -> Result<HashSet<SessionId>> {
        let active = self
            .json("session.active", self.request(Method::GET, "/api/session/active"))
            .await?;
        let ids = active.get("data").and_then(Value::as_object);
        Ok(ids
            .map(|ids| ids.keys().map(|id| SessionId(id.clone())).collect())
            .unwrap_or_default())
    }

    /// Whether `session` is a child session, and of which parent.
    pub async fn session_parent(&self, session: &str) -> Result<crate::routes::Lookup> {
        use crate::routes::Lookup;
        let path = format!("/api/session/{session}");
        let Some(info) = self
            .json_or_gone("session.get", self.request(Method::GET, &path))
            .await?
        else {
            return Ok(Lookup::Gone);
        };
        Ok(match info.pointer("/data/parentID").and_then(Value::as_str) {
            Some(parent) => Lookup::Child(parent.to_owned()),
            None => Lookup::Root,
        })
    }

    /// A session's messages, newest first, back to and including the message `stop`, or the newest
    /// idle marker (the end of the last busy period) when `stop` is `None`.
    pub async fn messages_back_to(&self, session: &SessionId, stop: Option<&str>) -> Result<Vec<Value>> {
        Ok(self.history_back_to(session, stop).await?.0)
    }

    /// As [`Self::messages_back_to`], and whether it got there, rather than stopping at the page
    /// or byte limit.
    pub async fn history_back_to(
        &self,
        session: &SessionId,
        stop: Option<&str>,
    ) -> Result<(Vec<Value>, bool)> {
        let reached = |m: &Value| match stop {
            Some(stop) => m.get("id").and_then(Value::as_str) == Some(stop),
            None => m.get("type").and_then(Value::as_str) == Some("idle"),
        };
        self.pages(session, reached)
            .await?
            .ok_or_else(|| BackendError::Other(format!("opencode has no session {session}")))
    }

    /// A session's whole history, newest first, and whether it really is whole: reading stops
    /// after [`MESSAGE_PAGES`] pages or [`HISTORY_BYTES`]. `None` if the session is gone.
    pub async fn messages_all(&self, session: &SessionId) -> Result<Option<(Vec<Value>, bool)>> {
        self.pages(session, |_| false).await
    }

    /// A session's messages, newest first, page by page until a page holds one `reached` picks
    /// or there are no more; whether that happened (rather than the page limit), and `None` if the
    /// session is gone.
    async fn pages(
        &self,
        session: &SessionId,
        reached: impl Fn(&Value) -> bool,
    ) -> Result<Option<(Vec<Value>, bool)>> {
        let path = format!("/api/session/{session}/message");
        let mut messages = Vec::new();
        let mut cursor: Option<String> = None;
        let mut bytes = 0;
        for _ in 0..MESSAGE_PAGES {
            let mut query = vec![("limit", MESSAGE_PAGE.to_string())];
            match &cursor {
                // A cursor carries its own order; OpenCode rejects both together.
                Some(cursor) => query.push(("cursor", cursor.clone())),
                None => query.push(("order", "desc".to_owned())),
            }
            let request = self.request(Method::GET, &path).query(&query);
            let Some((page, size)) = self.sized_json_or_gone("session.message.list", request).await? else {
                return Ok(None);
            };
            bytes += size;
            let data = page
                .get("data")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let found = data.iter().any(&reached);
            messages.extend(data);
            cursor = page
                .pointer("/cursor/next")
                .and_then(Value::as_str)
                .map(str::to_owned);
            if found || cursor.is_none() {
                return Ok(Some((messages, true)));
            }
            if bytes > HISTORY_BYTES {
                break;
            }
        }
        Ok(Some((messages, false)))
    }

    /// The session's title.
    pub async fn session_title(&self, session: &SessionId) -> Result<Option<String>> {
        let path = format!("/api/session/{session}");
        let info = self.json("session.get", self.request(Method::GET, &path)).await?;
        Ok(info
            .pointer("/data/title")
            .and_then(Value::as_str)
            .map(str::to_owned))
    }

    /// The ids of prompts admitted to the session but not yet taken into its work.
    pub async fn pending_prompts(&self, session: &SessionId) -> Result<Vec<String>> {
        let path = format!("/api/session/{session}/inbox");
        let list = self
            .json("session.inbox.list", self.request(Method::GET, &path))
            .await?;
        Ok(list
            .get("data")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.get("id").and_then(Value::as_str).map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default())
    }

    /// A session's permission requests still waiting for an answer.
    pub async fn pending_permissions(&self, session: &SessionId) -> Result<Vec<Value>> {
        let path = format!("/api/session/{session}/permission");
        let list = self
            .json("session.permission.list", self.request(Method::GET, &path))
            .await?;
        Ok(list
            .get("data")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default())
    }
}
