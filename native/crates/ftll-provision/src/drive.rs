//! The flows that change a rented machine, each one resumable from the ledger after a crash:
//!
//! - **Create**: the intent is recorded with its idempotency key (guardrails checked in the same
//!   transaction), then the provider is asked, then its id is saved; then readiness is polled
//!   with backoff, the pinned release is verified, a one-use pairing is minted, the setup script
//!   runs, and the machine is **ready only once its satellite registered and is healthy**.
//! - **Stop** keeps the disk; **resume** brings the satellite back without pairing again.
//! - **Drain** cordons the machine (no new threads, builds or leases), waits for running work,
//!   then stops or deletes it.
//! - **Delete** removes the VM and its disk, then forgets the satellite.
//!
//! Every flow on one machine holds that machine's lock, so a stop racing a delete, or a retry
//! racing a reconcile, acts once, and each re-reads the ledger under the lock before acting.
//!
//! The commander plugs in through two traits: [`Fleet`] (pairing, health, load, cordon, forget)
//! and [`Pinner`] (the verified release). Everything else is the provider and the ledger.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::bootstrap::{self, Layout, PairingLink, Pins};
use crate::ledger::{Health, Intent, Ledger, LedgerError, Op, ProviderState, Request};
use crate::provider::{BoxFuture, Exec, MachineProvider, ProviderError, VmState};

/// What the commander tells the driver about a machine's satellite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FleetView {
    /// The FTLL machine id, once a satellite registered with this intent's pairing.
    pub machine: Option<String>,
    pub health: Health,
    /// Threads, builds and leases running on it.
    pub busy: u32,
}

/// The commander's side of a rented machine.
pub trait Fleet: Send + Sync {
    /// Mints a one-use satellite pairing for this intent, carrying its duties.
    fn pair<'a>(&'a self, intent: &'a Intent) -> BoxFuture<'a, std::result::Result<PairingLink, String>>;
    /// The satellite paired for this intent, if any, and how it is.
    fn view<'a>(&'a self, intent: &'a Intent) -> BoxFuture<'a, FleetView>;
    /// Stops (or allows again) new threads, builds and leases on a machine.
    fn cordon<'a>(&'a self, machine: &'a str, on: bool) -> BoxFuture<'a, std::result::Result<(), String>>;
    /// Revokes a deleted machine's satellite.
    fn forget<'a>(&'a self, machine: &'a str) -> BoxFuture<'a, std::result::Result<(), String>>;
}

/// The verified release to install.
pub trait Pinner: Send + Sync {
    /// Pins for a new machine, or why the release can't be trusted.
    fn pins(&self) -> BoxFuture<'_, std::result::Result<Pins, String>>;
}

/// How long each wait may take. Real defaults; tests run with Tokio's clock paused.
#[derive(Debug, Clone)]
pub struct Patience {
    pub ready: Duration,
    pub setup: Duration,
    pub register: Duration,
    pub stop: Duration,
    pub drain: Duration,
    /// Attempts at one provider call that may be retried.
    pub attempts: u32,
}

impl Default for Patience {
    fn default() -> Self {
        Self {
            ready: Duration::from_secs(10 * 60),
            setup: Duration::from_secs(20 * 60),
            register: Duration::from_secs(5 * 60),
            stop: Duration::from_secs(10 * 60),
            drain: Duration::from_secs(60 * 60),
            attempts: 6,
        }
    }
}

/// After a drain, what happens to the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterDrain {
    Stop,
    Delete,
}

#[derive(Debug, thiserror::Error)]
pub enum DriveError {
    #[error(transparent)]
    Ledger(#[from] LedgerError),
    #[error(transparent)]
    Provider(#[from] ProviderError),
    #[error("{0}")]
    Failed(String),
}

pub type Result<T> = std::result::Result<T, DriveError>;

pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

pub struct Driver {
    pub provider: Arc<dyn MachineProvider>,
    pub ledger: Arc<Mutex<Ledger>>,
    pub fleet: Arc<dyn Fleet>,
    pub pinner: Arc<dyn Pinner>,
    pub commander: String,
    pub layout: Mutex<Layout>,
    pub patience: Patience,
    pub clock: Clock,
    /// Wakes setup waits. The ledger decides which rental was cancelled, including after restart.
    cancelled: tokio::sync::watch::Sender<()>,
    locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

fn backoff(attempt: u32) -> Duration {
    Duration::from_millis((1000u64 << attempt.min(4)).min(15_000))
}

impl Driver {
    pub fn new(
        provider: Arc<dyn MachineProvider>,
        ledger: Arc<Mutex<Ledger>>,
        fleet: Arc<dyn Fleet>,
        pinner: Arc<dyn Pinner>,
        commander: String,
    ) -> Self {
        Self {
            provider,
            ledger,
            fleet,
            pinner,
            commander,
            layout: Mutex::new(Layout::boat()),
            patience: Patience::default(),
            clock: Arc::new(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_millis() as i64)
            }),
            cancelled: tokio::sync::watch::Sender::new(()),
            locks: Mutex::new(HashMap::new()),
        }
    }

    fn now(&self) -> i64 {
        (self.clock)()
    }

    fn ledger(&self) -> std::sync::MutexGuard<'_, Ledger> {
        self.ledger.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn lock_for(&self, id: &str) -> Arc<tokio::sync::Mutex<()>> {
        self.locks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(id.to_owned())
            .or_default()
            .clone()
    }

    /// Whether no flow holds this machine right now.
    pub(crate) fn idle(&self, id: &str) -> bool {
        self.lock_for(id).try_lock().is_ok()
    }

    fn current(&self, id: &str) -> Result<Intent> {
        self.ledger()
            .get(id)?
            .ok_or(DriveError::Ledger(LedgerError::NotFound))
    }

    /// One provider call, retried while the provider says a retry is safe.
    async fn retrying<T, F>(&self, mut call: F) -> std::result::Result<T, ProviderError>
    where
        F: FnMut() -> BoxFuture<'static, std::result::Result<T, ProviderError>>,
    {
        let mut attempt = 0;
        loop {
            match call().await {
                Err(error) if error.retryable() && attempt + 1 < self.patience.attempts => {
                    tokio::time::sleep(error.retry_after().unwrap_or_else(|| backoff(attempt))).await;
                    attempt += 1;
                }
                other => return other,
            }
        }
    }

    // ---- create ----

    /// Records the intent (guardrails checked atomically) and returns it. Call [`Driver::run`] to
    /// carry it out.
    pub fn record(&self, request: &Request) -> Result<Intent> {
        let now = self.now();
        Ok(self.ledger().begin_create(request, &self.commander, now)?)
    }

    /// A client resend names the original rental even across a restart.
    pub fn record_once(&self, request: &Request, key: &str) -> Result<(Intent, bool)> {
        Ok(self
            .ledger()
            .record(request, &self.commander, self.now(), Some(key))?)
    }

    /// Claim cancellation under the same ledger lock as the transition to ready. The setup
    /// task holds the per-machine lock through provider calls, so wake it without waiting on it.
    pub fn request_cancel(&self, id: &str) -> Result<()> {
        let mut ledger = self.ledger();
        let intent = ledger.get(id)?.ok_or(LedgerError::NotFound)?;
        match intent.op {
            Some(Op::Cancel) => return Ok(()),
            Some(Op::Create | Op::Bootstrap) if !intent.is_ready() => {}
            _ => {
                return Err(DriveError::Failed(
                    "Setup has ended. Check the machine before deleting it.".into(),
                ));
            }
        }
        ledger.set_op(id, Some(Op::Cancel), self.now())?;
        self.cancelled.send_replace(());
        Ok(())
    }

    /// Finish a cancellation even if setup never started or the Construct restarted.
    pub async fn finish_cancel(&self, id: &str) -> Result<Intent> {
        let lock = self.lock_for(id);
        let _held = lock.lock().await;
        let intent = self.current(id)?;
        if intent.op != Some(Op::Cancel) {
            return Ok(intent);
        }
        self.delete_locked(id).await
    }

    /// Carries an intent to ready from wherever it stands. Safe to call again after a crash.
    pub async fn run(&self, id: &str) -> Result<Intent> {
        let lock = self.lock_for(id);
        let _held = lock.lock().await;
        let outcome = self.run_locked(id).await;
        {
            let mut ledger = self.ledger();
            let latest = ledger.get(id)?.ok_or(LedgerError::NotFound)?;
            if latest.op != Some(Op::Cancel) {
                if let Err(error) = &outcome {
                    tracing::warn!(intent = id, "rented machine setup failed: {error}");
                    ledger.fail(id, &error.to_string(), self.now())?;
                }
                return outcome;
            }
        }
        self.delete_locked(id).await
    }

    async fn run_locked(&self, id: &str) -> Result<Intent> {
        let mut intent = self.current(id)?;
        if intent.op == Some(Op::Cancel) {
            return Ok(intent);
        }
        match intent.provider_state {
            ProviderState::Deleted => return Ok(intent),
            ProviderState::Stopped | ProviderState::Stopping => return Ok(intent),
            _ => {}
        }
        if intent.provider_id.is_none() {
            intent = self.create(intent).await?;
        }
        // A create must settle before deletion looks for its VM. The remaining waits can
        // end immediately, including the long wait for a detached setup script.
        let mut changed = self.cancelled.subscribe();
        let cancelled = async {
            loop {
                let latest = self.current(id)?;
                if latest.op == Some(Op::Cancel) {
                    return Ok(latest);
                }
                changed.changed().await.expect("driver owns the sender");
            }
        };
        tokio::select! {
            biased;
            result = cancelled => result,
            result = async {
                let mut running = self.wait_running(&intent).await?;
                if running.health == Health::Pending {
                    running = self.setup(running).await?;
                }
                self.wait_healthy(running).await
            } => result,
        }
    }

    async fn create(&self, intent: Intent) -> Result<Intent> {
        // A crash may have left the VM made but its id unsaved: look for it by its intent label
        // before sending the create again, so a retry after Boat's 24-hour key memory can't make
        // a second machine.
        if let Some(vm) = self.find_by_intent(&intent.id).await? {
            return self.adopt(&intent.id, &vm);
        }
        // A cancelled request may have reached Boat. Let the in-flight call finish, but
        // don't send another create while cancellation is waiting for the machine lock.
        let mut attempt = 0;
        let vm = loop {
            let latest = self.current(&intent.id)?;
            if latest.op == Some(Op::Cancel) {
                return Ok(latest);
            }
            match self.provider.create(&intent.spec, &intent.idempotency_key).await {
                Err(error) if error.retryable() && attempt + 1 < self.patience.attempts => {
                    tokio::time::sleep(error.retry_after().unwrap_or_else(|| backoff(attempt))).await;
                    attempt += 1;
                }
                outcome => break outcome?,
            }
        };
        self.adopt(&intent.id, &vm)
    }

    fn adopt(&self, id: &str, vm: &crate::provider::Vm) -> Result<Intent> {
        let now = self.now();
        if !vm.owned_by(&self.commander) || vm.intent() != Some(id) {
            return Err(DriveError::Failed(
                "The provider answered with a machine this construct didn't ask for.".into(),
            ));
        }
        let mut ledger = self.ledger();
        ledger.set_provider_id(id, &vm.id, now)?;
        let intent = ledger.observe(id, vm, now)?;
        if intent.provider_id.as_deref() != Some(vm.id.as_str()) {
            return Err(DriveError::Failed(
                "This intent already has another machine.".into(),
            ));
        }
        Ok(intent)
    }

    async fn find_by_intent(&self, id: &str) -> Result<Option<crate::provider::Vm>> {
        let provider = self.provider.clone();
        let commander = self.commander.clone();
        let vms = self
            .retrying(move || {
                let provider = provider.clone();
                let commander = commander.clone();
                Box::pin(async move { provider.list_owned(&commander).await })
            })
            .await?;
        Ok(vms.into_iter().find(|vm| {
            vm.owned_by(&self.commander) && vm.intent() == Some(id) && vm.state != VmState::Deleted
        }))
    }

    async fn read(&self, intent: &Intent) -> Result<Intent> {
        let provider_id = intent
            .provider_id
            .clone()
            .ok_or_else(|| DriveError::Failed("The machine has no provider id yet.".into()))?;
        let provider = self.provider.clone();
        let got = self
            .retrying(move || {
                let provider = provider.clone();
                let provider_id = provider_id.clone();
                Box::pin(async move { provider.get(&provider_id).await })
            })
            .await;
        let now = self.now();
        match got {
            Ok(vm) => Ok(self.ledger().observe(&intent.id, &vm, now)?),
            Err(ProviderError::NotFound) => {
                self.ledger().mark_deleted(&intent.id, now)?;
                Err(DriveError::Failed(
                    "The machine was deleted at the provider.".into(),
                ))
            }
            Err(error) => Err(error.into()),
        }
    }

    async fn wait_running(&self, intent: &Intent) -> Result<Intent> {
        let deadline = tokio::time::Instant::now() + self.patience.ready;
        let mut attempt = 0;
        loop {
            let now = self.read(intent).await?;
            match now.provider_state {
                ProviderState::Running => return Ok(now),
                ProviderState::Errored => {
                    return Err(DriveError::Failed(format!(
                        "The provider reports an error: {}",
                        now.error.clone().unwrap_or_default()
                    )));
                }
                ProviderState::Stopped | ProviderState::Stopping => {
                    return Err(DriveError::Failed(
                        "The machine stopped before it was ready.".into(),
                    ));
                }
                _ => {}
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(DriveError::Failed(format!(
                    "The machine wasn't running after {} minutes. It's still there: stop or delete it.",
                    self.patience.ready.as_secs() / 60
                )));
            }
            tokio::time::sleep(backoff(attempt)).await;
            attempt += 1;
        }
    }

    async fn setup(&self, intent: Intent) -> Result<Intent> {
        let now = self.now();
        // A resume keeps its disk. Only the initial rental can be cancelled and discarded.
        if intent.op != Some(Op::Resume) {
            let mut ledger = self.ledger();
            let latest = ledger.get(&intent.id)?.ok_or(LedgerError::NotFound)?;
            if latest.op == Some(Op::Cancel) {
                return Ok(latest);
            }
            ledger.set_op(&intent.id, Some(Op::Bootstrap), now)?;
        }
        let pins = self.pinner.pins().await.map_err(DriveError::Failed)?;
        let link = self.fleet.pair(&intent).await.map_err(DriveError::Failed)?;
        let layout = self.layout.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let script = bootstrap::script(&pins, &link, intent.satellite(), &layout)
            .map_err(|e| DriveError::Failed(e.to_string()))?;
        drop(link);
        let provider_id = intent.provider_id.clone().unwrap_or_default();
        let exec = Exec {
            command: "bash -s".into(),
            stdin: script,
            timeout: self.patience.setup,
        };
        // Never retried blindly: a pairing works once, and a timeout may mean it is still running.
        let outcome = self.provider.exec(&provider_id, exec).await?;
        if outcome.exit_code != 0 {
            let tail: String = outcome
                .output
                .lines()
                .rev()
                .take(6)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect::<Vec<_>>()
                .join("\n");
            let now = self.now();
            // The pairing is spent; the next attempt mints a new one.
            self.ledger().set_health(&intent.id, Health::Pending, now)?;
            return Err(DriveError::Failed(format!(
                "{} (exit {})\n{tail}",
                bootstrap::explain(outcome.exit_code),
                outcome.exit_code
            )));
        }
        let now = self.now();
        let mut ledger = self.ledger();
        ledger.set_health(&intent.id, Health::Pairing, now)?;
        Ok(ledger.get(&intent.id)?.ok_or(LedgerError::NotFound)?)
    }

    /// Waits until the satellite registered and passed the health check, then marks it ready.
    async fn wait_healthy(&self, intent: Intent) -> Result<Intent> {
        let deadline = tokio::time::Instant::now() + self.patience.register;
        let mut attempt = 0;
        loop {
            let view = self.fleet.view(&intent).await;
            let now = self.now();
            {
                let mut ledger = self.ledger();
                let latest = ledger.get(&intent.id)?.ok_or(LedgerError::NotFound)?;
                if latest.op == Some(Op::Cancel) {
                    return Ok(latest);
                }
                if let Some(machine) = &view.machine {
                    ledger.set_machine(&intent.id, machine, now)?;
                }
                if view.health != Health::Pending && view.health != Health::Pairing {
                    ledger.set_health(&intent.id, view.health, now)?;
                }
                if view.health == Health::Healthy {
                    ledger.set_op(&intent.id, None, now)?;
                    ledger.clear_error(&intent.id, now)?;
                    return Ok(ledger.get(&intent.id)?.ok_or(LedgerError::NotFound)?);
                }
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(DriveError::Failed(format!(
                    "The machine is running but its FTLL didn't register and pass its health check within {} minutes.",
                    self.patience.register.as_secs() / 60
                )));
            }
            tokio::time::sleep(backoff(attempt)).await;
            attempt += 1;
        }
    }

    // ---- stop, resume, drain, delete ----

    /// Stops a machine, keeping its disk. Running work on it ends; [`Driver::drain`] waits first.
    pub async fn stop(&self, id: &str) -> Result<Intent> {
        let lock = self.lock_for(id);
        let _held = lock.lock().await;
        self.stop_locked(id).await
    }

    async fn stop_locked(&self, id: &str) -> Result<Intent> {
        let intent = self.current(id)?;
        match intent.provider_state {
            ProviderState::Deleted => return Err(DriveError::Failed("This machine was deleted.".into())),
            ProviderState::Stopped => return Ok(intent),
            _ => {}
        }
        let Some(provider_id) = intent.provider_id.clone() else {
            return Err(DriveError::Failed(
                "This machine's create hasn't been confirmed yet. Wait for it, or delete it.".into(),
            ));
        };
        let now = self.now();
        self.ledger().set_op(id, Some(Op::Stop), now)?;
        let provider = self.provider.clone();
        let sent = self
            .retrying(move || {
                let provider = provider.clone();
                let provider_id = provider_id.clone();
                Box::pin(async move { provider.stop(&provider_id).await })
            })
            .await;
        match sent {
            Ok(()) | Err(ProviderError::Conflict { .. }) => {}
            Err(error) => return Err(error.into()),
        }
        let deadline = tokio::time::Instant::now() + self.patience.stop;
        let mut attempt = 0;
        loop {
            let now = self.read(&intent).await?;
            if now.provider_state == ProviderState::Stopped {
                let at = self.now();
                self.ledger().set_op(id, None, at)?;
                return self.current(id);
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(DriveError::Failed("The machine is still stopping.".into()));
            }
            tokio::time::sleep(backoff(attempt)).await;
            attempt += 1;
        }
    }

    /// Resumes a stopped machine within the guardrails; ready again once its satellite is back.
    pub async fn resume(&self, id: &str) -> Result<Intent> {
        let lock = self.lock_for(id);
        let _held = lock.lock().await;
        let intent = self.current(id)?;
        if intent.provider_state != ProviderState::Stopped && intent.provider_state != ProviderState::Errored
        {
            return Ok(intent);
        }
        let Some(provider_id) = intent.provider_id.clone() else {
            return Err(DriveError::Failed("This machine has nothing to resume.".into()));
        };
        let now = self.now();
        let intent = self.ledger().check_resume(id, now)?;
        let ttl = intent.spec.ttl_secs;
        let provider = self.provider.clone();
        let outcome = async {
            self.retrying(move || {
                let provider = provider.clone();
                let provider_id = provider_id.clone();
                Box::pin(async move { provider.resume(&provider_id, ttl).await })
            })
            .await?;
            let intent = self.wait_running(&intent).await?;
            if let Some(machine) = &intent.machine {
                self.fleet
                    .cordon(machine, false)
                    .await
                    .map_err(DriveError::Failed)?;
            }
            if intent.health == Health::Pending {
                let intent = self.setup(intent).await?;
                return self.wait_healthy(intent).await;
            }
            self.wait_healthy(intent).await
        }
        .await;
        if let Err(error) = &outcome {
            let now = self.now();
            self.ledger().fail(id, &error.to_string(), now)?;
        }
        outcome
    }

    /// Cordons a machine, waits for its running work (up to the drain patience), then stops or
    /// deletes it. Work still running at the deadline ends with the machine.
    pub async fn drain(&self, id: &str, then: AfterDrain) -> Result<Intent> {
        let lock = self.lock_for(id);
        let _held = lock.lock().await;
        let intent = self.current(id)?;
        let now = self.now();
        self.ledger().set_op(id, Some(Op::Drain), now)?;
        if let Some(machine) = &intent.machine {
            self.fleet
                .cordon(machine, true)
                .await
                .map_err(DriveError::Failed)?;
            let deadline = tokio::time::Instant::now() + self.patience.drain;
            let mut attempt = 0;
            while self.fleet.view(&intent).await.busy > 0 && tokio::time::Instant::now() < deadline {
                tokio::time::sleep(backoff(attempt)).await;
                attempt += 1;
            }
        }
        match then {
            AfterDrain::Stop => self.stop_locked(id).await,
            AfterDrain::Delete => self.delete_locked(id).await,
        }
    }

    /// Deletes a machine and its disk at the provider, then forgets its satellite.
    pub async fn delete(&self, id: &str) -> Result<Intent> {
        let lock = self.lock_for(id);
        let _held = lock.lock().await;
        self.delete_locked(id).await
    }

    async fn delete_locked(&self, id: &str) -> Result<Intent> {
        let intent = self.current(id)?;
        if intent.provider_state == ProviderState::Deleted {
            return Ok(intent);
        }
        let now = self.now();
        if intent.op != Some(Op::Cancel) {
            self.ledger().set_op(id, Some(Op::Delete), now)?;
        }
        // An unconfirmed create may still have made a VM: find it by its label first.
        let provider_id = match intent.provider_id.clone() {
            Some(provider_id) => Some(provider_id),
            None => match self.find_by_intent(id).await {
                Ok(found) => found.map(|vm| vm.id),
                Err(error) => {
                    self.ledger().fail(id, &error.to_string(), self.now())?;
                    return Err(error);
                }
            },
        };
        if let Some(provider_id) = provider_id {
            let provider = self.provider.clone();
            let sent = self
                .retrying(move || {
                    let provider = provider.clone();
                    let provider_id = provider_id.clone();
                    Box::pin(async move { provider.delete(&provider_id).await })
                })
                .await;
            match sent {
                Ok(()) | Err(ProviderError::NotFound) => {}
                Err(error) => {
                    let now = self.now();
                    self.ledger().fail(id, &error.to_string(), now)?;
                    return Err(error.into());
                }
            }
        }
        // Setup may have spent the pairing before the first health check recorded its id.
        let machine = intent.machine.as_deref().unwrap_or_else(|| intent.satellite());
        if let Err(error) = self.fleet.forget(machine).await {
            tracing::warn!(
                intent = id,
                "couldn't forget the deleted machine's satellite: {error}"
            );
        }
        self.ledger().mark_deleted(id, self.now())?;
        self.current(id)
    }

    /// Reads both sides of a settled machine again: the provider's state and the satellite's
    /// health, each recorded as reported, so the two can disagree (a VM running with its
    /// satellite offline, or a satellite still linked for a moment after its VM stopped).
    /// A machine a flow holds is left to that flow.
    pub async fn refresh(&self, id: &str) -> Result<Intent> {
        let lock = self.lock_for(id);
        let Ok(_held) = lock.try_lock() else {
            return self.current(id);
        };
        let intent = self.current(id)?;
        if intent.provider_state == ProviderState::Deleted || intent.provider_id.is_none() {
            return Ok(intent);
        }
        let intent = match self.read(&intent).await {
            Ok(intent) => intent,
            Err(DriveError::Failed(_)) => return self.current(id),
            Err(error) => return Err(error),
        };
        if matches!(intent.health, Health::Pending | Health::Pairing) {
            return Ok(intent);
        }
        let view = self.fleet.view(&intent).await;
        let now = self.now();
        let mut ledger = self.ledger();
        if view.health != Health::Pending {
            ledger.set_health(id, view.health, now)?;
        }
        Ok(ledger.get(id)?.ok_or(LedgerError::NotFound)?)
    }

    /// Moves a busy machine's auto-stop later when the user allowed it. Returns whether it did.
    pub async fn keep_alive(&self, id: &str, ttl_secs: u64) -> Result<bool> {
        let intent = self.current(id)?;
        let (Some(provider_id), ProviderState::Running) = (intent.provider_id.clone(), intent.provider_state)
        else {
            return Ok(false);
        };
        if self.fleet.view(&intent).await.busy == 0 {
            return Ok(false);
        }
        let soon = intent
            .stops_at
            .is_some_and(|at| at - self.now() < (ttl_secs as i64 * 1000) / 4);
        if !soon {
            return Ok(false);
        }
        self.provider.extend(&provider_id, ttl_secs).await?;
        let _ = self.read(&intent).await;
        Ok(true)
    }
}
