//! A small MCP client, for the commander's own calls: listing a catalog entry's tools
//! (`catalog.test`), registering an entry in Executor, and the gateway's stdio bridge.
//!
//! - [`Http`]: MCP's streamable HTTP transport. Each request is one `POST`; the answer is JSON or
//!   an event stream holding it. The session id the server gives on `initialize` goes on every
//!   later request.
//! - [`Stdio`]: a server started as a process, speaking newline-delimited JSON-RPC on its stdin
//!   and stdout. Requests it makes of the client (sampling, roots, elicitation) are answered with
//!   "method not found": the commander has no model and no person to ask.
//!
//! Every request has a deadline; every answer is bounded.

use std::collections::HashMap;
use std::path::Path;
use std::process::Stdio as Piped;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ftll_protocol::catalog::{MAX_TOOLS, Tool};
use ftll_protocol::credential::Secret;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};
use tokio::sync::{Mutex as AsyncMutex, oneshot};

/// The MCP version the commander speaks.
pub const PROTOCOL: &str = "2025-06-18";
/// The largest answer read.
pub const MAX_ANSWER: usize = 16 * 1024 * 1024;
/// How long a server has to answer `initialize`.
pub const START: Duration = Duration::from_secs(60);

fn client_info() -> Value {
    json!({ "name": "ftll", "version": env!("CARGO_PKG_VERSION") })
}

fn initialize_params() -> Value {
    json!({ "protocolVersion": PROTOCOL, "capabilities": {}, "clientInfo": client_info() })
}

/// The `result` of a JSON-RPC answer, or its error as a sentence.
pub fn result(answer: Value) -> Result<Value, String> {
    if let Some(error) = answer.get("error") {
        let message = error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("an error without a message");
        return Err(message.to_owned());
    }
    answer
        .get("result")
        .cloned()
        .ok_or_else(|| "the server answered without a result".to_owned())
}

/// The tools a `tools/list` result names, at most [`MAX_TOOLS`].
pub fn tools(listed: &Value) -> Vec<Tool> {
    listed
        .get("tools")
        .and_then(Value::as_array)
        .map(|tools| {
            tools
                .iter()
                .take(MAX_TOOLS)
                .filter_map(|tool| {
                    Some(Tool {
                        name: tool.get("name")?.as_str()?.to_owned(),
                        description: tool
                            .get("description")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .chars()
                            .take(500)
                            .collect(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

// HTTP

/// A session with an MCP server over streamable HTTP.
pub struct Http {
    client: reqwest::Client,
    url: String,
    headers: Vec<(String, String)>,
    secrets: Vec<Secret>,
    session: Option<String>,
    next: u64,
}

impl Http {
    /// Connects to `url`, sending `headers` (already resolved) with every request, and runs the
    /// `initialize` handshake.
    pub async fn connect(
        client: &reqwest::Client,
        url: &str,
        headers: Vec<(String, String)>,
        secrets: Vec<Secret>,
    ) -> Result<(Self, Value), String> {
        let mut http = Self {
            client: client.clone(),
            url: url.to_owned(),
            headers,
            secrets,
            session: None,
            next: 1,
        };
        let info = http.request("initialize", initialize_params(), START).await?;
        http.notify("notifications/initialized").await?;
        Ok((http, info))
    }

    /// Sends request `method` and returns its result.
    pub async fn request(
        &mut self,
        method: &str,
        params: Value,
        deadline: Duration,
    ) -> Result<Value, String> {
        let id = self.next;
        self.next += 1;
        let message = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        let answer = self.post(&message, deadline).await?;
        let answer = answer.ok_or_else(|| format!("the server didn't answer {method}"))?;
        result(clean(answer, &self.secrets)?)
    }

    async fn notify(&mut self, method: &str) -> Result<(), String> {
        let message = json!({ "jsonrpc": "2.0", "method": method });
        self.post(&message, Duration::from_secs(30)).await.map(|_| ())
    }

    async fn post(&mut self, message: &Value, deadline: Duration) -> Result<Option<Value>, String> {
        let mut request = self
            .client
            .post(&self.url)
            .header("content-type", "application/json")
            .header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", PROTOCOL)
            .timeout(deadline)
            .body(message.to_string());
        for (name, value) in &self.headers {
            request = request.header(name.as_str(), value.as_str());
        }
        if let Some(session) = &self.session {
            request = request.header("mcp-session-id", session.as_str());
        }
        let response = request.send().await.map_err(|error| describe(&error))?;
        if let Some(session) = response
            .headers()
            .get("mcp-session-id")
            .and_then(|value| value.to_str().ok())
        {
            self.session = Some(session.to_owned());
        }
        let status = response.status();
        let stream = response
            .headers()
            .get("content-type")
            .and_then(|value| value.to_str().ok())
            .is_some_and(|kind| kind.starts_with("text/event-stream"));
        if status == reqwest::StatusCode::ACCEPTED {
            return Ok(None);
        }
        let body = read_bounded(response).await?;
        if !status.is_success() {
            if !self.secrets.is_empty() {
                return Err(format!("the server answered HTTP {status}"));
            }
            let text = String::from_utf8_lossy(&body);
            return Err(format!(
                "the server answered HTTP {status}: {}",
                text.chars().take(300).collect::<String>()
            ));
        }
        let id = message.get("id").cloned();
        if stream {
            return Ok(from_events(&body, id.as_ref()));
        }
        serde_json::from_slice(&body)
            .map(Some)
            .map_err(|error| format!("the server's answer isn't JSON: {error}"))
    }
}

/// A sentence for a request that failed, without the URL (which may hold a capability token).
pub fn describe(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        "the server took too long to answer".into()
    } else if error.is_connect() {
        "the server isn't reachable".into()
    } else {
        let mut error = error.to_string();
        // Its text names the URL, which may hold a capability token: keep only what precedes it.
        if let Some(at) = error.find(" for url (") {
            error.truncate(at);
        }
        error
    }
}

/// Normalize JSON escapes before masking. Withhold the reply if masking a short secret
/// changed a number or punctuation and the result is no longer JSON.
pub(super) fn clean(value: Value, secrets: &[Secret]) -> Result<Value, String> {
    if secrets.is_empty() {
        return Ok(value);
    }
    let raw = zeroize::Zeroizing::new(value.to_string());
    let masked = ftll_protocol::secret::scrub(&raw, secrets.iter().map(Secret::expose));
    serde_json::from_str(&masked).map_err(|_| "The server's reply contained a secret.".into())
}

pub(super) async fn read_bounded(mut response: reqwest::Response) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|error| describe(&error))? {
        if body.len() + chunk.len() > MAX_ANSWER {
            return Err(format!("the server's answer is over {MAX_ANSWER} bytes"));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// The JSON-RPC answer to `id` in an event stream's `data:` lines.
pub fn from_events(body: &[u8], id: Option<&Value>) -> Option<Value> {
    let text = String::from_utf8_lossy(body);
    let mut data = String::new();
    let mut found = None;
    let mut take = |data: &mut String| {
        if let Ok(value) = serde_json::from_str::<Value>(data)
            && (id.is_none() || value.get("id") == id)
            && (value.get("result").is_some() || value.get("error").is_some())
        {
            found = Some(value);
        }
        data.clear();
    };
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(rest.strip_prefix(' ').unwrap_or(rest));
        } else if line.is_empty() && !data.is_empty() {
            take(&mut data);
        }
    }
    if !data.is_empty() {
        take(&mut data);
    }
    found
}

// Stdio

type Waiting = Arc<Mutex<HashMap<u64, oneshot::Sender<Value>>>>;

/// A server started as a process. Dropping it kills the process.
pub struct Stdio {
    stdin: Arc<AsyncMutex<ChildStdin>>,
    waiting: Waiting,
    next: AtomicU64,
    child: AsyncMutex<Child>,
    pub(super) secrets: Arc<Vec<Secret>>,
    /// What the server answered `initialize`.
    pub info: Value,
}

impl Stdio {
    /// Starts `command` with `env` (already resolved) in `cwd`, its standard error appended to
    /// `log`, and runs the `initialize` handshake.
    pub async fn start(
        command: &[String],
        env: &[(String, String)],
        cwd: Option<&str>,
        log: &Path,
        secrets: Vec<Secret>,
    ) -> Result<Self, String> {
        let (program, args) = command
            .split_first()
            .ok_or_else(|| "the entry has no command".to_owned())?;
        // Stderr is arbitrary bytes. A server with a secret gets no log file at all.
        let stderr = if secrets.is_empty() {
            let path = log.to_owned();
            Piped::from(
                tokio::task::spawn_blocking(move || open_log(&path))
                    .await
                    .map_err(|error| error.to_string())?
                    .map_err(|error| format!("its log {}: {error}", log.display()))?,
            )
        } else {
            Piped::null()
        };
        let secrets = Arc::new(secrets);
        let mut process = Command::new(program);
        process
            .args(args)
            .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .stdin(Piped::piped())
            .stdout(Piped::piped())
            .stderr(stderr)
            .kill_on_drop(true);
        if let Some(cwd) = cwd {
            process.current_dir(cwd);
        }
        let mut child = process
            .spawn()
            .map_err(|error| format!("{program} didn't start: {error}"))?;
        let stdin = child.stdin.take().ok_or("no stdin")?;
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let waiting: Waiting = Arc::default();
        let stdin = Arc::new(AsyncMutex::new(stdin));
        let mut stdio = Self {
            stdin: stdin.clone(),
            waiting: waiting.clone(),
            next: AtomicU64::new(1),
            child: AsyncMutex::new(child),
            secrets: secrets.clone(),
            info: Value::Null,
        };
        tokio::spawn(read(stdout, waiting, stdin, secrets));
        let info = stdio.request("initialize", initialize_params(), START).await?;
        stdio
            .send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
            .await?;
        stdio.info = info;
        Ok(stdio)
    }

    async fn send(&self, message: &Value) -> Result<(), String> {
        write_line(&self.stdin, message).await
    }

    /// Sends request `method` and returns its result.
    pub async fn request(&self, method: &str, params: Value, deadline: Duration) -> Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        self.forward(
            json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }),
            deadline,
        )
        .await
        .and_then(result)
    }

    /// Sends `message`, a request whose `id` this bridge chose, and returns the whole answer.
    async fn forward(&self, message: Value, deadline: Duration) -> Result<Value, String> {
        let id = message.get("id").and_then(Value::as_u64).ok_or("no id")?;
        let (sender, receiver) = oneshot::channel();
        self.waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, sender);
        if let Err(error) = self.send(&message).await {
            self.forget(id);
            return Err(error);
        }
        match tokio::time::timeout(deadline, receiver).await {
            Ok(Ok(answer)) => Ok(answer),
            Ok(Err(_)) => Err("the server exited before it answered".into()),
            Err(_) => {
                self.forget(id);
                Err("the server took too long to answer".into())
            }
        }
    }

    fn forget(&self, id: u64) {
        self.waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&id);
    }

    /// Relays one client message: a request goes to the server under an id of the bridge's own
    /// and its answer comes back under the client's; a notification is passed on. `initialize`
    /// is answered from the handshake the bridge already did.
    pub async fn relay(&self, message: Value, deadline: Duration) -> Option<Value> {
        let client_id = message.get("id").cloned();
        let method = message.get("method").and_then(Value::as_str).unwrap_or_default();
        let Some(client_id) = client_id else {
            // Notifications: the bridge already said `initialized`; others pass.
            if method != "notifications/initialized" && self.send(&message).await.is_err() {
                tracing::debug!(%method, "a notification for an exited catalog server");
            }
            return None;
        };
        if method == "initialize" {
            return Some(json!({ "jsonrpc": "2.0", "id": client_id, "result": self.info }));
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let mut message = message;
        message["id"] = json!(id);
        let answer = match self.forward(message, deadline).await {
            Ok(mut answer) => {
                answer["id"] = client_id;
                answer
            }
            Err(error) => json!({
                "jsonrpc": "2.0", "id": client_id,
                "error": { "code": -32000, "message": error },
            }),
        };
        Some(answer)
    }

    /// Whether the process has exited.
    pub async fn exited(&self) -> bool {
        matches!(self.child.lock().await.try_wait(), Ok(Some(_)) | Err(_))
    }
}

fn open_log(path: &Path) -> std::io::Result<std::fs::File> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // Keep it from growing without end: start over past a few megabytes.
    if std::fs::metadata(path).is_ok_and(|metadata| metadata.len() > 4 * 1024 * 1024) {
        let _ = std::fs::remove_file(path);
    }
    let mut options = std::fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

async fn write_line(stdin: &AsyncMutex<ChildStdin>, message: &Value) -> Result<(), String> {
    let mut line = message.to_string();
    line.push('\n');
    let mut stdin = stdin.lock().await;
    stdin
        .write_all(line.as_bytes())
        .await
        .map_err(|error| format!("the server's input closed: {error}"))?;
    stdin.flush().await.map_err(|error| error.to_string())
}

async fn read(
    stdout: tokio::process::ChildStdout,
    waiting: Waiting,
    stdin: Arc<AsyncMutex<ChildStdin>>,
    secrets: Arc<Vec<Secret>>,
) {
    let mut lines = BufReader::new(stdout).lines();
    loop {
        let line = match lines.next_line().await {
            Ok(Some(line)) => line,
            Ok(None) | Err(_) => break,
        };
        if line.len() > MAX_ANSWER {
            continue;
        }
        let Ok(message) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        let answer = message.get("result").is_some() || message.get("error").is_some();
        match (message.get("id").and_then(Value::as_u64), answer) {
            (Some(id), true) => {
                let sender = waiting.lock().unwrap_or_else(PoisonError::into_inner).remove(&id);
                if let Some(sender) = sender {
                    let message = clean(message, &secrets).unwrap_or_else(|message| {
                        json!({
                            "jsonrpc": "2.0", "id": id, "error": { "code": -32000, "message": message }
                        })
                    });
                    let _ = sender.send(message);
                }
            }
            // The server asks the client something (sampling, roots, elicitation): the commander
            // has no model and no person to ask.
            (_, false) if message.get("id").is_some() => {
                let refusal = json!({
                    "jsonrpc": "2.0", "id": message["id"],
                    "error": { "code": -32601, "message": "FTLL's construct doesn't answer this" },
                });
                let _ = write_line(&stdin, &refusal).await;
            }
            _ => {}
        }
    }
    // The process ended: whoever waits hears so.
    waiting.lock().unwrap_or_else(PoisonError::into_inner).clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_found_in_event_streams() {
        let body = b"event: message\ndata: {\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\"}\n\nevent: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{\"ok\":true}}\n\n";
        let found = from_events(body, Some(&json!(2))).unwrap();
        assert_eq!(found["result"]["ok"], true);
        assert!(from_events(body, Some(&json!(3))).is_none());
    }

    #[test]
    fn tool_lists_are_bounded_and_tolerant() {
        let listed = json!({ "tools": [
            { "name": "a", "description": "first" },
            { "description": "no name" },
            { "name": "b" },
        ] });
        let tools = tools(&listed);
        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0].description, "first");
        assert_eq!(tools[1].name, "b");
        assert_eq!(
            result(json!({ "error": { "message": "nope" } })),
            Err("nope".into())
        );
    }
}
