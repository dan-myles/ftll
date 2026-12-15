//! The one GitHub API client (docs/REPOS.md §2.5): every REST and GraphQL call FTLL makes goes
//! through the commander's, so every machine and app shares its cache and its budget.
//!
//! - **Conditional requests.** Each GET's `etag` and `last-modified` are kept with its body; the
//!   next GET of that URL sends them, and a 304 (free when authenticated) returns the kept body.
//! - **Serial.** One request at a time.
//! - **Backoff as GitHub says.** On a 403 or 429 that is a limit: `retry-after` seconds, else until
//!   `x-ratelimit-reset` when `x-ratelimit-remaining` is 0, else a minute, doubling each time it
//!   happens again, to half an hour. Until then every call answers [`Error::Limited`] at once
//!   without asking GitHub: nothing retries in a loop.
//! - **The budget** (remaining, limit, reset, and any wait) is on show through [`GitHub::budget`].

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ftll_protocol::Millis;
use serde_json::Value;

/// Where GitHub's API is.
pub const API: &str = "https://api.github.com";
/// The longest one request may take.
const DEADLINE: Duration = Duration::from_secs(30);
/// Bodies kept for conditional requests, and their total size.
const CACHE_ENTRIES: usize = 512;
const CACHE_BYTES: usize = 16 * 1024 * 1024;
/// The wait when GitHub limits without saying how long, doubling to [`WAIT_MAX`].
const WAIT_FIRST: Duration = Duration::from_secs(60);
const WAIT_MAX: Duration = Duration::from_secs(30 * 60);

/// Why a call gave nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// GitHub limited us: nothing is sent until `until` (Unix ms).
    #[error("GitHub asked FTLL to wait until {until}")]
    Limited { until: Millis },
    #[error("GitHub answered {status}: {message}")]
    Http { status: u16, message: String },
    #[error("couldn't reach GitHub: {0}")]
    Unreachable(String),
}

/// GitHub's rate budget as it last said, and any wait FTLL keeps.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Budget {
    pub remaining: Option<u64>,
    pub limit: Option<u64>,
    /// When the budget refills (Unix ms).
    pub reset: Option<Millis>,
    /// Nothing goes to GitHub before this (Unix ms).
    pub waiting_until: Option<Millis>,
    /// Limits in a row, for the doubling wait.
    pub strikes: u32,
    /// Whether calls carry a token.
    pub authenticated: bool,
}

struct Kept {
    etag: Option<String>,
    modified: Option<String>,
    body: Arc<Value>,
    size: usize,
}

#[derive(Default)]
struct Cache {
    entries: HashMap<String, Kept>,
    order: VecDeque<String>,
    bytes: usize,
}

impl Cache {
    fn put(&mut self, key: String, kept: Kept) {
        if let Some(old) = self.entries.remove(&key) {
            self.bytes -= old.size;
            self.order.retain(|k| k != &key);
        }
        self.bytes += kept.size;
        self.entries.insert(key.clone(), kept);
        self.order.push_back(key);
        while self.entries.len() > CACHE_ENTRIES || self.bytes > CACHE_BYTES {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            if let Some(gone) = self.entries.remove(&oldest) {
                self.bytes -= gone.size;
            }
        }
    }
}

/// Where the token comes from: called before each request, so a token set later is used.
pub type Token = Arc<dyn Fn() -> Option<String> + Send + Sync>;

pub struct GitHub {
    base: Mutex<String>,
    http: reqwest::Client,
    token: Mutex<Token>,
    serial: tokio::sync::Mutex<()>,
    cache: Mutex<Cache>,
    budget: Mutex<Budget>,
    /// Requests that reached GitHub, for tests and the doctor.
    sent: std::sync::atomic::AtomicU64,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn header(response: &reqwest::Response, name: &str) -> Option<String> {
    response
        .headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
}

impl GitHub {
    pub fn new(token: Token) -> GitHub {
        GitHub {
            base: Mutex::new(API.to_owned()),
            http: reqwest::Client::builder()
                .user_agent(concat!("ftll/", env!("CARGO_PKG_VERSION")))
                .timeout(DEADLINE)
                .build()
                .unwrap_or_default(),
            token: Mutex::new(token),
            serial: tokio::sync::Mutex::new(()),
            cache: Mutex::default(),
            budget: Mutex::default(),
            sent: Default::default(),
        }
    }

    /// Takes its token from `token` from now on.
    pub fn set_token(&self, token: Token) {
        *lock(&self.token) = token;
    }

    #[doc(hidden)]
    /// For tests: talk to `base` (a fake GitHub) with `token`.
    pub fn point_at(&self, base: &str, token: Token) {
        *lock(&self.base) = base.trim_end_matches('/').to_owned();
        *lock(&self.token) = token;
    }

    pub fn budget(&self) -> Budget {
        lock(&self.budget).clone()
    }

    /// Requests that reached GitHub since the commander started.
    pub fn sent(&self) -> u64 {
        self.sent.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn waiting(&self, now: Millis) -> Option<Millis> {
        lock(&self.budget).waiting_until.filter(|until| *until > now)
    }

    /// `GET {path}` (`/user/repos?per_page=100`), conditional on what an earlier GET of it gave.
    pub async fn get(&self, path: &str) -> Result<Arc<Value>, Error> {
        let _turn = self.serial.lock().await;
        let now = ftll_store::now();
        if let Some(until) = self.waiting(now) {
            return Err(Error::Limited { until });
        }
        let token = self.token().await;
        let url = format!("{}{path}", lock(&self.base));
        let key = format!(
            "{}\u{0}{url}",
            token.as_deref().map_or("", |t| &t[..t.len().min(8)])
        );
        let mut request = self.request(reqwest::Method::GET, &url, token.as_deref());
        if let Some(kept) = lock(&self.cache).entries.get(&key) {
            if let Some(etag) = &kept.etag {
                request = request.header("if-none-match", etag);
            } else if let Some(modified) = &kept.modified {
                request = request.header("if-modified-since", modified);
            }
        }
        let response = self.send(request).await?;
        self.note(&response);
        match response.status().as_u16() {
            304 => lock(&self.cache)
                .entries
                .get(&key)
                .map(|kept| kept.body.clone())
                .ok_or_else(|| Error::Http {
                    status: 304,
                    message: "not modified, but nothing was kept".into(),
                }),
            200..=299 => {
                let (etag, modified) = (header(&response, "etag"), header(&response, "last-modified"));
                let bytes = response
                    .bytes()
                    .await
                    .map_err(|e| Error::Unreachable(e.to_string()))?;
                let body: Value = serde_json::from_slice(&bytes).map_err(|e| Error::Http {
                    status: 200,
                    message: format!("not JSON: {e}"),
                })?;
                let body = Arc::new(body);
                if etag.is_some() || modified.is_some() {
                    lock(&self.cache).put(
                        key,
                        Kept {
                            etag,
                            modified,
                            body: body.clone(),
                            size: bytes.len(),
                        },
                    );
                }
                Ok(body)
            }
            status => Err(self.refused(status, response, now).await),
        }
    }

    /// A GraphQL query: one request for what would be many REST calls (PR status of many
    /// branches). Not cached: GitHub answers POSTs in full.
    pub async fn graphql(&self, query: &str, variables: Value) -> Result<Value, Error> {
        let _turn = self.serial.lock().await;
        let now = ftll_store::now();
        if let Some(until) = self.waiting(now) {
            return Err(Error::Limited { until });
        }
        let token = self.token().await;
        let url = format!("{}/graphql", lock(&self.base));
        let request = self
            .request(reqwest::Method::POST, &url, token.as_deref())
            .json(&serde_json::json!({ "query": query, "variables": variables }));
        let response = self.send(request).await?;
        self.note(&response);
        match response.status().as_u16() {
            200..=299 => response.json().await.map_err(|e| Error::Http {
                status: 200,
                message: format!("not JSON: {e}"),
            }),
            status => Err(self.refused(status, response, now).await),
        }
    }

    /// The token now. Reading it can block (the secret store, `gh`), so off the async workers.
    async fn token(&self) -> Option<String> {
        let source = lock(&self.token).clone();
        tokio::task::spawn_blocking(move || source()).await.ok().flatten()
    }

    fn request(&self, method: reqwest::Method, url: &str, token: Option<&str>) -> reqwest::RequestBuilder {
        let mut request = self
            .http
            .request(method, url)
            .header("accept", "application/vnd.github+json")
            .header("x-github-api-version", "2022-11-28");
        if let Some(token) = token {
            request = request.bearer_auth(token);
        }
        lock(&self.budget).authenticated = token.is_some();
        request
    }

    async fn send(&self, request: reqwest::RequestBuilder) -> Result<reqwest::Response, Error> {
        self.sent.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        request
            .send()
            .await
            .map_err(|e| Error::Unreachable(e.to_string()))
    }

    /// Keeps what GitHub said about the budget; a success ends any run of limits.
    fn note(&self, response: &reqwest::Response) {
        let number = |name: &str| header(response, name).and_then(|v| v.parse::<u64>().ok());
        let mut budget = lock(&self.budget);
        if let Some(remaining) = number("x-ratelimit-remaining") {
            budget.remaining = Some(remaining);
        }
        if let Some(limit) = number("x-ratelimit-limit") {
            budget.limit = Some(limit);
        }
        if let Some(reset) = number("x-ratelimit-reset") {
            budget.reset = Some(i64::try_from(reset).unwrap_or(i64::MAX).saturating_mul(1000));
        }
        if response.status().is_success() || response.status().as_u16() == 304 {
            budget.strikes = 0;
            budget.waiting_until = None;
        }
    }

    /// A refusal: a limit sets the wait (as the module says); anything else is an HTTP error.
    async fn refused(&self, status: u16, response: reqwest::Response, now: Millis) -> Error {
        let retry_after = header(&response, "retry-after").and_then(|v| v.parse::<u64>().ok());
        let remaining = header(&response, "x-ratelimit-remaining").and_then(|v| v.parse::<u64>().ok());
        let message = response.text().await.unwrap_or_default();
        let limited = status == 429
            || (status == 403
                && (retry_after.is_some() || remaining == Some(0) || message.contains("rate limit")));
        if !limited {
            let message = serde_json::from_str::<Value>(&message)
                .ok()
                .and_then(|v| v.get("message").and_then(Value::as_str).map(str::to_owned))
                .unwrap_or(message);
            return Error::Http { status, message };
        }
        let mut budget = lock(&self.budget);
        let doubled = WAIT_FIRST
            .saturating_mul(1u32 << budget.strikes.min(5))
            .min(WAIT_MAX);
        let until = match (retry_after, remaining, budget.reset) {
            (Some(secs), _, _) => now + i64::try_from(secs).unwrap_or(i64::MAX / 2).saturating_mul(1000),
            (None, Some(0), Some(reset)) if reset > now => reset,
            _ => now + i64::try_from(doubled.as_millis()).unwrap_or(i64::MAX / 2),
        };
        budget.strikes = budget.strikes.saturating_add(1);
        budget.waiting_until = Some(until);
        tracing::warn!(
            status,
            until,
            "GitHub limited FTLL; nothing goes to it until then"
        );
        Error::Limited { until }
    }
}
