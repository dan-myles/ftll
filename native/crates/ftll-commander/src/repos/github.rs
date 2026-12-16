//! Shared GitHub request gateway for the Construct. Reads may share a flight.
//! Publication checks and mutations always get their own request.

mod batch;
mod cache;
mod conditional;
mod feeds;
pub(crate) use batch::Shape;
mod policy;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use ftll_protocol::Millis;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::{OnceCell, Semaphore};

use cache::{Cache, Entry, Key};
use policy::Policy;
pub use policy::{Class, Resource};

/// Where GitHub's API is.
pub const API: &str = "https://api.github.com";
/// The longest one request may take.
const DEADLINE: Duration = Duration::from_secs(30);
/// Bodies kept for conditional requests, and their total size.
const CACHE_BYTES: usize = 16 * 1024 * 1024;

/// Why a call gave nothing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// GitHub limited us: try again at `until` (Unix ms).
    #[error("GitHub asked FTLL to wait until {until}")]
    Limited { until: Millis },
    #[error("GitHub answered {status}: {message}")]
    Http { status: u16, message: String },
    #[error("couldn't reach GitHub: {0}")]
    Unreachable(String),
}

pub(super) fn rpc_error(error: Error) -> ftll_protocol::RpcError {
    use ftll_protocol::{ErrorCode, RpcError};
    match error {
        Error::Limited { until } => RpcError::new(
            ErrorCode::Conflict,
            format!("Waiting for GitHub until {}.", super::clock(until)),
        ),
        Error::Http { status: 401, .. } => RpcError::new(
            ErrorCode::Unsupported,
            "Sign in to GitHub on the Construct or set github.token in Settings.",
        ),
        Error::Unreachable(_) => RpcError::new(ErrorCode::Unreachable, error.to_string()),
        _ => RpcError::new(ErrorCode::Conflict, error.to_string()),
    }
}

/// GitHub's rate budget as it last said, and any wait FTLL keeps.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Budget {
    pub remaining: Option<u64>,
    pub limit: Option<u64>,
    /// When the budget refills (Unix ms).
    pub reset: Option<Millis>,
    /// Background work waits until this (Unix ms).
    pub waiting_until: Option<Millis>,
    /// Limits in a row, for the doubling wait.
    pub strikes: u32,
    /// Whether calls carry a token.
    pub authenticated: bool,
}

/// Where the token comes from: called before each request, so a token set later is used.
pub type Token = Arc<dyn Fn() -> Option<String> + Send + Sync>;

type Answer = Result<Arc<Value>, Error>;
type Flight = OnceCell<Answer>;
type Flights = HashMap<(Key, u64, Class), Weak<Flight>>;

#[derive(Default)]
struct Account {
    policy: Mutex<Policy>,
    revision: AtomicU64,
}

#[derive(Default)]
struct Accounts {
    active: Option<(Key, bool)>,
    by_key: HashMap<Key, Arc<Account>>,
}

#[derive(Clone)]
struct Request {
    account: Arc<Account>,
    scope: Key,
    class: Class,
    resource: Resource,
    url: String,
    token: Option<String>,
    payload: Option<Value>,
    rest_method: Option<reqwest::Method>,
    diff: bool,
}

impl Request {
    fn cache_key(&self) -> Key {
        Sha256::new()
            .chain_update(self.scope)
            .chain_update(&self.url)
            .finalize()
            .into()
    }
}

#[derive(Default)]
struct Receipt {
    status: u16,
    poll_after: Millis,
}

/// An interactive operation can span pages or resolve names before a write.
/// Keep the same account throughout, even if Settings changes in between.
pub(super) struct Graph<'a> {
    github: &'a GitHub,
    request: Request,
}

impl Graph<'_> {
    fn rest(&self, path: &str) -> Request {
        Request {
            url: format!("{}{path}", self.request.url.trim_end_matches("/graphql")),
            resource: Resource::Core,
            payload: None,
            ..self.request.clone()
        }
    }

    pub(super) async fn get(&self, path: &str) -> Answer {
        self.github.read(self.rest(path)).await
    }

    pub(super) async fn diff(&self, path: &str) -> Result<String, ftll_protocol::RpcError> {
        let request = Request {
            diff: true,
            ..self.rest(path)
        };
        let value = self.github.send(&request, None).await.map_err(rpc_error)?;
        let text = value
            .as_str()
            .filter(|s| s.len() <= 8 * 1024 * 1024 && value.to_string().len() <= 15 * 1024 * 1024)
            .ok_or_else(|| {
                ftll_protocol::RpcError::new(
                    ftll_protocol::ErrorCode::Conflict,
                    "This diff is too large to send.",
                )
            })?;
        Ok(text.to_owned())
    }

    pub(super) async fn fresh(&self, path: &str) -> Result<Arc<Value>, ftll_protocol::RpcError> {
        self.github.send(&self.rest(path), None).await.map_err(rpc_error)
    }

    pub(super) async fn create(
        &self,
        path: &str,
        payload: Value,
    ) -> Result<Arc<Value>, ftll_protocol::RpcError> {
        self.change(reqwest::Method::POST, path, payload).await
    }

    pub(super) async fn write(
        &self,
        method: reqwest::Method,
        path: &str,
        payload: Value,
    ) -> Result<(), ftll_protocol::RpcError> {
        self.change(method, path, payload).await.map(drop)
    }

    async fn change(
        &self,
        method: reqwest::Method,
        path: &str,
        payload: Value,
    ) -> Result<Arc<Value>, ftll_protocol::RpcError> {
        let request = Request {
            rest_method: Some(method),
            payload: Some(payload),
            ..self.rest(path)
        };
        let result = self.github.send(&request, None).await;
        self.github.invalidate(&request).await;
        result.map_err(rpc_error)
    }

    pub(super) async fn ask(&self, query: &str, variables: Value) -> Result<Value, ftll_protocol::RpcError> {
        use ftll_protocol::{ErrorCode, RpcError};
        let mut request = self.request.clone();
        request.payload = Some(json!({"query":query, "variables":variables}));
        let response = self.github.document(&request, query).await.map_err(rpc_error)?;
        if let Some(error) = response.pointer("/errors/0/message").and_then(Value::as_str) {
            return Err(RpcError::new(
                ErrorCode::Conflict,
                error.chars().take(4096).collect::<String>(),
            ));
        }
        if !response["data"].is_object() || response["errors"].as_array().is_some_and(|v| !v.is_empty()) {
            return Err(RpcError::new(
                ErrorCode::Conflict,
                "GitHub returned an incomplete reply.",
            ));
        }
        Ok(response["data"].clone())
    }
}

pub struct GitHub {
    base: Mutex<String>,
    http: reqwest::Client,
    token: Mutex<Token>,
    slots: Semaphore,
    cache: Cache,
    accounts: Mutex<Accounts>,
    flights: Mutex<Flights>,
    batches: batch::Batches,
    feeds: feeds::Feeds,
    pub(super) heads: super::mirror::Heads,
    sent: AtomicU64,
    #[cfg(test)]
    cost: AtomicU64,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Bound chunked replies as well as those that advertise a length.
async fn body(mut response: reqwest::Response) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| Error::Unreachable(e.to_string()))?
    {
        if chunk.len() > CACHE_BYTES - bytes.len() {
            return Err(Error::Http {
                status: response.status().as_u16(),
                message: "GitHub's reply exceeds 16 MiB".into(),
            });
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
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
            slots: Semaphore::new(8),
            cache: Cache::default(),
            accounts: Mutex::default(),
            flights: Mutex::default(),
            batches: batch::Batches::default(),
            feeds: feeds::Feeds::default(),
            heads: Default::default(),
            sent: AtomicU64::new(0),
            #[cfg(test)]
            cost: AtomicU64::new(0),
        }
    }

    pub(super) fn persistent(data: &std::path::Path) -> Self {
        Self {
            cache: Cache::new(data.join("github.sqlite")),
            ..Self::new(Arc::new(|| None))
        }
    }

    pub fn set_token(&self, token: Token) {
        *lock(&self.token) = token;
    }

    #[doc(hidden)]
    /// For tests, talk to a fake GitHub.
    pub fn point_at(&self, base: &str, token: Token) {
        *lock(&self.base) = base.trim_end_matches('/').to_owned();
        self.set_token(token);
    }

    pub fn budget(&self) -> Budget {
        let accounts = lock(&self.accounts);
        let Some((scope, authenticated)) = accounts.active else {
            return Budget::default();
        };
        lock(&accounts.by_key[&scope].policy).budget(authenticated, ftll_store::now())
    }

    pub(crate) fn interval_scale(&self) -> Millis {
        let accounts = lock(&self.accounts);
        let Some((scope, _)) = accounts.active else {
            return 1;
        };
        let policy = lock(&accounts.by_key[&scope].policy);
        let now = ftll_store::now();
        policy
            .scale(Resource::Core, now)
            .max(policy.scale(Resource::Graphql, now))
    }

    pub fn sent(&self) -> u64 {
        self.sent.load(Ordering::Relaxed)
    }

    pub async fn get(&self, path: &str) -> Answer {
        self.get_for(Class::Interactive, path).await
    }

    pub(crate) async fn compare(&self, class: Class, path: &str) -> Answer {
        let request = self.request(class, path, None).await;
        if class == Class::Action {
            return self.send(&request, None).await;
        }
        // The caller compares two full commit IDs, so these counts are immutable.
        let key = request.cache_key();
        if let Some(entry) = self.cache.get(request.scope, key, ftll_store::now()).await.entry
            && let Ok(value) = serde_json::from_slice::<Value>(&entry.body)
            && value["ahead_by"].is_u64()
            && value["behind_by"].is_u64()
        {
            return Ok(Arc::new(value));
        }
        self.read(request).await
    }

    pub(crate) async fn get_for(&self, class: Class, path: &str) -> Answer {
        let request = self.request(class, path, None).await;
        if class == Class::Action {
            return self.send(&request, None).await;
        }
        self.read(request).await
    }

    /// Publication preflights and mutations must never join an earlier read.
    pub async fn graphql(&self, query: &str, variables: Value) -> Result<Value, Error> {
        self.graphql_for(Class::Interactive, query, variables).await
    }

    pub(crate) async fn graphql_for(
        &self,
        class: Class,
        query: &str,
        variables: Value,
    ) -> Result<Value, Error> {
        let request = self
            .request(
                class,
                "/graphql",
                Some(json!({ "query": query, "variables": variables })),
            )
            .await;
        self.document(&request, query).await.map(|v| (*v).clone())
    }

    pub(super) async fn graph(&self) -> Result<Graph<'_>, ftll_protocol::RpcError> {
        let request = self
            .request(Class::Interactive, "/graphql", Some(Value::Null))
            .await;
        if request.token.is_none() {
            return Err(ftll_protocol::RpcError::new(
                ftll_protocol::ErrorCode::Unsupported,
                "Sign in to GitHub on the Construct or set github.token in Settings.",
            ));
        }
        Ok(Graph {
            github: self,
            request,
        })
    }

    async fn document(&self, request: &Request, query: &str) -> Answer {
        let result = self.send(request, None).await;
        if query.trim_start().starts_with("mutation") {
            // Even a lost response may have changed the repository.
            self.invalidate(request).await;
        }
        result
    }

    async fn invalidate(&self, request: &Request) {
        self.cache.invalidate(request.scope).await;
        request.account.revision.fetch_add(1, Ordering::Release);
    }

    /// Reading the secret store or gh can block.
    pub(crate) async fn token(&self) -> Option<String> {
        let source = lock(&self.token).clone();
        tokio::task::spawn_blocking(move || source()).await.ok().flatten()
    }

    async fn request(&self, class: Class, path: &str, payload: Option<Value>) -> Request {
        let token = self.token().await;
        let base = lock(&self.base).clone();
        let scope: Key = Sha256::new()
            .chain_update(&base)
            .chain_update([0])
            .chain_update(token.as_deref().unwrap_or_default())
            .finalize()
            .into();
        let account = {
            let mut accounts = lock(&self.accounts);
            accounts.active = Some((scope, token.is_some()));
            accounts.by_key.entry(scope).or_default().clone()
        };
        let resource = if payload.is_some() {
            Resource::Graphql
        } else if path.starts_with("/search/") {
            Resource::Search
        } else {
            Resource::Core
        };
        Request {
            account,
            scope,
            class,
            resource,
            url: format!("{base}{path}"),
            token,
            payload,
            rest_method: None,
            diff: false,
        }
    }

    async fn read(&self, request: Request) -> Answer {
        let key = request.cache_key();
        let revision = request.account.revision.load(Ordering::Acquire);
        let flight = self.flight(key, revision, request.class);
        flight
            .get_or_init(|| async {
                let now = ftll_store::now();
                let cached = self.cache.get(request.scope, key, now).await;
                self.send(&request, Some((key, cached))).await
            })
            .await
            .clone()
    }

    fn flight(&self, key: Key, revision: u64, class: Class) -> Arc<Flight> {
        let mut flights = lock(&self.flights);
        flights.retain(|_, f| f.strong_count() != 0);
        let slot = flights.entry((key, revision, class)).or_default();
        slot.upgrade().unwrap_or_else(|| {
            let flight = Arc::new(OnceCell::new());
            *slot = Arc::downgrade(&flight);
            flight
        })
    }

    async fn send(&self, request: &Request, cached: Option<(Key, cache::Snapshot)>) -> Answer {
        self.send_record(request, cached, &mut Receipt::default()).await
    }

    async fn send_record(
        &self,
        request: &Request,
        cached: Option<(Key, cache::Snapshot)>,
        receipt: &mut Receipt,
    ) -> Answer {
        let slot = self.slots.acquire().await.expect("GitHub slots stay open");
        let mut builder = if let Some(payload) = &request.payload {
            self.http
                .request(
                    request.rest_method.clone().unwrap_or(reqwest::Method::POST),
                    &request.url,
                )
                .json(payload)
        } else {
            let mut get = self.http.get(&request.url);
            if let Some(entry) = cached.as_ref().and_then(|(_, s)| s.entry.as_ref()) {
                if let Some(etag) = &entry.etag {
                    get = get.header("if-none-match", etag);
                } else if let Some(modified) = &entry.modified {
                    get = get.header("if-modified-since", modified);
                }
            }
            get
        };
        builder = builder
            .header(
                "accept",
                if request.diff {
                    "application/vnd.github.diff"
                } else {
                    "application/vnd.github+json"
                },
            )
            .header("x-github-api-version", "2022-11-28");
        if let Some(token) = &request.token {
            builder = builder.bearer_auth(token);
        }

        let policy = &request.account.policy;
        let jitter = getrandom::u32().unwrap_or_default() % 5000;
        let generation =
            lock(policy).admit(request.resource, request.class, ftll_store::now(), jitter.into())?;
        self.sent.fetch_add(1, Ordering::Relaxed);
        let response = builder
            .timeout(DEADLINE)
            .send()
            .await
            .map_err(|e| Error::Unreachable(e.to_string()))?;
        let status = response.status().as_u16();
        receipt.status = status;
        let headers = response.headers().clone();
        receipt.poll_after = headers
            .get("x-poll-interval")
            .and_then(|v| v.to_str().ok()?.parse::<u32>().ok())
            .map_or(0, |seconds| Millis::from(seconds) * 1000);
        lock(policy).observe(request.resource, &headers, status, ftll_store::now());
        let bytes = body(response).await;
        let raw = bytes.as_deref().unwrap_or_default();
        let parsed = serde_json::from_slice::<Value>(raw);
        let now = ftll_store::now();
        lock(policy).settle(
            generation,
            status,
            &headers,
            raw,
            parsed
                .as_ref()
                .ok()
                .filter(|_| request.resource == Resource::Graphql),
            now,
        )?;
        drop(slot);
        let bytes = bytes?;
        if status == 304 {
            let Some((
                key,
                cache::Snapshot {
                    revision,
                    entry: Some(mut entry),
                },
            )) = cached
            else {
                return Err(Error::Http {
                    status,
                    message: "GitHub returned 304 without a cached response".into(),
                });
            };
            entry.at = now;
            entry.poll_after = receipt.poll_after;
            let value = parse(status, serde_json::from_slice(&entry.body))?;
            self.cache.put(request.scope, key, revision, entry).await;
            return Ok(value);
        }
        if !(200..300).contains(&status) {
            let message = parsed
                .as_ref()
                .ok()
                .and_then(|v| v["message"].as_str())
                .map_or_else(
                    || String::from_utf8_lossy(&bytes[..bytes.len().min(16 * 1024)]).into_owned(),
                    |s| s.chars().take(4096).collect(),
                );
            return Err(Error::Http { status, message });
        }
        if request.diff {
            let diff = String::from_utf8(bytes).map_err(|_| Error::Http {
                status,
                message: "This diff is not UTF-8.".into(),
            })?;
            return Ok(Arc::new(Value::String(diff)));
        }
        if status == 204 && request.rest_method.is_some() {
            return Ok(Arc::new(Value::Null));
        }
        let value = parse(status, parsed)?;
        #[cfg(test)]
        if let Some(cost) = value.pointer("/data/rateLimit/cost").and_then(Value::as_u64) {
            self.cost.fetch_add(cost, Ordering::Relaxed);
        }
        if let Some((key, snapshot)) = cached {
            let header = |name: &str| headers.get(name)?.to_str().ok().map(str::to_owned);
            let entry = Entry {
                at: now,
                verified: now,
                poll_after: receipt.poll_after,
                etag: header("etag"),
                modified: header("last-modified"),
                body: bytes,
            };
            self.cache.put(request.scope, key, snapshot.revision, entry).await;
        }
        Ok(value)
    }
}

fn parse(status: u16, parsed: serde_json::Result<Value>) -> Answer {
    parsed.map(Arc::new).map_err(|e| Error::Http {
        status,
        message: format!("not JSON: {e}"),
    })
}
