//! The commander's accounts on this machine (`docs/BYOK.md`): its OpenCode holds a copy of each
//! account in scope, which FTLL owns and reconciles.
//!
//! - **Apply** (`credentials.apply`, only from the commander this satellite dialed): every
//!   credential whose id starts with `ftll-` is made to match the push. A copy is named
//!   `ftll-<account>.<version>`; a new value goes in under a new id before the old one goes, since
//!   OpenCode can't change a value in place, so the provider is never without a login. Nothing
//!   else in OpenCode's store is touched, except local credentials the push names in `release`:
//!   logins this machine handed up, removed once the commander holds them.
//! - **Capture**: a sign-in the commander started here (`credentials.sign_in`) hands its new
//!   login up when it completes (`credential.captured`). The local copy stays until the commander
//!   releases it, so a crash between the two loses nothing and duplicates nothing.
//! - **Watch**: OpenCode refreshes OAuth tokens itself. Every [`SCAN`], and after each apply, the
//!   satellite compares each copy with what it last knew and sends a changed one up
//!   (`credential.rotated`, against the version it was based on), and a login OpenCode says is
//!   broken (`credential.broken`).
//! - **Forget**: told by the commander, or refused by it for good (a revoked device), the
//!   satellite deletes every `ftll-` credential and the endpoints before anything else.
//!
//! Values are never logged: lines name accounts, versions and byte counts.

#[cfg(unix)]
mod adapters;
pub mod aliases;
pub(crate) mod dispatch;
#[cfg(unix)]
pub mod gateway;
#[cfg(unix)]
mod pins;
#[cfg(unix)]
pub mod proxy;
#[cfg(unix)]
mod selection;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use ftll_backend::{Backend, CredentialAnswer, CredentialOp, SignInOutcome, SignInStep, StoredCredential};
use ftll_link::{Link, LinkError};
use ftll_protocol::credential::{
    AccountId, Applied, Captured, Endpoint, Kind, Local, MANAGED, Outcome, Push, Reply as CReply, Uplink,
    Value, Wanted,
};
use ftll_protocol::machine::Uplink as MachineUplink;
use ftll_protocol::provider::{self, SignIn};
use ftll_protocol::{ErrorCode, MachineId, Millis, Reply, RpcError};

use crate::loadout::BoxFuture;

/// How often copies are compared with what OpenCode has, while there are any.
pub const SCAN: Duration = Duration::from_secs(30);
/// How long an uplink waits for the commander's answer.
const UP_WAIT: Duration = Duration::from_secs(30);
/// How long an uplink waits for a link when there is none.
const LINK_WAIT: Duration = Duration::from_secs(5);
/// The most sign-ins remembered for capture at once.
const MAX_ATTEMPTS: usize = 32;

fn rpc(code: ErrorCode, message: impl Into<String>) -> RpcError {
    RpcError::new(code, message)
}

/// The harness's credential store, as the satellite reaches it.
pub trait Store: Send + Sync {
    #[cfg(unix)]
    fn revoke(&self, aliases: BTreeSet<String>) -> BoxFuture<'_, ()>;
    #[cfg(unix)]
    fn alias_models(&self) -> BoxFuture<'_, Result<BTreeSet<String>, String>>;
    fn op(&self, op: CredentialOp) -> BoxFuture<'_, Result<CredentialAnswer, String>>;
    fn sign_in(&self, step: SignInStep) -> BoxFuture<'_, Result<SignInOutcome, String>>;
}

impl<B: Backend> Store for crate::orchestrator::Orchestrator<B> {
    #[cfg(unix)]
    fn revoke(&self, aliases: BTreeSet<String>) -> BoxFuture<'_, ()> {
        Box::pin(self.revoke_logins(aliases))
    }

    #[cfg(unix)]
    fn alias_models(&self) -> BoxFuture<'_, Result<BTreeSet<String>, String>> {
        Box::pin(async move {
            let backend = self.backend().map_err(|error| error.message)?;
            let listed = backend.providers().await.map_err(|e| e.to_string())?;
            let mut models = BTreeSet::new();
            for provider in listed.providers.iter().filter(|p| p.id.starts_with("ftll-pin-")) {
                if provider.models.is_empty() {
                    models.insert(format!("{}/", provider.id));
                }
                models.extend(provider.models.iter().map(|model| provider.model_ref(model)));
            }
            Ok(models)
        })
    }

    fn op(&self, op: CredentialOp) -> BoxFuture<'_, Result<CredentialAnswer, String>> {
        Box::pin(async move {
            let backend = self.backend().map_err(|error| error.message)?;
            if !backend.capabilities().credentials {
                return Err("this machine's agent backend can't take FTLL's accounts".into());
            }
            backend.credentials(op).await.map_err(|error| error.to_string())
        })
    }

    fn sign_in(&self, step: SignInStep) -> BoxFuture<'_, Result<SignInOutcome, String>> {
        Box::pin(async move {
            let backend = self.backend().map_err(|error| error.message)?;
            backend.sign_in(step).await.map_err(|error| error.to_string())
        })
    }
}

/// Where a satellite's `credential.*` uplinks go: its commander, on the link the uplink keeps.
pub trait Up: Send + Sync {
    fn up(&self, uplink: Uplink) -> BoxFuture<'_, Result<Reply, String>>;
}

impl Up for crate::mcp::UplinkSlot {
    /// Sends `uplink` on the link the uplink keeps, waiting a little for one.
    fn up(&self, uplink: Uplink) -> BoxFuture<'_, Result<Reply, String>> {
        Box::pin(async move {
            let mut links = self.watch();
            let link: Link = loop {
                let current = links
                    .borrow_and_update()
                    .clone()
                    .filter(|(_, link)| !link.is_closed());
                if let Some((_, link)) = current {
                    break link;
                }
                if !matches!(tokio::time::timeout(LINK_WAIT, links.changed()).await, Ok(Ok(()))) {
                    return Err("the construct is unreachable".into());
                }
            };
            match link
                .request_within::<_, Reply>(&MachineUplink::Credential(uplink), UP_WAIT)
                .await
            {
                Ok(reply) => Ok(reply),
                Err(LinkError::Remote(error)) => Err(error.message),
                Err(error) => Err(error.to_string()),
            }
        })
    }
}

/// What this machine last made of one account.
#[derive(Debug, Clone)]
struct Copy {
    version: u64,
    local: String,
    value: Value,
    integration: String,
}

struct Sample {
    version: u64,
    at: tokio::time::Instant,
    meters: Arc<tokio::sync::OnceCell<Vec<ftll_protocol::credential::Meter>>>,
}

/// A sign-in started for capture.
#[derive(Debug, Clone)]
struct Attempt {
    integration: String,
    before: BTreeSet<String>,
    label: Option<String>,
}

#[cfg(unix)]
struct PinTarget {
    kind: Kind,
    endpoint: Endpoint,
    choice: ftll_protocol::credential::LoginChoice,
}

#[derive(Default)]
struct Known {
    #[cfg(unix)]
    pins: Option<pins::Pins>,
    #[cfg(unix)]
    pin_targets: BTreeMap<AccountId, PinTarget>,
    copies: BTreeMap<AccountId, Copy>,
    /// Only applied copies can answer. An endpoint is bound to its own account.
    usage_targets: BTreeMap<AccountId, Option<Endpoint>>,
    /// Coalesce simultaneous readers. Installing a new set of copies drops old readings.
    readings: Mutex<BTreeMap<AccountId, Sample>>,
    /// Broken logins already reported, by account and version.
    reported: BTreeSet<(AccountId, u64)>,
}

// S5: what runs need of the accounts
/// The account a provider's runs use on this machine, as the last push made it.
#[derive(Debug, Clone)]
struct InUse {
    version: u64,
    account: AccountId,
    label: String,
    kind: Kind,
    /// Why OpenCode says its login is broken, if it does.
    broken: Option<String>,
}

#[derive(Default)]
struct LoginsState {
    /// By provider id.
    in_use: BTreeMap<String, InUse>,
    /// Accounts runs used since the last report, each with its latest run's end.
    used: BTreeMap<AccountId, Millis>,
}

/// What runs on this machine need of its accounts: which one each provider's runs use, whether
/// its login is broken, and which were used since the last report. The orchestrator reads it as
/// runs end; [`Credentials`] keeps it and sends the uses up with each scan.
#[derive(Default)]
pub struct Logins {
    state: Mutex<LoginsState>,
    readers: Mutex<HashMap<ftll_protocol::ThreadId, std::sync::Weak<tokio::sync::RwLock<()>>>>,
    #[cfg(unix)]
    credentials: std::sync::OnceLock<std::sync::Weak<Credentials>>,
}

/// The provider a model id names: `openai/gpt-5` is `openai`.
fn provider_of(model: &str) -> Option<&str> {
    model
        .split_once('/')
        .map(|(provider, _)| provider)
        .filter(|p| !p.is_empty())
}

/// Whether a provider's error reads as a refused login or key.
fn reads_as_auth(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    [
        "401",
        "403",
        "unauthorized",
        "unauthorised",
        "forbidden",
        "authentication",
        "invalid api key",
        "invalid x-api-key",
        "incorrect api key",
        "api key not valid",
        "invalid_api_key",
        "invalid_grant",
        "token expired",
        "token has expired",
        "refresh token",
        "sign in again",
        "log in again",
        "login again",
    ]
    .iter()
    .any(|needle| message.contains(needle))
}

const LOGIN_GONE: &str = "This thread's login is unavailable. Restore it in Accounts, then retry.";

impl Logins {
    fn state(&self) -> std::sync::MutexGuard<'_, LoginsState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn effective(&self, thread: &ftll_protocol::Thread) -> Option<ftll_protocol::credential::Pin> {
        thread.login.pin.clone().or_else(|| {
            let provider = provider_of(thread.model.as_deref()?)?;
            let state = self.state();
            let used = state.in_use.get(provider)?;
            Some(ftll_protocol::credential::Pin {
                account: used.account.clone(),
                version: used.version,
            })
        })
    }

    pub(crate) fn ran_as(&self, account: AccountId, at: Millis) {
        let mut state = self.state();
        let last = state.used.entry(account).or_insert(at);
        *last = (*last).max(at);
    }

    pub(crate) fn explain_login(
        &self,
        model: Option<&str>,
        login: Option<&ftll_protocol::credential::Pin>,
        message: &str,
    ) -> Option<String> {
        if let Some(login) = login {
            let state = self.state();
            let selected = model.and_then(provider_of).and_then(|p| state.in_use.get(p));
            if !selected.is_some_and(|a| a.account == login.account && a.version == login.version)
                || message.contains("ftll-pin-")
            {
                return (reads_as_auth(message)
                    || message.contains("ftll-pin-")
                    || message.contains("Model unavailable")
                    || message.contains(LOGIN_GONE))
                .then(|| LOGIN_GONE.into());
            }
        }
        self.explain(model, message)
    }

    /// A run on `model` ended at `at`: the account its provider uses here was used.
    pub fn ran(&self, model: Option<&str>, at: Millis) {
        let Some(provider) = model.and_then(provider_of) else {
            return;
        };
        let mut state = self.state();
        if let Some(account) = state.in_use.get(provider).map(|in_use| in_use.account.clone()) {
            let last = state.used.entry(account).or_insert(at);
            *last = (*last).max(at);
        }
    }

    /// What a run on `model` that failed with `message` should say instead, when the account its
    /// provider uses is why: the account's reason ("Sign in to OpenAI again"), not the provider's
    /// raw error. `None` when no FTLL account is involved or the failure isn't its login.
    pub fn explain(&self, model: Option<&str>, message: &str) -> Option<String> {
        let provider = model.and_then(provider_of)?;
        let state = self.state();
        if provider.starts_with("ftll-pin-")
            && (reads_as_auth(message)
                || message.contains(LOGIN_GONE)
                || message.contains("Model unavailable"))
        {
            return Some(LOGIN_GONE.into());
        }
        let in_use = state.in_use.get(provider)?;
        if in_use.broken.is_none() && !reads_as_auth(message) {
            return None;
        }
        let name = ftll_protocol::credential::provider_name(provider);
        let label = &in_use.label;
        Some(match (in_use.kind, &in_use.broken) {
            (Kind::Oauth, Some(reason)) => {
                format!("Sign in to {name} again: the login {label} stopped working ({reason}).")
            }
            (Kind::Oauth, None) => format!("Sign in to {name} again: {name} refused the login {label}."),
            (_, Some(reason)) => {
                format!("{name} refused the key {label} ({reason}). Replace it in Accounts.")
            }
            (_, None) => format!("{name} refused the key {label}. Replace it in Accounts."),
        })
    }

    /// The accounts in use after a push, keeping what was known broken of the same accounts.
    fn set_in_use(&self, in_use: BTreeMap<String, InUse>) {
        let mut state = self.state();
        let before = std::mem::take(&mut state.in_use);
        state.in_use = in_use
            .into_iter()
            .map(|(provider, mut now)| {
                if let Some(was) = before.get(&provider).filter(|was| was.account == now.account) {
                    now.broken = was.broken.clone();
                }
                (provider, now)
            })
            .collect();
    }

    /// What OpenCode said of each account's login at the last scan.
    fn set_broken(&self, broken: &BTreeMap<AccountId, String>) {
        for in_use in self.state().in_use.values_mut() {
            in_use.broken = broken.get(&in_use.account).cloned();
        }
    }

    fn take_used(&self) -> Vec<(AccountId, Millis)> {
        std::mem::take(&mut self.state().used).into_iter().collect()
    }

    /// Puts back uses a report didn't deliver.
    fn restore_used(&self, used: Vec<(AccountId, Millis)>) {
        let mut state = self.state();
        for (account, at) in used {
            let last = state.used.entry(account).or_insert(at);
            *last = (*last).max(at);
        }
    }
}

/// The accounts on this machine.
pub struct Credentials {
    machine: std::sync::RwLock<MachineId>,
    store: Arc<dyn Store>,
    applier: Option<Arc<crate::loadout::Applier>>,
    up: Arc<dyn Up>,
    // A scan can spend seconds asking OpenCode about each integration. Usage reads
    // can share its view of installed logins, but apply and removal stay exclusive.
    known: tokio::sync::RwLock<Known>,
    applied: tokio::sync::watch::Sender<bool>,
    #[cfg(unix)]
    first_apply_by: tokio::time::Instant,
    scanning: tokio::sync::Mutex<()>,
    attempts: Mutex<HashMap<String, Attempt>>,
    logins: Arc<Logins>,
}

fn managed(id: &str) -> bool {
    id.starts_with(MANAGED)
}

impl Credentials {
    pub fn new(
        machine: MachineId,
        store: Arc<dyn Store>,
        applier: Option<Arc<crate::loadout::Applier>>,
        uplink: crate::mcp::UplinkSlot,
        logins: Arc<Logins>,
    ) -> Arc<Self> {
        Self::with_up(machine, store, applier, Arc::new(uplink), logins)
    }

    /// As [`Self::new`], sending uplinks through `up`.
    pub fn with_up(
        machine: MachineId,
        store: Arc<dyn Store>,
        applier: Option<Arc<crate::loadout::Applier>>,
        up: Arc<dyn Up>,
        logins: Arc<Logins>,
    ) -> Arc<Self> {
        let credentials = Arc::new(Self {
            machine: std::sync::RwLock::new(machine),
            store,
            applier,
            up,
            known: tokio::sync::RwLock::default(),
            applied: tokio::sync::watch::channel(false).0,
            #[cfg(unix)]
            first_apply_by: tokio::time::Instant::now() + Duration::from_secs(30),
            scanning: tokio::sync::Mutex::new(()),
            attempts: Mutex::new(HashMap::new()),
            logins,
        });
        #[cfg(unix)]
        let _ = credentials.logins.credentials.set(Arc::downgrade(&credentials));
        credentials
    }

    fn machine(&self) -> MachineId {
        self.machine
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Names this machine as its uplink registers it.
    pub fn set_machine(&self, machine: MachineId) {
        *self.machine.write().unwrap_or_else(PoisonError::into_inner) = machine;
    }

    async fn list(&self) -> Result<Vec<StoredCredential>, String> {
        match self.store.op(CredentialOp::List).await? {
            CredentialAnswer::List(list) => Ok(list),
            _ => Err("the backend answered a listing with something else".into()),
        }
    }

    async fn run(&self, op: CredentialOp) -> Result<(), String> {
        self.store.op(op).await.map(drop)
    }

    /// Answers one push from the commander.
    pub async fn push(self: &Arc<Self>, push: Push) -> Result<Reply, RpcError> {
        let reply = match push {
            Push::Apply {
                hash,
                accounts,
                endpoints,
                release,
            } => {
                let (results, released) = self.apply(accounts, endpoints, release).await?;
                // A copy OpenCode changed meanwhile goes up now, not at the next scan.
                let me = self.clone();
                tokio::spawn(async move { me.scan().await });
                CReply::Applied {
                    hash,
                    results,
                    released,
                }
            }
            Push::Usage { accounts } => CReply::Usage {
                reports: self.usage(accounts).await,
            },
            Push::ForgetAll => {
                self.forget_all()
                    .await
                    .map_err(|error| rpc(ErrorCode::Backend, error))?;
                return Ok(Reply::Accepted);
            }
            Push::Check {
                integration,
                value,
                endpoint,
            } => CReply::Checked {
                check: self.check(integration, value, endpoint).await?,
            },
            Push::Local => CReply::Local {
                machine: self.machine(),
                credentials: self.local().await?,
            },
            Push::Export { ids } => CReply::Exported {
                captured: self.export(&ids).await?,
            },
            Push::SignIn {
                integration,
                method,
                answers,
                label,
            } => return self.start_sign_in(integration, method, answers, label).await,
        };
        Ok(Reply::Account(reply))
    }

    /// A read never changes which login OpenCode uses. Release the lock before
    /// asking a provider and discard replies for copies that have since changed.
    async fn usage(&self, accounts: Vec<(AccountId, u64)>) -> Vec<ftll_protocol::credential::Usage> {
        use ftll_protocol::credential::{MAX_ACCOUNTS, MAX_METERS, Usage};
        use futures_util::{StreamExt, stream};
        let mut jobs = stream::iter(accounts.into_iter().take(MAX_ACCOUNTS))
            .map(|(id, version)| async move {
                let (op, sample) = {
                    let known = self.known.read().await;
                    let copy = known.copies.get(&id).filter(|copy| copy.version == version)?;
                    let op = CredentialOp::Usage {
                        local: copy.local.clone(),
                        integration: copy.integration.clone(),
                        value: copy.value.clone(),
                        endpoint: known.usage_targets.get(&id)?.clone(),
                    };
                    let new = || Sample {
                        version,
                        at: tokio::time::Instant::now(),
                        meters: Arc::default(),
                    };
                    let mut readings = known.readings.lock().unwrap_or_else(PoisonError::into_inner);
                    let sample = readings.entry(id.clone()).or_insert_with(new);
                    if sample.version != version || sample.at.elapsed() >= Duration::from_secs(30) {
                        *sample = new();
                    }
                    (op, sample.meters.clone())
                };
                let meters = sample
                    .get_or_init(|| async {
                        let Ok(CredentialAnswer::Usage(mut meters)) = self.store.op(op).await else {
                            return Vec::new();
                        };
                        meters.truncate(MAX_METERS);
                        meters
                    })
                    .await;
                let known = self.known.read().await;
                known.copies.get(&id).filter(|copy| copy.version == version)?;
                (!meters.is_empty()).then(|| Usage {
                    id,
                    version,
                    meters: meters.clone(),
                })
            })
            .buffer_unordered(4);
        let mut reports = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        while let Ok(Some(result)) = tokio::time::timeout_at(deadline, jobs.next()).await {
            reports.extend(result);
        }
        reports
    }

    /// Makes this machine's FTLL credentials those in `accounts`. See the module docs.
    async fn apply(
        &self,
        accounts: Vec<Wanted>,
        endpoints: Vec<Endpoint>,
        release: Vec<String>,
    ) -> Result<(Vec<Outcome>, Vec<String>), RpcError> {
        for account in &accounts {
            account
                .value
                .check()
                .map_err(|error| rpc(ErrorCode::BadRequest, format!("{}: {error}", account.id)))?;
        }
        let mut known = self.known.write().await;
        // Endpoints first: a credential for a provider OpenCode doesn't know yet sits unused.
        let by_provider: BTreeMap<_, _> = endpoints.iter().map(|e| (e.id.clone(), e.clone())).collect();
        #[cfg(unix)]
        {
            // A failed or cancelled apply must not let a later launch restore an old key.
            known.usage_targets.retain(|_, endpoint| endpoint.is_none());
            known.pin_targets.clear();
            if let Some(pins) = &mut known.pins {
                let removed = pins.gateway.restrict(&accounts, &by_provider);
                if !removed.is_empty() {
                    self.store.revoke(removed).await;
                }
            }
        }
        if let Some(applier) = &self.applier {
            applier.set_endpoints(endpoints).await?;
        }
        let stored = self
            .list()
            .await
            .map_err(|error| rpc(ErrorCode::Backend, error))?;
        let mut copies: BTreeMap<AccountId, Vec<&StoredCredential>> = BTreeMap::new();
        for credential in stored.iter().filter(|c| managed(&c.id)) {
            match AccountId::parse_local(&credential.id) {
                Some((account, _)) => copies.entry(account).or_default().push(credential),
                // Ours by name but no account's: a leftover; removed below.
                None => copies
                    .entry(AccountId(String::new()))
                    .or_default()
                    .push(credential),
            }
        }
        let taken: BTreeSet<&str> = stored.iter().map(|c| c.id.as_str()).collect();
        let mut results = Vec::new();
        let mut next = Known {
            reported: std::mem::take(&mut known.reported),
            ..Known::default()
        };
        let mut keep: BTreeSet<String> = BTreeSet::new();
        for wanted in &accounts {
            let mine = copies.get(&wanted.id).cloned().unwrap_or_default();
            let was = known.copies.get(&wanted.id);
            // The version a copy holds: the newer of its name's and what this machine knows of it.
            let version_of = |credential: &StoredCredential| {
                let named = AccountId::parse_local(&credential.id).map_or(0, |(_, v)| v);
                match was {
                    Some(copy) if copy.local == credential.id => named.max(copy.version),
                    _ => named,
                }
            };
            let same = mine.iter().find(|c| c.value == wanted.value);
            let newer = mine
                .iter()
                .filter(|c| version_of(c) >= wanted.version)
                .max_by_key(|c| version_of(c));
            let outcome = if let Some(copy) = same {
                keep.insert(copy.id.clone());
                if copy.label != wanted.label {
                    // OpenCode's PATCH takes a label alone; nothing waits on it.
                    let _ = self
                        .relabel(&copy.id, &wanted.label)
                        .await
                        .map_err(|error| tracing::debug!(account = %wanted.id, %error, "could not relabel"));
                }
                next.copies.insert(
                    wanted.id.clone(),
                    Copy {
                        version: wanted.version,
                        local: copy.id.clone(),
                        value: wanted.value.clone(),
                        integration: wanted.integration.clone(),
                    },
                );
                Applied::Applied
            } else if let Some(copy) = newer {
                // OpenCode refreshed it here since the version the commander has: keep ours, and
                // the scan sends it up against that version.
                keep.insert(copy.id.clone());
                next.copies.insert(
                    wanted.id.clone(),
                    Copy {
                        version: version_of(copy),
                        local: copy.id.clone(),
                        value: was
                            .filter(|was| was.local == copy.id)
                            .map_or_else(|| wanted.value.clone(), |was| was.value.clone()),
                        integration: wanted.integration.clone(),
                    },
                );
                Applied::Pending
            } else {
                let mut local = wanted.id.local(wanted.version);
                let mut n = 1;
                while taken.contains(local.as_str()) {
                    local = format!("{}-{n}", wanted.id.local(wanted.version));
                    n += 1;
                }
                let created = self
                    .run(CredentialOp::Create {
                        id: local.clone(),
                        integration: wanted.integration.clone(),
                        label: wanted.label.clone(),
                        value: wanted.value.clone(),
                        activate: wanted.active,
                    })
                    .await;
                match created {
                    Ok(()) => {
                        tracing::info!(account = %wanted.id, version = wanted.version, bytes = wanted.value.expose().len(), "account applied");
                        keep.insert(local.clone());
                        next.copies.insert(
                            wanted.id.clone(),
                            Copy {
                                version: wanted.version,
                                local,
                                value: wanted.value.clone(),
                                integration: wanted.integration.clone(),
                            },
                        );
                        Applied::Applied
                    }
                    Err(error) => {
                        tracing::warn!(account = %wanted.id, %error, "could not apply an account");
                        // The old copy, if any, stays until a new one is in.
                        for credential in &mine {
                            keep.insert(credential.id.clone());
                        }
                        Applied::Failed { reason: error }
                    }
                }
            };
            if outcome == Applied::Applied {
                #[cfg(unix)]
                if let Some(endpoint) = adapters::target(wanted, &by_provider) {
                    use ftll_protocol::credential::{LoginChoice, Pin};
                    next.pin_targets.insert(
                        wanted.id.clone(),
                        PinTarget {
                            kind: wanted.kind,
                            endpoint,
                            choice: LoginChoice {
                                pin: Pin {
                                    account: wanted.id.clone(),
                                    version: wanted.version,
                                },
                                label: wanted.label.clone(),
                                active: wanted.active,
                            },
                        },
                    );
                }
                match wanted.kind {
                    Kind::Endpoint => {
                        if let Some(endpoint) = by_provider.get(&wanted.integration) {
                            next.usage_targets
                                .insert(wanted.id.clone(), Some(endpoint.clone()));
                        }
                    }
                    Kind::Key | Kind::Oauth => {
                        next.usage_targets.insert(wanted.id.clone(), None);
                    }
                }
            }
            results.push(Outcome {
                id: wanted.id.clone(),
                version: wanted.version,
                applied: outcome,
            });
        }
        #[cfg(unix)]
        if let Some(mut pins) = known.pins.take() {
            match self.update_pins(&mut pins, &next, &stored).await {
                Ok(ids) => {
                    keep.extend(ids);
                    next.pins = Some(pins);
                }
                Err(_) => {
                    tracing::warn!("could not refresh pinned logins");
                    let _ = pins.gateway.stop().await;
                    if let Some(applier) = &self.applier {
                        let _ = applier.set_aliases(BTreeMap::new()).await;
                    }
                }
            }
        }
        // Every other FTLL copy goes: older versions, accounts removed or out of scope.
        for credential in stored.iter().filter(|c| managed(&c.id) && !keep.contains(&c.id)) {
            if let Err(error) = self
                .run(CredentialOp::Delete {
                    id: credential.id.clone(),
                })
                .await
            {
                tracing::warn!(local = %credential.id, %error, "could not remove an old copy");
            }
        }
        // The chosen account is the active one, whatever creating and removing did to the flags.
        for wanted in accounts.iter().filter(|w| w.active) {
            if let Some(copy) = next.copies.get(&wanted.id)
                && let Err(error) = self
                    .run(CredentialOp::Activate {
                        id: copy.local.clone(),
                    })
                    .await
            {
                tracing::warn!(account = %wanted.id, %error, "could not make an account active");
            }
        }
        // Logins this machine handed up, now in the vault: only once their copies are in.
        let mut released = Vec::new();
        for local in release {
            if managed(&local) {
                continue;
            }
            let applied = results
                .iter()
                .all(|r| !matches!(r.applied, Applied::Failed { .. }));
            if !applied {
                break;
            }
            match self.run(CredentialOp::Delete { id: local.clone() }).await {
                Ok(()) => released.push(local),
                Err(error) => tracing::warn!(%local, %error, "could not release a login"),
            }
        }
        next.reported
            .retain(|(account, version)| next.copies.get(account).is_some_and(|c| c.version == *version));
        self.logins.set_in_use(
            accounts
                .iter()
                .filter(|wanted| wanted.active && next.copies.contains_key(&wanted.id))
                .map(|wanted| {
                    let in_use = InUse {
                        version: wanted.version,
                        account: wanted.id.clone(),
                        label: wanted.label.clone(),
                        kind: wanted.kind,
                        broken: None,
                    };
                    (wanted.integration.clone(), in_use)
                })
                .collect(),
        );
        *known = next;
        self.applied.send_replace(true);
        Ok((results, released))
    }

    async fn relabel(&self, id: &str, label: &str) -> Result<(), String> {
        self.run(CredentialOp::Relabel {
            id: id.to_owned(),
            label: label.to_owned(),
        })
        .await
    }

    /// Deletes every FTLL credential and endpoint on this machine.
    pub async fn forget_all(&self) -> Result<(), String> {
        let mut known = self.known.write().await;
        #[cfg(unix)]
        if let Some(mut pins) = known.pins.take() {
            let removed = pins.gateway.restrict(&[], &BTreeMap::new());
            if !removed.is_empty() {
                self.store.revoke(removed).await;
            }
            let _ = pins.gateway.stop().await;
        }
        *known = Known::default();
        self.applied.send_replace(true);
        self.logins.set_in_use(BTreeMap::new());
        let mut failed = None;
        #[cfg(unix)]
        if let Some(applier) = &self.applier
            && let Err(error) = applier.set_aliases(BTreeMap::new()).await
        {
            failed = Some(error.message);
        }
        let stored = self.list().await?;
        for credential in stored.iter().filter(|c| managed(&c.id)) {
            if let Err(error) = self
                .run(CredentialOp::Delete {
                    id: credential.id.clone(),
                })
                .await
            {
                failed = Some(error);
            }
        }
        if let Some(applier) = &self.applier
            && let Err(error) = applier.set_endpoints(Vec::new()).await
        {
            failed = Some(error.message);
        }
        match failed {
            None => {
                tracing::warn!("forgot every account FTLL gave this machine");
                Ok(())
            }
            Some(error) => Err(error),
        }
    }

    /// Compares every copy with OpenCode's and sends changes up. Returns how many went up.
    pub async fn scan(&self) -> usize {
        let mut sent = self.report_used().await;
        let (rotated, broken) = {
            let _scan = self.scanning.lock().await;
            let known = self.known.read().await;
            if known.copies.is_empty() {
                return 0;
            }
            let stored = match self.list().await {
                Ok(stored) => stored,
                Err(error) => {
                    tracing::debug!(%error, "could not read OpenCode's credentials");
                    return 0;
                }
            };
            let by_id: HashMap<&str, &StoredCredential> = stored.iter().map(|c| (c.id.as_str(), c)).collect();
            let mut rotated = Vec::new();
            for (account, copy) in &known.copies {
                if let Some(now) = by_id.get(copy.local.as_str())
                    && now.value != copy.value
                    && now.value.check().is_ok()
                {
                    rotated.push((account.clone(), copy.version, now.value.clone()));
                }
            }
            let integrations: BTreeSet<String> =
                known.copies.values().map(|c| c.integration.clone()).collect();
            let problems = match self
                .store
                .op(CredentialOp::Problems {
                    integrations: integrations.into_iter().collect(),
                })
                .await
            {
                Ok(CredentialAnswer::Problems(problems)) => problems,
                _ => BTreeMap::new(),
            };
            let reasons: BTreeMap<AccountId, String> = known
                .copies
                .iter()
                .filter_map(|(account, copy)| Some((account.clone(), problems.get(&copy.local)?.clone())))
                .collect();
            self.logins.set_broken(&reasons);
            let broken: Vec<(AccountId, u64, String)> = reasons
                .into_iter()
                .filter_map(|(account, reason)| {
                    let version = known.copies.get(&account)?.version;
                    (!known.reported.contains(&(account.clone(), version)))
                        .then_some((account, version, reason))
                })
                .collect();
            (rotated, broken)
        };
        for (id, base_version, value) in rotated {
            let uplink = Uplink::Rotated {
                id: id.clone(),
                base_version,
                value: value.clone(),
            };
            match self.up(uplink).await {
                Ok(Reply::Account(CReply::Rotation { taken: true, version })) => {
                    tracing::info!(account = %id, version, "sent a refreshed login up");
                    let mut known = self.known.write().await;
                    if let Some(copy) = known.copies.get_mut(&id)
                        && copy.version == base_version
                    {
                        copy.version = version;
                        copy.value = value;
                    }
                    sent += 1;
                }
                Ok(_) => {
                    // Another machine's refresh won: the commander pushes its value here.
                    tracing::info!(account = %id, "another machine refreshed this login first");
                    sent += 1;
                }
                Err(error) => tracing::debug!(account = %id, %error, "could not send a refreshed login up"),
            }
        }
        for (id, version, reason) in broken {
            let uplink = Uplink::Broken {
                id: id.clone(),
                version,
                reason,
            };
            if self.up(uplink).await.is_ok() {
                self.known.write().await.reported.insert((id, version));
                sent += 1;
            }
        }
        sent
    }

    /// Sends up which accounts runs used since the last report (S5). Returns how many reports
    /// went: none, or one.
    async fn report_used(&self) -> usize {
        let mut used = self.logins.take_used();
        if used.is_empty() {
            return 0;
        }
        let later = used.split_off(used.len().min(ftll_protocol::credential::MAX_USED));
        self.logins.restore_used(later);
        match self.up(Uplink::Used { used: used.clone() }).await {
            Ok(_) => 1,
            Err(error) => {
                tracing::debug!(%error, "could not report which accounts were used");
                self.logins.restore_used(used);
                0
            }
        }
    }

    /// Scans every [`SCAN`] for as long as the process runs.
    pub async fn watch(self: Arc<Self>, every: Duration) {
        let mut tick = tokio::time::interval(every);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            self.scan().await;
        }
    }

    async fn up(&self, uplink: Uplink) -> Result<Reply, String> {
        self.up.up(uplink).await
    }

    /// Asks the provider whether `value` works.
    async fn check(
        &self,
        integration: String,
        value: Value,
        endpoint: Option<Endpoint>,
    ) -> Result<ftll_protocol::credential::Check, RpcError> {
        use ftll_protocol::credential::Check;
        if let Some(endpoint) = &endpoint {
            let ours = self
                .applier
                .as_ref()
                .is_some_and(|applier| applier.has_endpoint(&endpoint.id));
            let known = matches!(
                self.store
                    .op(CredentialOp::Known {
                        integration: endpoint.id.clone()
                    })
                    .await,
                Ok(CredentialAnswer::Known(true))
            );
            if known && !ours {
                return Ok(Check::Rejected {
                    reason: format!(
                        "OpenCode already has a provider called {}; give the endpoint another name",
                        endpoint.id
                    ),
                });
            }
        }
        match self
            .store
            .op(CredentialOp::Check {
                integration,
                value,
                endpoint,
            })
            .await
        {
            Ok(CredentialAnswer::Check(check)) => Ok(check),
            Ok(_) => Err(rpc(
                ErrorCode::Internal,
                "the backend answered a check with something else",
            )),
            Err(error) => Ok(Check::Unchecked { reason: error }),
        }
    }

    /// The credentials in OpenCode FTLL doesn't manage.
    async fn local(&self) -> Result<Vec<Local>, RpcError> {
        let stored = self
            .list()
            .await
            .map_err(|error| rpc(ErrorCode::Backend, error))?;
        Ok(stored
            .into_iter()
            .filter(|c| !managed(&c.id))
            .map(|c| {
                let info = c.value.info();
                Local {
                    kind: info.as_ref().map_or(Kind::Key, |info| info.kind),
                    unsupported: info.err(),
                    id: c.id,
                    integration: c.integration,
                    label: c.label,
                    active: c.active,
                }
            })
            .collect())
    }

    /// The local credentials `ids`, values included, for the commander to keep.
    async fn export(&self, ids: &[String]) -> Result<Vec<Captured>, RpcError> {
        let stored = self
            .list()
            .await
            .map_err(|error| rpc(ErrorCode::Backend, error))?;
        let mut out = Vec::new();
        for id in ids {
            let Some(credential) = stored.iter().find(|c| &c.id == id && !managed(&c.id)) else {
                return Err(rpc(
                    ErrorCode::NotFound,
                    format!("this machine's OpenCode has no credential {id} of its own"),
                ));
            };
            credential
                .value
                .check()
                .map_err(|error| rpc(ErrorCode::BadRequest, format!("{id}: {error}")))?;
            out.push(Captured {
                origin: credential.id.clone(),
                integration: credential.integration.clone(),
                label: credential.label.clone(),
                value: credential.value.clone(),
            });
        }
        Ok(out)
    }

    /// Starts a sign-in whose login is handed up when it completes.
    async fn start_sign_in(
        &self,
        integration: String,
        method: String,
        answers: BTreeMap<String, String>,
        label: Option<String>,
    ) -> Result<Reply, RpcError> {
        let before: BTreeSet<String> = self
            .list()
            .await
            .map_err(|error| rpc(ErrorCode::Backend, error))?
            .into_iter()
            .map(|c| c.id)
            .collect();
        let started = self
            .store
            .sign_in(SignInStep::Start {
                provider: integration.clone(),
                method,
                answers,
                label: label.clone(),
            })
            .await
            .map_err(|error| rpc(ErrorCode::Backend, error))?;
        let SignInOutcome::Started {
            attempt,
            url,
            instructions,
            paste,
            expires_at,
        } = started
        else {
            return Err(rpc(ErrorCode::Backend, "the sign-in didn't start"));
        };
        {
            let mut attempts = self.attempts.lock().unwrap_or_else(PoisonError::into_inner);
            if attempts.len() >= MAX_ATTEMPTS {
                attempts.clear();
            }
            attempts.insert(
                attempt.clone(),
                Attempt {
                    integration: integration.clone(),
                    before,
                    label,
                },
            );
        }
        Ok(Reply::Provider(provider::Reply::SignIn {
            sign_in: SignIn {
                machine: self.machine(),
                provider: integration,
                attempt,
                url,
                code: provider::code_in(&instructions),
                instructions,
                paste,
                expires_at,
            },
        }))
    }

    /// Whether `attempt` is a sign-in whose login goes to the commander.
    pub fn captures(&self, attempt: &str) -> bool {
        self.attempts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains_key(attempt)
    }

    /// Hands the login sign-in `attempt` made up to the commander. Returns how many it kept.
    pub async fn capture(&self, attempt: &str) -> Result<usize, String> {
        let Some(started) = self
            .attempts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(attempt)
            .cloned()
        else {
            return Ok(0);
        };
        let stored = self.list().await?;
        let new: Vec<&StoredCredential> = stored
            .iter()
            .filter(|c| {
                !managed(&c.id) && c.integration == started.integration && !started.before.contains(&c.id)
            })
            .collect();
        if new.is_empty() {
            return Err("the sign-in finished but OpenCode kept no login".into());
        }
        let mut kept = 0;
        for credential in new {
            credential.value.check()?;
            let captured = Captured {
                origin: credential.id.clone(),
                integration: credential.integration.clone(),
                label: started.label.clone().unwrap_or_else(|| credential.label.clone()),
                value: credential.value.clone(),
            };
            match self
                .up(Uplink::Captured {
                    captured,
                    attempt: attempt.to_owned(),
                })
                .await?
            {
                Reply::Account(CReply::Kept { id, version }) => {
                    tracing::info!(account = %id, version, "handed a new login to the construct");
                    kept += 1;
                }
                other => return Err(format!("the construct answered a capture with {other:?}")),
            }
        }
        self.attempts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(attempt);
        Ok(kept)
    }
}

/// Answers a `provider.sign_in_wait` or `provider.sign_in_code` for a sign-in started for capture:
/// once OpenCode says it completed, the login goes up before the answer does.
pub async fn after_sign_in(
    credentials: &Credentials,
    attempt: &str,
    answer: Result<Reply, RpcError>,
) -> Result<Reply, RpcError> {
    let complete = matches!(
        &answer,
        Ok(Reply::Provider(provider::Reply::SignInState {
            state: provider::SignInState::Complete
        }))
    );
    if !complete || !credentials.captures(attempt) {
        return answer;
    }
    match credentials.capture(attempt).await {
        Ok(_) => answer,
        Err(error) => Ok(Reply::Provider(provider::Reply::SignInState {
            state: provider::SignInState::Failed {
                message: format!(
                    "Signed in on this machine, but the login didn't reach the construct ({error}). Import it from Accounts."
                ),
            },
        })),
    }
}
