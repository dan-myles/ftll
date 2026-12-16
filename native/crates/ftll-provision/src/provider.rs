//! What the commander asks of a machine provider, in the provider's own terms: create a VM, read
//! it, list the ones this commander owns, stop, resume, delete, extend its auto-stop and run one
//! command in it. [`crate::boat::BoatProvider`] speaks Boat's REST API; [`crate::mock::MockProvider`]
//! stands in for it in tests, with faults.
//!
//! A provider never sees FTLL's state and keeps none of its own: the ledger ([`crate::ledger`])
//! is the commander's record, and the provider's answers only ever update it.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// A boxed future, so a provider can live behind `dyn MachineProvider`.
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The label every VM this commander creates carries, valued with the commander's id.
pub const OWNER_LABEL: &str = "ftll.commander";
/// The label naming the intent that created a VM.
pub const INTENT_LABEL: &str = "ftll.intent";

/// A VM's size, in the provider's words. Boat: `small`, `default`, `large`, `xlarge`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Size {
    Small,
    Default,
    Large,
    Xlarge,
}

impl Size {
    pub const ALL: [Size; 4] = [Size::Small, Size::Default, Size::Large, Size::Xlarge];

    pub fn as_str(self) -> &'static str {
        match self {
            Size::Small => "small",
            Size::Default => "default",
            Size::Large => "large",
            Size::Xlarge => "xlarge",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Size::ALL.into_iter().find(|size| size.as_str() == text)
    }

    /// Boat's list price per running hour, in millionths of a dollar (docs.boat.dev/pricing,
    /// 2026-12-14). A stopped VM costs nothing but its kept disk.
    pub fn micro_dollars_per_hour(self) -> u64 {
        match self {
            Size::Small => 18_000,
            Size::Default => 36_000,
            Size::Large => 72_000,
            Size::Xlarge => 200_000,
        }
    }

    /// vCPUs and memory in GB, for the tile.
    pub fn shape(self) -> (u32, u32) {
        match self {
            Size::Small => (2, 4),
            Size::Default => (4, 8),
            Size::Large => (8, 16),
            Size::Xlarge => (16, 32),
        }
    }
}

/// What to create. Serialised into the intent, so a retry sends exactly the same request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spec {
    pub size: Size,
    /// Seconds before the provider stops the VM by itself.
    pub ttl_secs: u64,
    /// The VM's display name at the provider.
    pub name: String,
    /// Named rentals join with a generated satellite id. Older rentals joined with `name`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub satellite: Option<String>,
    /// Every label, the ownership ones included.
    pub labels: BTreeMap<String, String>,
}

/// The provider's view of a VM's life, mapped onto a few states FTLL acts on. The provider's own
/// word stays beside it in [`Vm::status`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VmState {
    /// Being made or started; not yet taking commands.
    Starting,
    /// Running and taking commands.
    Running,
    /// Saving its disk on the way to stopped.
    Stopping,
    /// Stopped, its disk kept; not billed for compute.
    Stopped,
    /// Failed at the provider.
    Errored,
    /// Gone: deleted, or a create the provider gave up on.
    Deleted,
}

impl VmState {
    pub fn is_billed(self) -> bool {
        matches!(self, VmState::Starting | VmState::Running)
    }
}

/// A VM as the provider reports it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Vm {
    pub id: String,
    pub state: VmState,
    /// The provider's own state word, shown as is.
    pub status: String,
    pub labels: BTreeMap<String, String>,
    pub size: Option<Size>,
    /// When the provider stops it by itself, in Unix milliseconds; `None` when it never does.
    pub stops_at: Option<i64>,
    /// The provider's figure for what it has cost, in millionths of a dollar, when it gives one.
    pub cost_micro_dollars: Option<u64>,
    /// Why it is errored or stopped, as the provider says.
    pub reason: Option<String>,
}

impl Vm {
    /// Whether this VM carries `commander`'s ownership label. Every caller that acts on a listed
    /// VM checks it again, whatever filter the list used.
    pub fn owned_by(&self, commander: &str) -> bool {
        self.labels
            .get(OWNER_LABEL)
            .is_some_and(|owner| owner == commander)
    }

    pub fn intent(&self) -> Option<&str> {
        self.labels.get(INTENT_LABEL).map(String::as_str)
    }
}

/// What a key can do, from the cheapest read-only call that answers it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyInfo {
    /// The account the key belongs to, when the provider says.
    pub account: Option<String>,
    /// The key's preset or action list, when the provider says.
    pub scope: Option<String>,
}

/// The output of one command run in a VM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecOutcome {
    pub exit_code: i32,
    /// The tail of what it printed, at most [`EXEC_OUTPUT_CAP`] bytes.
    pub output: String,
}

/// The most output kept from one command.
pub const EXEC_OUTPUT_CAP: usize = 32 * 1024;

/// One command to run in a VM. `stdin` is where anything sensitive goes: providers (Boat) keep the
/// command line in a history but not its input.
pub struct Exec {
    pub command: String,
    pub stdin: zeroize::Zeroizing<String>,
    pub timeout: Duration,
}

impl std::fmt::Debug for Exec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Exec")
            .field("command", &self.command)
            .field("stdin", &format_args!("<{} bytes>", self.stdin.len()))
            .field("timeout", &self.timeout)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProviderError {
    /// No key, or the provider refused it.
    #[error("the provider refused the key: {0}")]
    Unauthorized(String),
    /// The key lacks an action, or the plan lacks a feature.
    #[error("the provider forbids this: {0}")]
    Forbidden(String),
    #[error("the provider has no such VM")]
    NotFound,
    /// A limit is full; try again after the wait.
    #[error("the provider's limit is full ({code}); try again in {retry_after:?}")]
    RateLimited { code: String, retry_after: Duration },
    /// The VM's state refuses the call (stopping, still starting, an idempotency key in use).
    #[error("the provider refused it in this state: {code}: {message}")]
    Conflict { code: String, message: String },
    /// The outcome is unknown: a timeout, a dropped connection or a 5xx. Safe to retry only when
    /// the call is idempotent.
    #[error("the provider didn't answer clearly: {0}")]
    Transient(String),
    /// The vault holding the key is locked or unavailable. Nothing was sent.
    #[error("{0}")]
    Vault(String),
}

impl ProviderError {
    /// Whether the same call may be sent again unchanged.
    pub fn retryable(&self) -> bool {
        match self {
            ProviderError::RateLimited { .. } | ProviderError::Transient(_) => true,
            ProviderError::Conflict { code, .. } => matches!(
                code.as_str(),
                "idempotency_in_progress" | "sandbox_starting" | "sandbox_restoring" | "sandbox_resuming"
            ),
            _ => false,
        }
    }

    /// How long to wait before a retry, when the provider said.
    pub fn retry_after(&self) -> Option<Duration> {
        match self {
            ProviderError::RateLimited { retry_after, .. } => Some(*retry_after),
            _ => None,
        }
    }
}

pub type Result<T> = std::result::Result<T, ProviderError>;

/// A machine provider. Every call is one request with a deadline; none retries by itself, so the
/// caller decides what is safe to send twice.
pub trait MachineProvider: Send + Sync {
    /// The provider's name in FTLL: `boat`.
    fn name(&self) -> &'static str;

    /// Checks the key with the cheapest read-only call.
    fn validate(&self) -> BoxFuture<'_, Result<KeyInfo>>;

    /// Creates a VM. The same `idempotency_key` with the same spec gives the same VM.
    fn create<'a>(&'a self, spec: &'a Spec, idempotency_key: &'a str) -> BoxFuture<'a, Result<Vm>>;

    fn get<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<Vm>>;

    /// Every VM labelled as `commander`'s, in any state, the stopped ones included.
    fn list_owned<'a>(&'a self, commander: &'a str) -> BoxFuture<'a, Result<Vec<Vm>>>;

    fn stop<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<()>>;

    fn resume<'a>(&'a self, id: &'a str, ttl_secs: u64) -> BoxFuture<'a, Result<()>>;

    /// Deletes a VM and its disk for good.
    fn delete<'a>(&'a self, id: &'a str) -> BoxFuture<'a, Result<()>>;

    /// Moves the auto-stop to `ttl_secs` from now, never earlier than it is.
    fn extend<'a>(&'a self, id: &'a str, ttl_secs: u64) -> BoxFuture<'a, Result<()>>;

    /// Runs one command as the VM's user and waits for it.
    fn exec<'a>(&'a self, id: &'a str, exec: Exec) -> BoxFuture<'a, Result<ExecOutcome>>;
}
