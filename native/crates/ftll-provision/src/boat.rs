//! Boat (boat.dev) over its REST API, `https://boat.dev/api/v1` (docs.boat.dev/api/v1, read
//! 2026-12-14).
//!
//! - **Auth**: `Authorization: Bearer boat_…`. The key is resolved from the secret store for each
//!   call, held in zeroizing memory for that call only, and sent nowhere but that header.
//! - **Create** is `POST /sandboxes` with an `Idempotency-Key` header: the same key and the same
//!   body give the same sandbox for 24 hours, a different body answers `409
//!   idempotency_key_reused`. Every sandbox is created with `noEnv: true`, so it gets none of the
//!   account's secrets and no in-sandbox Boat key, and with FTLL's ownership labels.
//! - **List** filters with `label=key=value` and an explicit `state` list, so stopped sandboxes are
//!   listed too, a page of 200 at a time.
//! - **Delete** needs `X-Ascii-Confirm-Delete` equal to the id.
//! - **Exec** sends the script on stdin, which Boat leaves out of its command history; up to 600 s
//!   it waits, longer runs detached and is polled.
//! - Errors come in an envelope with a `code`; 429s carry `Retry-After`.
//!
//! Assumptions the docs leave open, each safe to get wrong (a wrong guess fails loudly, never
//! silently and never at a cost): the list's default state filter is unknown, so every state is
//! named; the key's own scope isn't readable without `account.read`, so validation reports it only
//! when `/me` answers.

use std::sync::Arc;
use std::time::Duration;

use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

use crate::provider::{
    BoxFuture, EXEC_OUTPUT_CAP, Exec, ExecOutcome, KeyInfo, MachineProvider, OWNER_LABEL, ProviderError,
    Result, Size, Spec, Vm, VmState,
};
use crate::secret::{SecretError, SecretRef, SecretStore, SecretValue};

pub const API: &str = "https://boat.dev/api/v1";
/// Every call's deadline, but a command's, which gets its own timeout and a margin.
const DEADLINE: Duration = Duration::from_secs(30);
/// Boat waits at most this long for a command it isn't told to detach.
const SYNC_EXEC_LIMIT: Duration = Duration::from_secs(600);
/// At most this many list pages (200 each): far past any fleet one commander rents.
const LIST_PAGES: usize = 25;
/// The largest answer read from Boat.
const BODY_CAP: usize = 4 * 1024 * 1024;
/// Every state a sandbox can be listed in (`cancelled` ones vanish on their own).
const LIST_STATES: &str = "init,provisioning,provisioned,cloning,ready,idle,running,archiving,archived,error";

/// Where the key comes from on each call.
#[derive(Clone)]
pub enum KeySource {
    /// The connected key, resolved from the vault for each call.
    Stored {
        store: Arc<dyn SecretStore>,
        reference: SecretRef,
    },
    /// A key being validated before it is stored. Held only in memory, for that check.
    Candidate(Arc<SecretValue>),
}

impl KeySource {
    async fn key(&self) -> Result<SecretValue> {
        match self {
            KeySource::Candidate(value) => Ok(SecretValue::new(value.expose())),
            KeySource::Stored { store, reference } => {
                let (store, reference) = (store.clone(), reference.clone());
                tokio::task::spawn_blocking(move || store.resolve(&reference))
                    .await
                    .map_err(|e| ProviderError::Vault(format!("the vault call failed: {e}")))?
                    .map_err(vault_error)
            }
        }
    }
}

pub fn vault_error(error: SecretError) -> ProviderError {
    ProviderError::Vault(match error {
        SecretError::NotFound { .. } => "the Boat key is gone from the vault: connect Boat again".to_owned(),
        other => other.to_string(),
    })
}

pub struct BoatProvider {
    http: reqwest::Client,
    api: String,
    key: KeySource,
}

impl BoatProvider {
    pub fn new(key: KeySource) -> Self {
        Self::with_api(API, key)
    }

    /// Against another base URL: a test's fake Boat.
    pub fn with_api(api: &str, key: KeySource) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_default();
        Self {
            http,
            api: api.trim_end_matches('/').to_owned(),
            key,
        }
    }

    async fn call(
        &self,
        method: Method,
        path: &str,
        query: &[(&str, String)],
        headers: &[(&str, String)],
        body: Option<Value>,
        deadline: Duration,
    ) -> Result<Value> {
        let key = self.key.key().await?;
        let mut request = self
            .http
            .request(method, format!("{}{path}", self.api))
            .bearer_auth(key.expose())
            .timeout(deadline)
            .query(query);
        drop(key);
        for (name, value) in headers {
            request = request.header(*name, value);
        }
        if let Some(body) = body {
            request = request.json(&body);
        }
        let response = request
            .send()
            .await
            .map_err(|e| ProviderError::Transient(redact(&e.without_url().to_string())))?;
        let status = response.status();
        let retry_after = response
            .headers()
            .get("retry-after")
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.trim().parse::<u64>().ok());
        let bytes = read_capped(response).await?;
        let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        if status.is_success() {
            return Ok(value);
        }
        Err(error_of(status, &value, retry_after))
    }
}

async fn read_capped(mut response: reqwest::Response) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| ProviderError::Transient(redact(&e.without_url().to_string())))?
    {
        if bytes.len() + chunk.len() > BODY_CAP {
            return Err(ProviderError::Transient("Boat's answer was too large".into()));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// Strips anything shaped like a Boat key from text bound for a log or a message.
pub fn redact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("boat_").or_else(|| rest.find("box_")) {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        let end = tail
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
            .unwrap_or(tail.len());
        out.push_str("[redacted]");
        rest = &tail[end..];
    }
    out.push_str(rest);
    out
}

fn error_of(status: StatusCode, body: &Value, retry_after: Option<u64>) -> ProviderError {
    let code = body
        .get("code")
        .or_else(|| body.pointer("/error/code"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();
    let message = redact(
        body.get("message")
            .or_else(|| body.pointer("/error/message"))
            .and_then(Value::as_str)
            .unwrap_or(""),
    );
    let said = if message.is_empty() {
        format!("{status} {code}")
    } else {
        format!("{code}: {message}")
    };
    match status.as_u16() {
        401 => ProviderError::Unauthorized(said),
        402 | 403 => ProviderError::Forbidden(said),
        404 => ProviderError::NotFound,
        409 => ProviderError::Conflict { code, message },
        429 => {
            let wait = retry_after
                .or_else(|| body.get("retryAfter").and_then(Value::as_u64))
                .unwrap_or(10);
            ProviderError::RateLimited {
                code,
                retry_after: Duration::from_secs(wait.clamp(1, 3600)),
            }
        }
        503 => {
            let wait = body.get("retryAfterSeconds").and_then(Value::as_u64).unwrap_or(5);
            ProviderError::RateLimited {
                code,
                retry_after: Duration::from_secs(wait.clamp(1, 3600)),
            }
        }
        // A 504 from a command can mean it is still running: never retried blindly.
        _ => ProviderError::Transient(said),
    }
}

/// Boat's ids: `bx_` and eight of its letters. Anything else never reaches a URL path.
fn checked(id: &str) -> Result<&str> {
    let ok = id.len() == 11
        && id.starts_with("bx_")
        && id[3..]
            .bytes()
            .all(|b| b"23456789abcdefghjkmnpqrstuvwxyz".contains(&b));
    if ok { Ok(id) } else { Err(ProviderError::NotFound) }
}

fn parse_time(text: Option<&str>) -> Option<i64> {
    let text = text?;
    // RFC 3339, as Boat sends: 2026-12-14T10:00:00.000Z. Parsed by hand to need no date crate.
    let (date, time) = text.split_once('T')?;
    let mut parts = date.split('-').map(|p| p.parse::<i64>());
    let (y, m, d) = (parts.next()?.ok()?, parts.next()?.ok()?, parts.next()?.ok()?);
    let time = time.trim_end_matches('Z');
    let time = time.split(['+']).next()?;
    let mut hms = time.split(':');
    let (h, mi) = (hms.next()?.parse::<i64>().ok()?, hms.next()?.parse::<i64>().ok()?);
    let s: f64 = hms.next().unwrap_or("0").parse().ok()?;
    // Days from civil (Howard Hinnant).
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(((days * 86_400 + h * 3600 + mi * 60) as f64 * 1000.0 + s * 1000.0) as i64)
}

fn vm_of(sandbox: &Value) -> Result<Vm> {
    let id = sandbox
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| ProviderError::Transient("Boat answered without a sandbox id".into()))?
        .to_owned();
    let status = sandbox
        .get("state")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_owned();
    let state = match status.as_str() {
        "init" | "provisioning" | "provisioned" | "cloning" => VmState::Starting,
        "ready" | "idle" | "running" => VmState::Running,
        "archiving" => VmState::Stopping,
        "archived" => VmState::Stopped,
        "error" => VmState::Errored,
        "cancelled" => VmState::Deleted,
        _ => VmState::Errored,
    };
    let labels = sandbox
        .get("labels")
        .and_then(Value::as_object)
        .map(|labels| {
            labels
                .iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default();
    let cost = sandbox
        .pointer("/cost/dollars")
        .and_then(Value::as_f64)
        .map(|dollars| (dollars * 1_000_000.0).round().max(0.0) as u64);
    Ok(Vm {
        id,
        state,
        status,
        labels,
        size: sandbox.get("type").and_then(Value::as_str).and_then(Size::parse),
        stops_at: parse_time(sandbox.get("archiveAfter").and_then(Value::as_str)),
        cost_micro_dollars: cost,
        reason: sandbox.get("error").and_then(Value::as_str).map(redact),
    })
}

fn tail(text: &str) -> String {
    if text.len() <= EXEC_OUTPUT_CAP {
        return text.to_owned();
    }
    let mut start = text.len() - EXEC_OUTPUT_CAP;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    text[start..].to_owned()
}

fn outcome_of(value: &Value) -> ExecOutcome {
    let stdout = value.get("stdout").and_then(Value::as_str).unwrap_or("");
    let stderr = value.get("stderr").and_then(Value::as_str).unwrap_or("");
    let timed_out = value.get("timedOut").and_then(Value::as_bool).unwrap_or(false);
    let exit_code = if timed_out {
        124
    } else {
        value
            .get("exitCode")
            .and_then(Value::as_i64)
            .map_or(-1, |code| code as i32)
    };
    ExecOutcome {
        exit_code,
        output: tail(&redact(&format!("{stdout}{stderr}"))),
    }
}

impl MachineProvider for BoatProvider {
    fn name(&self) -> &'static str {
        "boat"
    }

    fn validate(&self) -> BoxFuture<'_, Result<KeyInfo>> {
        Box::pin(async move {
            // Needs only `sandbox.read`: the cheapest call the least-privilege key can make.
            self.call(
                Method::GET,
                "/sandboxes",
                &[("limit", "1".into())],
                &[],
                None,
                DEADLINE,
            )
            .await?;
            // `/me` needs `account.read`, which the recommended key lacks: best effort.
            let account = match self.call(Method::GET, "/me", &[], &[], None, DEADLINE).await {
                Ok(me) => me
                    .pointer("/user/login")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                Err(_) => None,
            };
            Ok(KeyInfo { account, scope: None })
        })
    }

    fn create<'a>(&'a self, spec: &'a Spec, idempotency_key: &'a str) -> BoxFuture<'a, Result<Vm>> {
        Box::pin(async move {
            let body = json!({
                "type": spec.size.as_str(),
                "ttlSeconds": spec.ttl_secs,
                "labels": spec.labels,
                "name": spec.name,
                "noEnv": true,
            });
            let answer = self
                .call(
                    Method::POST,
                    "/sandboxes",
                    &[],
                    &[("Idempotency-Key", idempotency_key.to_owned())],
                    Some(body),
                    DEADLINE,
                )
                .await?;
            vm_of(answer.get("sandbox").unwrap_or(&Value::Null))
        })
    }

    fn get<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<Vm>> {
        Box::pin(async move {
            let id = checked(id)?;
            let answer = self
                .call(Method::GET, &format!("/sandboxes/{id}"), &[], &[], None, DEADLINE)
                .await?;
            vm_of(answer.get("sandbox").unwrap_or(&Value::Null))
        })
    }

    fn list_owned<'a>(&'a self, commander: &'a str) -> BoxFuture<'a, Result<Vec<Vm>>> {
        Box::pin(async move {
            let mut vms = Vec::new();
            let mut cursor: Option<String> = None;
            for _ in 0..LIST_PAGES {
                let mut query = vec![
                    ("limit", "200".to_owned()),
                    ("label", format!("{OWNER_LABEL}={commander}")),
                    ("state", LIST_STATES.to_owned()),
                ];
                if let Some(cursor) = &cursor {
                    query.push(("cursor", cursor.clone()));
                }
                let page = self
                    .call(Method::GET, "/sandboxes", &query, &[], None, DEADLINE)
                    .await?;
                for sandbox in page
                    .get("sandboxes")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    let vm = vm_of(sandbox)?;
                    // The filter is Boat's; ownership is checked here again.
                    if vm.owned_by(commander) {
                        vms.push(vm);
                    }
                }
                let more = page.pointer("/pageInfo/hasMore").and_then(Value::as_bool) == Some(true);
                cursor = page
                    .pointer("/pageInfo/nextCursor")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                if !more || cursor.is_none() {
                    return Ok(vms);
                }
            }
            Err(ProviderError::Transient(format!(
                "Boat listed more than {} sandboxes for this construct",
                LIST_PAGES * 200
            )))
        })
    }

    fn stop<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let id = checked(id)?;
            self.call(
                Method::POST,
                &format!("/sandboxes/{id}/stop"),
                &[],
                &[],
                Some(json!({})),
                DEADLINE,
            )
            .await
            .map(drop)
        })
    }

    fn resume<'a>(&'a self, id: &'a str, ttl_secs: u64) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let id = checked(id)?;
            self.call(
                Method::POST,
                &format!("/sandboxes/{id}/resume"),
                &[],
                &[],
                Some(json!({ "ttlSeconds": ttl_secs })),
                DEADLINE,
            )
            .await
            .map(drop)
        })
    }

    fn delete<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let id = checked(id)?;
            self.call(
                Method::DELETE,
                &format!("/sandboxes/{id}"),
                &[],
                &[("X-Ascii-Confirm-Delete", id.to_owned())],
                None,
                DEADLINE,
            )
            .await
            .map(drop)
        })
    }

    fn extend<'a>(&'a self, id: &'a str, ttl_secs: u64) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let id = checked(id)?;
            self.call(
                Method::PATCH,
                &format!("/sandboxes/{id}"),
                &[],
                &[],
                Some(json!({ "ttlSeconds": ttl_secs, "extendOnly": true })),
                DEADLINE,
            )
            .await
            .map(drop)
        })
    }

    fn exec<'a>(&'a self, id: &'a str, exec: Exec) -> BoxFuture<'a, Result<ExecOutcome>> {
        Box::pin(async move {
            let id = checked(id)?;
            let path = format!("/sandboxes/{id}/commands");
            if exec.timeout <= SYNC_EXEC_LIMIT {
                let body = json!({
                    "command": exec.command,
                    "stdin": exec.stdin.as_str(),
                    "timeoutSeconds": exec.timeout.as_secs().max(1),
                });
                let answer = self
                    .call(Method::POST, &path, &[], &[], Some(body), exec.timeout + DEADLINE)
                    .await?;
                return Ok(outcome_of(&answer));
            }
            let body = json!({
                "command": exec.command,
                "stdin": exec.stdin.as_str(),
                "detached": true,
            });
            let started = self
                .call(Method::POST, &path, &[], &[], Some(body), DEADLINE)
                .await?;
            let process = started
                .get("processId")
                .and_then(|p| {
                    p.as_str()
                        .map(str::to_owned)
                        .or_else(|| p.as_u64().map(|n| n.to_string()))
                })
                .ok_or_else(|| ProviderError::Transient("Boat gave no process id".into()))?;
            if !process
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            {
                return Err(ProviderError::Transient("Boat gave an odd process id".into()));
            }
            let deadline = tokio::time::Instant::now() + exec.timeout;
            let mut wait = Duration::from_secs(2);
            loop {
                tokio::time::sleep(wait).await;
                wait = (wait * 2).min(Duration::from_secs(15));
                let status = self
                    .call(
                        Method::GET,
                        &format!("{path}/{process}"),
                        &[],
                        &[],
                        None,
                        DEADLINE,
                    )
                    .await?;
                if status.get("running").and_then(Value::as_bool) == Some(false) {
                    return Ok(outcome_of(&status));
                }
                if tokio::time::Instant::now() >= deadline {
                    let _ = self
                        .call(
                            Method::DELETE,
                            &format!("{path}/{process}"),
                            &[],
                            &[],
                            None,
                            DEADLINE,
                        )
                        .await;
                    return Ok(ExecOutcome {
                        exit_code: 124,
                        output: tail(&outcome_of(&status).output),
                    });
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_hides_keys() {
        assert_eq!(
            redact("Bearer boat_ABCdef123_x-y failed; old box_zz9 too"),
            "Bearer [redacted] failed; old [redacted] too"
        );
    }

    #[test]
    fn times_parse() {
        assert_eq!(parse_time(Some("1970-01-01T00:00:01.500Z")), Some(1500));
        assert_eq!(parse_time(Some("2026-12-14T00:00:00Z")), Some(1_797_206_400_000));
    }

    #[test]
    fn ids_are_checked() {
        assert!(checked("bx_23456789").is_ok());
        assert!(checked("bx_../../me").is_err());
        assert!(checked("bx_2345678l").is_err());
    }
}
