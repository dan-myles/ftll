//! Simlock's HTTP API (0.11.0), the parts FTLL uses: lease requests, leases, renewing, releasing,
//! `exec` and the catalog. Every call has a deadline; a lease waits for Simlock to boot the device
//! in [`WAIT_STEP`] long polls, up to [`LEASE_WAIT`] in all.

use std::time::Duration;

use ftll_protocol::fleet::{self, DeviceAsk, Lease, Platform, Ran};
use ftll_protocol::{ErrorCode, MachineId, Millis, RpcError, ThreadId};
use serde_json::{Value, json};

/// Where a single-host Simlock daemon answers HTTP when `http.enabled` is on.
pub const LOCAL_URL: &str = "http://127.0.0.1:4701";
/// How long one plain call may take.
const CALL: Duration = Duration::from_secs(30);
/// How long a lease may take to be granted: booting a fresh simulator takes minutes.
const LEASE_WAIT: Duration = Duration::from_secs(10 * 60);
/// One long poll on a lease request, in seconds (Simlock allows at most 60).
const WAIT_STEP: u64 = 30;
/// How long a device command may run, as Simlock's own default.
const RUN_WAIT: Duration = Duration::from_secs(11 * 60);
/// The most bytes of a catalog or error body FTLL reads.
const MAX_BODY: usize = 1024 * 1024;

pub struct Simlock {
    http: reqwest::Client,
    base: String,
    token: Option<String>,
}

fn unreachable(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(
        ErrorCode::Unreachable,
        format!("this machine's Simlock isn't answering: {error}. `simlock doctor` says why."),
    )
}

/// Simlock's error body `{"error":{"code","message"}}`, as an error FTLL gives back.
fn refused(status: reqwest::StatusCode, body: &Value) -> RpcError {
    let code = body["error"]["code"].as_str().unwrap_or("UNKNOWN");
    let message = body["error"]["message"].as_str().unwrap_or("no reason given");
    let kind = match status.as_u16() {
        404 => ErrorCode::NotFound,
        409 => ErrorCode::Conflict,
        503 => ErrorCode::Unreachable,
        400 | 422 => ErrorCode::BadRequest,
        _ => ErrorCode::Internal,
    };
    RpcError::new(kind, format!("Simlock refused it ({code}): {message}"))
}

/// An ISO time Simlock writes, as milliseconds since the epoch.
fn millis(text: &str) -> Option<Millis> {
    text.parse::<jiff::Timestamp>().ok().map(|t| t.as_millisecond())
}

fn platform_name(platform: Platform) -> &'static str {
    match platform {
        Platform::Ios => "ios",
        Platform::Android => "android",
    }
}

/// Simlock's lease as FTLL keeps it.
fn lease_of(value: &Value, thread: &ThreadId, host: &MachineId, physical: bool) -> Result<Lease, RpcError> {
    let text = |key: &str| value[key].as_str().map(str::to_owned);
    let bad = || RpcError::new(ErrorCode::Internal, "Simlock answered a lease FTLL can't read");
    let platform = match value["platform"].as_str() {
        Some("ios") => Platform::Ios,
        Some("android") => Platform::Android,
        _ => return Err(bad()),
    };
    Ok(Lease {
        id: text("id").ok_or_else(bad)?,
        thread: thread.clone(),
        host: host.clone(),
        platform,
        model: text("device").ok_or_else(bad)?,
        os: text("os").unwrap_or_default(),
        physical,
        since: text("createdAt")
            .as_deref()
            .and_then(millis)
            .unwrap_or_else(ftll_store::now),
        expires: text("expiresAt").as_deref().and_then(millis).unwrap_or_default(),
    })
}

/// Keeps the last `max` bytes of `text`, on a character boundary.
fn tail(text: &mut String, max: usize) -> bool {
    if text.len() <= max {
        return false;
    }
    let mut cut = text.len() - max;
    while !text.is_char_boundary(cut) {
        cut += 1;
    }
    text.drain(..cut);
    true
}

impl Simlock {
    pub fn new(url: &str, token: Option<String>) -> Result<Self, String> {
        let base = url.trim_end_matches('/').to_owned();
        let parsed = reqwest::Url::parse(&base).map_err(|e| e.to_string())?;
        // The token travels in the clear over http: only to this machine.
        let local = matches!(
            parsed.host_str(),
            Some("127.0.0.1" | "localhost" | "[::1]" | "::1")
        );
        if parsed.scheme() != "http" || !local {
            return Err("FTLL speaks to Simlock only over loopback http".into());
        }
        let http = reqwest::Client::builder()
            .no_proxy()
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self { http, base, token })
    }

    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let builder = self.http.request(method, format!("{}{path}", self.base));
        match &self.token {
            Some(token) => builder.bearer_auth(token),
            None => builder,
        }
    }

    /// Sends `builder` and reads a JSON body, turning Simlock's refusals into errors.
    async fn json(
        &self,
        builder: reqwest::RequestBuilder,
        within: Duration,
    ) -> Result<(reqwest::StatusCode, Value), RpcError> {
        let response = builder.timeout(within).send().await.map_err(unreachable)?;
        let status = response.status();
        let bytes = response.bytes().await.map_err(unreachable)?;
        if bytes.len() > MAX_BODY {
            return Err(RpcError::new(
                ErrorCode::Internal,
                "Simlock answered more than FTLL reads",
            ));
        }
        let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if status.is_success() {
            Ok((status, body))
        } else {
            Err(refused(status, &body))
        }
    }

    pub async fn catalog(&self) -> Result<Value, RpcError> {
        self.json(self.request(reqwest::Method::GET, "/v1/catalog"), CALL)
            .await
            .map(|(_, body)| body)
    }

    /// Leases `id` for `thread`, or answers the lease `id` already is.
    pub async fn lease(
        &self,
        id: &str,
        thread: &ThreadId,
        ask: &DeviceAsk,
        host: MachineId,
    ) -> Result<Lease, RpcError> {
        let mut body = json!({
            "platform": platform_name(ask.platform),
            "leaseId": id,
            "label": "ftll",
            "ttlMs": fleet::LEASE_TTL_MS,
            "metadata": { "thread": thread.as_str() },
        });
        if let Some(model) = &ask.model {
            body["device"] = json!(model);
        }
        if let Some(os) = &ask.os {
            body["os"] = json!(os);
        }
        if ask.physical {
            body["physical"] = json!(true);
        }
        let created = self
            .json(
                self.request(reqwest::Method::POST, "/v1/lease-requests")
                    .header("Idempotency-Key", id)
                    .json(&body),
                CALL,
            )
            .await;
        let request = match created {
            Ok((_, reply)) => reply["request"].clone(),
            // Ours already: a lease asked for again after a crash or a resend.
            Err(error) if error.code == ErrorCode::Conflict && error.message.contains("LEASE_ID_TAKEN") => {
                let (_, reply) = self
                    .json(
                        self.request(reqwest::Method::GET, &format!("/v1/leases/{id}")),
                        CALL,
                    )
                    .await?;
                return lease_of(&reply["lease"], thread, &host, ask.physical);
            }
            Err(error) => return Err(error),
        };
        let request_id = request["id"]
            .as_str()
            .ok_or_else(|| RpcError::new(ErrorCode::Internal, "Simlock answered a request without an id"))?
            .to_owned();
        let deadline = tokio::time::Instant::now() + LEASE_WAIT;
        let mut current = request;
        loop {
            match current["state"].as_str() {
                Some("granted") => return lease_of(&current["lease"], thread, &host, ask.physical),
                Some("failed") => {
                    return Err(RpcError::new(
                        ErrorCode::Unreachable,
                        format!(
                            "Simlock couldn't give a device ({}): {}",
                            current["error"]["code"].as_str().unwrap_or("UNKNOWN"),
                            current["error"]["message"].as_str().unwrap_or("no reason given")
                        ),
                    ));
                }
                _ => {}
            }
            if tokio::time::Instant::now() >= deadline {
                // Leave nothing behind that would grant a device nobody waits for.
                let _ = self
                    .json(
                        self.request(
                            reqwest::Method::DELETE,
                            &format!("/v1/lease-requests/{request_id}"),
                        ),
                        CALL,
                    )
                    .await;
                return Err(RpcError::new(
                    ErrorCode::Unreachable,
                    "Simlock didn't have a device ready within 10 minutes",
                ));
            }
            let (_, reply) = self
                .json(
                    self.request(
                        reqwest::Method::GET,
                        &format!("/v1/lease-requests/{request_id}?wait={WAIT_STEP}"),
                    ),
                    Duration::from_secs(WAIT_STEP) + CALL,
                )
                .await?;
            current = reply["request"].clone();
        }
    }

    pub async fn renew(&self, id: &str) -> Result<Millis, RpcError> {
        let (_, reply) = self
            .json(
                self.request(reqwest::Method::POST, &format!("/v1/leases/{id}/renew"))
                    .json(&json!({ "ttlMs": fleet::LEASE_TTL_MS })),
                CALL,
            )
            .await?;
        reply["expiresAt"]
            .as_str()
            .and_then(millis)
            .ok_or_else(|| RpcError::new(ErrorCode::Internal, "Simlock renewed without saying until when"))
    }

    /// Releases `id`; one Simlock no longer knows is released already.
    pub async fn release(&self, id: &str) -> Result<(), RpcError> {
        match self
            .json(
                self.request(reqwest::Method::DELETE, &format!("/v1/leases/{id}")),
                CALL,
            )
            .await
        {
            Ok(_) => Ok(()),
            Err(error) if error.code == ErrorCode::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// The FTLL leases Simlock holds now.
    pub async fn held(&self) -> Result<Vec<String>, RpcError> {
        let (_, reply) = self
            .json(self.request(reqwest::Method::GET, "/v1/leases"), CALL)
            .await?;
        Ok(reply["leases"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|lease| lease["id"].as_str())
            .filter(|id| id.starts_with("ftll-"))
            .map(str::to_owned)
            .collect())
    }

    /// Starts `id`'s screen stream: the response's body is Simlock's frames.
    pub async fn stream(&self, id: &str) -> Result<reqwest::Response, RpcError> {
        let response = self
            .request(reqwest::Method::GET, &format!("/v1/leases/{id}/stream"))
            .send()
            .await
            .map_err(unreachable)?;
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        let body = response.json::<Value>().await.unwrap_or(Value::Null);
        Err(refused(status, &body))
    }

    /// Opens `id`'s input socket.
    pub async fn input(
        &self,
        id: &str,
    ) -> Result<
        tokio_websockets::WebSocketStream<tokio_websockets::MaybeTlsStream<tokio::net::TcpStream>>,
        RpcError,
    > {
        let uri = format!(
            "{}/v1/leases/{id}/input",
            self.base.replacen("http://", "ws://", 1)
        );
        let mut client = tokio_websockets::ClientBuilder::new()
            .uri(&uri)
            .map_err(|error| RpcError::new(ErrorCode::Internal, error.to_string()))?;
        if let Some(token) = &self.token {
            client = client
                .add_header(
                    hyper::header::AUTHORIZATION,
                    hyper::header::HeaderValue::from_str(&format!("Bearer {token}"))
                        .map_err(|error| RpcError::new(ErrorCode::Internal, error.to_string()))?,
                )
                .map_err(|error| RpcError::new(ErrorCode::Internal, error.to_string()))?;
        }
        let (socket, _) = tokio::time::timeout(CALL, client.connect())
            .await
            .map_err(|_| unreachable("its input socket didn't open in time"))?
            .map_err(unreachable)?;
        Ok(socket)
    }

    /// Runs one device command, reading Simlock's event stream to the exit code.
    pub async fn run(&self, id: &str, tool: &str, args: &[String]) -> Result<Ran, RpcError> {
        if !fleet::RUN_TOOLS.contains(&tool) {
            return Err(RpcError::new(
                ErrorCode::BadRequest,
                format!("a device command runs simctl, adb or devicectl, not {tool}"),
            ));
        }
        if args.len() > fleet::MAX_RUN_ARGS {
            return Err(RpcError::new(ErrorCode::BadRequest, "too many arguments"));
        }
        let response = self
            .request(reqwest::Method::POST, &format!("/v1/leases/{id}/exec"))
            .json(&json!({ "tool": tool, "args": args }))
            .timeout(RUN_WAIT)
            .send()
            .await
            .map_err(unreachable)?;
        let status = response.status();
        if !status.is_success() {
            let body = response.json::<Value>().await.unwrap_or(Value::Null);
            return Err(refused(status, &body));
        }
        let mut ran = Ran {
            exit_code: -1,
            stdout: String::new(),
            stderr: String::new(),
            truncated: false,
        };
        let mut events = SseLines::default();
        let mut stream = response;
        while let Some(chunk) = stream.chunk().await.map_err(unreachable)? {
            for (event, data) in events.push(&chunk) {
                let data: Value = serde_json::from_str(&data).unwrap_or(Value::Null);
                match event.as_str() {
                    "output" => {
                        let text = data["chunk"].as_str().unwrap_or_default();
                        let text = if data["encoding"].as_str() == Some("base64") {
                            use base64::Engine;
                            base64::engine::general_purpose::STANDARD
                                .decode(text)
                                .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                                .unwrap_or_default()
                        } else {
                            text.to_owned()
                        };
                        let out = if data["stream"].as_str() == Some("stderr") {
                            &mut ran.stderr
                        } else {
                            &mut ran.stdout
                        };
                        out.push_str(&text);
                        ran.truncated |= tail(out, fleet::MAX_RUN_OUTPUT);
                    }
                    "exit" => {
                        ran.exit_code = data["exitCode"].as_i64().unwrap_or(-1) as i32;
                        return Ok(ran);
                    }
                    "error" => {
                        return Err(RpcError::new(
                            ErrorCode::Internal,
                            format!(
                                "Simlock couldn't run it ({}): {}",
                                data["error"]["code"].as_str().unwrap_or("UNKNOWN"),
                                data["error"]["message"].as_str().unwrap_or("no reason given")
                            ),
                        ));
                    }
                    _ => {}
                }
            }
        }
        Err(RpcError::new(
            ErrorCode::Unreachable,
            "Simlock's answer ended before the command did",
        ))
    }
}

/// A text/event-stream read as `(event, data)` pairs, bounded per event.
#[derive(Default)]
struct SseLines {
    buffer: String,
    event: String,
    data: String,
}

impl SseLines {
    fn push(&mut self, chunk: &[u8]) -> Vec<(String, String)> {
        self.buffer.push_str(&String::from_utf8_lossy(chunk));
        let mut out = Vec::new();
        while let Some(end) = self.buffer.find('\n') {
            let line: String = self.buffer.drain(..=end).collect();
            let line = line.trim_end_matches(['\n', '\r']);
            if line.is_empty() {
                if !self.data.is_empty() || !self.event.is_empty() {
                    out.push((std::mem::take(&mut self.event), std::mem::take(&mut self.data)));
                }
            } else if let Some(value) = line.strip_prefix("event:") {
                self.event = value.trim().to_owned();
            } else if let Some(value) = line.strip_prefix("data:") {
                if !self.data.is_empty() {
                    self.data.push('\n');
                }
                self.data.push_str(value.trim_start());
                if self.data.len() > MAX_BODY {
                    self.data.clear();
                }
            }
        }
        if self.buffer.len() > MAX_BODY {
            self.buffer.clear();
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every path and body field FTLL sends is one Simlock 0.11.0 declares.
    #[test]
    fn what_ftll_sends_is_in_simlocks_own_api() {
        let spec: Value = serde_json::from_str(include_str!("../../simlock/openapi-0.11.0.json")).unwrap();
        for (path, method) in [
            ("/v1/catalog", "get"),
            ("/v1/lease-requests", "post"),
            ("/v1/lease-requests/{id}", "get"),
            ("/v1/lease-requests/{id}", "delete"),
            ("/v1/leases", "get"),
            ("/v1/leases/{id}", "get"),
            ("/v1/leases/{id}", "delete"),
            ("/v1/leases/{id}/renew", "post"),
            ("/v1/leases/{id}/exec", "post"),
            ("/v1/leases/{id}/stream", "get"),
            ("/v1/leases/{id}/input", "get"),
        ] {
            assert!(spec["paths"][path][method].is_object(), "{method} {path}");
        }
        let fields = &spec["paths"]["/v1/lease-requests"]["post"]["requestBody"]["content"]["application/json"]
            ["schema"]["properties"];
        for field in [
            "platform", "leaseId", "label", "ttlMs", "metadata", "device", "os", "physical",
        ] {
            assert!(fields[field].is_object(), "lease request field {field}");
        }
    }

    #[test]
    fn event_streams_split_across_chunks_read_whole() {
        let mut lines = SseLines::default();
        assert!(lines.push(b"event: output\ndata: {\"chunk\":\"hi\",").is_empty());
        let events = lines.push(b"\"stream\":\"stdout\"}\n\nevent: exit\ndata: {\"exitCode\":0}\n\n");
        assert_eq!(events.len(), 2);
        assert_eq!(events[1], ("exit".into(), "{\"exitCode\":0}".into()));
    }

    #[test]
    fn only_loopback_simlock_is_spoken_to() {
        assert!(Simlock::new("http://127.0.0.1:4701", None).is_ok());
        assert!(Simlock::new("http://gateway.example.com", None).is_err());
        assert!(Simlock::new("https://127.0.0.1:4701", None).is_err());
    }
}
